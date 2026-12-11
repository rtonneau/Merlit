//! The processes of a batch: git, the agent (`claude -p`), a task's `done` commands through the
//! shell, and Ctrl-C.
//!
//! The agent and the shell commands start in a process group of their own (Windows
//! `CREATE_NEW_PROCESS_GROUP`, Unix a new session), as tasks.py started them, so a Ctrl-C in the
//! console reaches only the launcher: it then kills their process tree (on Windows `claude` is a
//! .cmd shim, so killing the shim alone would leave node running) and stops. tasks.py got the same
//! from Python's KeyboardInterrupt; here a console handler sets a flag that every wait and every
//! git call looks at.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use literarthur_core::pytext::{strip, universal_newlines};

use super::Fault;
use crate::ingest::{kill_tree, which};

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// Has the user pressed Ctrl-C (or Ctrl-Break) since [`install_interrupt_handler`]?
pub fn interrupted() -> bool {
    INTERRUPTED.load(Ordering::SeqCst)
}

/// Set the interrupt flag (tests, and the handlers below).
pub fn set_interrupted(on: bool) {
    INTERRUPTED.store(on, Ordering::SeqCst);
}

/// Run `f` with the interrupt flag down (a git call that must run after a Ctrl-C, like the reset
/// of an unchecked commit), then put the flag back as it was.
pub fn without_interrupt<T>(f: impl FnOnce() -> T) -> T {
    let was = INTERRUPTED.swap(false, Ordering::SeqCst);
    let r = f();
    if was {
        set_interrupted(true);
    }
    r
}

/// Catch Ctrl-C instead of dying at once, so a batch can kill its agent and reset an unchecked
/// commit before it stops (`literarthur tasks run` installs it).
pub fn install_interrupt_handler() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Console::{SetConsoleCtrlHandler, CTRL_BREAK_EVENT, CTRL_C_EVENT};
        unsafe extern "system" fn handler(kind: u32) -> i32 {
            if kind == CTRL_C_EVENT || kind == CTRL_BREAK_EVENT {
                set_interrupted(true);
                1
            } else {
                0
            }
        }
        // SAFETY: registers a handler that only stores to an atomic.
        unsafe {
            SetConsoleCtrlHandler(Some(handler), 1);
        }
    }
    #[cfg(unix)]
    {
        extern "C" fn handler(_: libc::c_int) {
            set_interrupted(true);
        }
        // SAFETY: the handler only stores to an atomic, which is async-signal-safe.
        unsafe {
            libc::signal(libc::SIGINT, handler as extern "C" fn(libc::c_int) as libc::sighandler_t);
        }
    }
}

/// What a git command gave: exit code and its output as Python's `text=True` read it (UTF-8 with
/// replacement, universal newlines).
#[derive(Debug, Clone)]
pub struct Out {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Out {
    pub fn ok(&self) -> bool {
        self.code == 0
    }
}

/// `git -C <cwd> <args>`. With `check`, a non-zero exit is a RuntimeError naming the command;
/// a Ctrl-C meanwhile is [`Fault::Interrupted`].
pub fn git(cwd: &Path, args: &[&str], check: bool) -> Result<Out, Fault> {
    let r = Command::new("git").arg("-C").arg(cwd).args(args).stdin(Stdio::null()).output();
    if interrupted() {
        return Err(Fault::Interrupted);
    }
    let r = r.map_err(|e| Fault::error("FileNotFoundError", format!("cannot run git: {e}")))?;
    let out = Out {
        code: r.status.code().unwrap_or(-1),
        stdout: universal_newlines(&String::from_utf8_lossy(&r.stdout)),
        stderr: universal_newlines(&String::from_utf8_lossy(&r.stderr)),
    };
    if check && !out.ok() {
        let text = if out.stderr.is_empty() { &out.stdout } else { &out.stderr };
        return Err(Fault::runtime(format!("git {} failed in {}: {}", args.join(" "), cwd.display(), strip(text))));
    }
    Ok(out)
}

/// The environment of an agent or `done` command in a task worktree: no .pyc written there, and
/// `exe` (the `literarthur` of the batch; a worktree has no target/ of its own) as LITERARTHUR_BIN
/// and its folder first on PATH, so `literarthur ...` finds it; `worktree` is their Data root (LITERARTHUR_DATA).
fn worktree_env(cmd: &mut Command, exe: &Path, worktree: &Path) {
    // the worktree is the base these commands read and write, not the Data root of the config
    crate::dataroot::pin_data_and_state(cmd, worktree);
    cmd.env("PYTHONDONTWRITEBYTECODE", "1");
    let exe = std::fs::canonicalize(exe).map(|p| crate::check::resolved_root(&p)).unwrap_or_else(|_| exe.to_path_buf());
    cmd.env("LITERARTHUR_BIN", &exe);
    if let Some(dir) = exe.parent() {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let joined = std::env::join_paths(std::iter::once(dir.to_path_buf()).chain(std::env::split_paths(&path))).unwrap_or(path);
        cmd.env("PATH", joined);
    }
}

/// A process group of its own: Ctrl-C in the console reaches the launcher only (Windows
/// `CREATE_NEW_PROCESS_GROUP`; Unix a new session, as Python's `start_new_session`, whose process
/// group `kill_tree` kills whole).
fn own_group(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0000_0200); // CREATE_NEW_PROCESS_GROUP
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: runs in the child between fork and exec, and calls only setsid, which is
        // async-signal-safe; it allocates nothing and takes no lock.
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
}

/// The exit code Python's `returncode` gives: the code, or minus the signal that ended the process.
fn code_of(status: std::process::ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            return -sig;
        }
    }
    status.code().unwrap_or(-1)
}

enum Waited {
    Exited(i32),
    TimedOut,
}

/// Wait for `child` until `timeout` seconds pass; Ctrl-C kills its tree and is [`Fault::Interrupted`].
fn wait(child: &mut Child, timeout: u64) -> Result<Waited, Fault> {
    // a timeout past what an Instant can hold is no limit (`run` refuses such a --timeout up front)
    let deadline = Instant::now().checked_add(Duration::from_secs(timeout));
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(Waited::Exited(code_of(status))),
            Ok(None) => {}
            Err(e) => {
                kill_tree(child.id());
                return Err(Fault::error("OSError", e.to_string()));
            }
        }
        if interrupted() {
            kill_tree(child.id());
            let _ = child.wait();
            return Err(Fault::Interrupted);
        }
        if deadline.is_some_and(|d| Instant::now() >= d) {
            return Ok(Waited::TimedOut);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Wait at most `secs` for a killed child.
fn reap(child: &mut Child, secs: u64) {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The last `n` characters of `text`.
fn tail(text: &str, n: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    chars[chars.len().saturating_sub(n)..].iter().collect()
}

/// Run one task's agent in `cwd` (`command`: its command line, the program first, which is looked
/// up on PATH); return (exit code, the last 4000 characters of its output). stdout and stderr go
/// straight to the file `log` (a pipe could block on a surviving grandchild after a kill); the
/// process tree is killed when `timeout` seconds pass (exit 124) and on Ctrl-C (then
/// [`Fault::Interrupted`]). A missing claude (127) or a start failure (126) is returned as an exit
/// code, not raised.
pub fn run_agent(command: &[String], body: &str, cwd: &Path, timeout: u64, log: &Path, exe: &Path) -> Result<(i32, String), Fault> {
    let Some(claude) = which(&command[0]) else {
        return Ok((127, "claude CLI not found on PATH".into()));
    };
    if let Some(dir) = log.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let started = (|| -> std::io::Result<Child> {
        let out = std::fs::File::create(log)?;
        let err = out.try_clone()?;
        let mut cmd = Command::new(&claude);
        cmd.args(&command[1..]).stdin(Stdio::piped()).stdout(out).stderr(err).current_dir(cwd);
        worktree_env(&mut cmd, exe, cwd);
        own_group(&mut cmd);
        cmd.spawn()
    })();
    let mut child = match started {
        Ok(c) => c,
        Err(e) => return Ok((126, format!("could not start claude: {e}"))),
    };
    if let Some(mut stdin) = child.stdin.take() {
        let body = body.as_bytes().to_vec();
        // a thread: a prompt larger than the pipe must not block the wait (and its timeout)
        std::thread::spawn(move || {
            let _ = stdin.write_all(&body);
        });
    }
    let rc = match wait(&mut child, timeout)? {
        Waited::Exited(rc) => rc,
        Waited::TimedOut => {
            kill_tree(child.id());
            reap(&mut child, 30);
            if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(log) {
                let _ = write!(f, "\ntimed out after {timeout} s\n");
            }
            124
        }
    };
    let text = std::fs::read(log).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    Ok((rc, tail(&text, 4000)))
}

static TEMP: AtomicU64 = AtomicU64::new(0);

/// Run a shell command in `cwd` (Windows `%COMSPEC% /c "<command>"`, else `/bin/sh -c`); return
/// (exit code, the last 2000 characters of its output). The tree is killed on timeout (exit 124,
/// a `timed out after N s` line) and on Ctrl-C ([`Fault::Interrupted`]).
pub fn run_shell(command: &str, cwd: &Path, timeout: u64, exe: &Path) -> Result<(i32, String), Fault> {
    let n = TEMP.fetch_add(1, Ordering::SeqCst);
    let path: PathBuf = std::env::temp_dir().join(format!("literarthur-done-{}-{n}.out", std::process::id()));
    let result = (|| {
        let out = std::fs::File::create(&path).map_err(|e| (126, format!("could not start: {e}")))?;
        let err = out.try_clone().map_err(|e| (126, format!("could not start: {e}")))?;
        let mut cmd = shell(command);
        cmd.current_dir(cwd).stdin(Stdio::null()).stdout(out).stderr(err);
        worktree_env(&mut cmd, exe, cwd);
        own_group(&mut cmd);
        cmd.spawn().map_err(|e| (126, format!("could not start: {e}")))
    })();
    let mut child = match result {
        Ok(c) => c,
        Err((rc, text)) => {
            let _ = std::fs::remove_file(&path);
            return Ok((rc, text));
        }
    };
    let waited = wait(&mut child, timeout);
    let (rc, note) = match waited {
        Ok(Waited::Exited(rc)) => (rc, String::new()),
        Ok(Waited::TimedOut) => {
            kill_tree(child.id());
            reap(&mut child, 30);
            (124, format!("timed out after {timeout} s\n"))
        }
        Err(e) => {
            let _ = std::fs::remove_file(&path);
            return Err(e);
        }
    };
    let mut bytes = Vec::new();
    if let Ok(mut f) = std::fs::File::open(&path) {
        let _ = f.read_to_end(&mut bytes);
    }
    let _ = std::fs::remove_file(&path);
    Ok((rc, tail(&String::from_utf8_lossy(&bytes), 2000) + &note))
}

/// The shell Python's `shell=True` runs.
fn shell(command: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let comspec = std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into());
        let mut cmd = Command::new(comspec);
        cmd.raw_arg(format!("/c \"{command}\""));
        cmd
    }
    #[cfg(not(windows))]
    {
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c").arg(command);
        cmd
    }
}
