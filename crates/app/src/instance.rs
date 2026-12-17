//! One App window per user. The first `merlit app` holds an OS lock on `app.lock` in the state dir
//! (all Data roots) and writes `app.json` beside it: a loopback port and a random token. A later
//! start sends the token there and ends, and the first brings its window forward and answers "ok".
//! After that answer the later start may send what to show ([`Open`], as JSON) and closes; a first
//! start of an older version has closed by then and only comes forward. The server cannot
//! carry that message: the window may show the server of another process. Not the Data root lock
//! (`merlit_cli::lock`), which is for runs.

use std::fs::{File, TryLockError};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

const LOCK_FILE: &str = "app.lock";
const INFO_FILE: &str = "app.json";
const TOKEN_LEN: usize = 32;
const DONE: &str = "ok";
/// How long a later start waits for an answer: the first may be ending, or may not have written
/// `app.json` yet.
const PATIENCE: Duration = Duration::from_secs(10);

/// Largest [`Open`] read; a longer one is cut there and is then no JSON.
const OPEN_MAX: u64 = 16 * 1024;

/// What a later start asks the window to show. Not to be trusted: the window looks it up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Open {
    /// The library of the later start, as its Dashboard would name it.
    pub root: String,
    /// A [`merlit_cli::open::Target`], as text.
    pub target: String,
}

/// How to reach the first start.
#[derive(Serialize, Deserialize)]
struct Info {
    pid: u32,
    port: u16,
    token: String,
}

/// This process owns the App window, until this is dropped (or the process ends, however it does:
/// the system then frees the lock, and the next start takes the stale `app.json` over).
#[derive(Debug)]
pub struct Instance {
    info: PathBuf,
    _lock: File,
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.info);
    }
}

/// Become the owner of the App window, or None when another process is and has brought its window
/// forward and got `open`. `forward` does that for later starts, from another thread: with None it
/// brings the window forward (false when the window is gone, and the later start then waits for this
/// process to end and takes over), then, when the later start has an [`Open`], it is called with that.
pub fn claim(
    dir: &Path,
    open: Option<&Open>,
    forward: impl Fn(Option<Open>) -> bool + Send + 'static,
) -> Result<Option<Instance>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let path = dir.join(LOCK_FILE);
    let failed = |e: std::io::Error| format!("cannot lock {}: {e}", path.display());
    let lock = File::options().create(true).truncate(false).write(true).open(&path).map_err(failed)?;
    let deadline = Instant::now() + PATIENCE;
    loop {
        match lock.try_lock() {
            Ok(()) => return own(dir, lock, forward).map(Some),
            Err(TryLockError::Error(e)) => return Err(failed(e)),
            Err(TryLockError::WouldBlock) => {}
        }
        if call_forward(dir, open).is_some() {
            return Ok(None);
        }
        if Instant::now() > deadline {
            return Err(
                "Merlit is already running but does not answer. End its `merlit` process, then start it again.".into(),
            );
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn own(dir: &Path, lock: File, forward: impl Fn(Option<Open>) -> bool + Send + 'static) -> Result<Instance, String> {
    let info = dir.join(INFO_FILE);
    let failed = |e: std::io::Error| format!("cannot write {}: {e}", info.display());
    let listener =
        TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|e| format!("cannot listen on 127.0.0.1: {e}"))?;
    let port = listener.local_addr().map_err(|e| format!("cannot listen on 127.0.0.1: {e}"))?.port();
    // each hasher is keyed at random; all that the token allows is to bring the window forward and show a paper
    let token =
        [RandomState::new(), RandomState::new()].map(|s| format!("{:016x}", s.build_hasher().finish())).concat();
    let text =
        serde_json::to_string(&Info { pid: std::process::id(), port, token: token.clone() }).expect("plain data");
    // renamed into place: a later start never reads half of it
    let tmp = dir.join(format!("{INFO_FILE}.tmp"));
    std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, &info)).map_err(failed)?;
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = answer(stream, &token, &forward);
        }
    });
    Ok(Instance { info, _lock: lock })
}

/// The first start's side: the right token brings the window forward, and what follows it is shown.
fn answer(mut stream: TcpStream, token: &str, forward: &impl Fn(Option<Open>) -> bool) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(1)))?;
    let mut sent = [0; TOKEN_LEN];
    stream.read_exact(&mut sent)?;
    if sent == token.as_bytes() && forward(None) {
        stream.write_all(DONE.as_bytes())?;
        // a later start that asks for nothing closes now
        let mut open = Vec::new();
        stream.take(OPEN_MAX).read_to_end(&mut open)?;
        if let Ok(open) = serde_json::from_slice(&open) {
            forward(Some(open));
        }
    }
    Ok(())
}

/// The later start's side: None when the first does not answer (yet).
fn call_forward(dir: &Path, open: Option<&Open>) -> Option<()> {
    let info: Info = serde_json::from_str(&std::fs::read_to_string(dir.join(INFO_FILE)).ok()?).ok()?;
    // Windows lets only the process the user last used give the foreground away: this one, just started.
    #[cfg(windows)]
    // SAFETY: takes a number; an unknown process id only makes it fail.
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(info.pid);
    }
    let mut stream =
        TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, info.port)), Duration::from_secs(1)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    stream.write_all(info.token.as_bytes()).ok()?;
    let mut reply = [0; DONE.len()];
    stream.read_exact(&mut reply).ok()?;
    if reply != DONE.as_bytes() {
        return None;
    }
    if let Some(open) = open {
        // the window is forward; an older version does not read this
        let _ = stream.write_all(&serde_json::to_vec(open).expect("plain data"));
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Barrier};

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("merlit-instance-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    // scenario: desktop-app/Second start brings the window forward
    #[test]
    fn two_starts_at_once_leave_one_owner_which_is_called_forward() {
        let dir = tmp("race");
        let (calls, gate) = (Arc::new(AtomicUsize::new(0)), Arc::new(Barrier::new(2)));
        let starts = [0, 1].map(|_| {
            let (dir, calls, gate) = (dir.clone(), calls.clone(), gate.clone());
            std::thread::spawn(move || {
                gate.wait();
                claim(&dir, None, move |_| {
                    calls.fetch_add(1, Ordering::SeqCst);
                    true
                })
                .unwrap()
            })
        });
        let owners: Vec<_> = starts.into_iter().filter_map(|t| t.join().unwrap()).collect();
        assert_eq!(owners.len(), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        drop(owners);
        assert!(!dir.join(INFO_FILE).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stale_instance_file_is_taken_over() {
        let dir = tmp("stale");
        // as a killed process leaves them: the files, no lock held, nobody on the port
        std::fs::write(dir.join(LOCK_FILE), "").unwrap();
        std::fs::write(dir.join(INFO_FILE), r#"{"pid":1,"port":9,"token":"old"}"#).unwrap();
        let owner = claim(&dir, None, |_| true).unwrap();
        assert!(owner.is_some());
        assert!(!std::fs::read_to_string(dir.join(INFO_FILE)).unwrap().contains("old"));
        drop(owner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // The first start's window is closed but its process still ends: the later start opens its own.
    #[test]
    fn a_start_while_the_first_is_ending_takes_over() {
        let dir = tmp("ending");
        let first = claim(&dir, None, |_| false).unwrap().unwrap();
        let later = {
            let dir = dir.clone();
            std::thread::spawn(move || claim(&dir, None, |_| true).unwrap())
        };
        std::thread::sleep(Duration::from_millis(300));
        assert!(!later.is_finished());
        drop(first);
        assert!(later.join().unwrap().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_wrong_token_brings_nothing_forward() {
        let dir = tmp("token");
        let _owner = claim(&dir, None, |_| panic!("called forward")).unwrap().unwrap();
        let path = dir.join(INFO_FILE);
        let mut info: Info = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(info.token.len(), TOKEN_LEN);
        info.token = "0".repeat(TOKEN_LEN);
        std::fs::write(&path, serde_json::to_string(&info).unwrap()).unwrap();
        assert!(call_forward(&dir, None).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // scenario: word-citations/Pane opens the paper in Merlit
    #[test]
    fn what_a_later_start_asks_for_arrives_and_a_cut_or_long_one_only_brings_the_window_forward() {
        let dir = tmp("open");
        let (to, calls) = std::sync::mpsc::channel();
        let _owner = claim(&dir, None, move |open| to.send(open).is_ok()).unwrap().unwrap();
        let next = || calls.recv_timeout(Duration::from_secs(5)).unwrap();
        let open = Open { root: "C:\\M\u{e9}rlit".into(), target: "paper:2020_Doe \"x\"\n".into() };

        assert!(claim(&dir, Some(&open), |_| true).unwrap().is_none());
        assert_eq!((next(), next()), (None, Some(open.clone())));
        assert!(claim(&dir, None, |_| true).unwrap().is_none());
        assert_eq!(next(), None);

        let info: Info = serde_json::from_str(&std::fs::read_to_string(dir.join(INFO_FILE)).unwrap()).unwrap();
        let whole = serde_json::to_vec(&open).unwrap();
        let long = serde_json::to_vec(&Open { target: "x".repeat(1024 * 1024), ..open.clone() }).unwrap();
        for message in [&whole[..whole.len() - 1], &long, b"{}", b"\xff\0"] {
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, info.port)).unwrap();
            stream.write_all(info.token.as_bytes()).unwrap();
            stream.read_exact(&mut [0; DONE.len()]).unwrap();
            let _ = stream.write_all(message);
            drop(stream);
            assert_eq!(next(), None);
        }
        // the next start is served, and nothing was shown in between
        assert!(claim(&dir, Some(&open), |_| true).unwrap().is_none());
        assert_eq!((next(), next()), (None, Some(open)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
