//! Task stack: `tasks/*.md` (format: tasks/README.md), the Selection of tasks the
//! user ticked, and Start, which queues the selected tasks, commits only those
//! files and launches the CLI's own launcher (`tasks.py run`) detached. The
//! Dashboard never runs a batch itself: it tails the log the launcher writes and
//! looks at the batch worktrees' task files for a `running` status.

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::frontmatter::{self, Value};
use crate::issues::safe_name;

/// Folder (under the repository root) the Dashboard keeps its own files in; gitignored.
const STATE_DIR: &str = ".scratch/dashboard";
const SELECTION_FILE: &str = "selection.json";
/// Most bytes of a batch log the Tasks view receives.
pub const LOG_TAIL_BYTES: u64 = 64 * 1024;

#[derive(Debug, Serialize, PartialEq)]
pub struct Task {
    /// File name without `.md`.
    pub name: String,
    /// `status` of the file (empty when missing).
    pub status: String,
    pub paper: String,
    /// Most OCR pages the task may spend; None when missing or not an integer.
    pub ocr_pages: Option<u32>,
    /// Batch worktrees (`batch-<date>`) whose copy of this task says `running`: the status of
    /// a task being run is written only there, not in this checkout.
    pub batch_running: Vec<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct TaskError {
    pub name: String,
    pub error: String,
}

#[derive(Debug, Serialize, Default)]
pub struct TaskList {
    pub tasks: Vec<Task>,
    pub errors: Vec<TaskError>,
}

pub fn parse_task(name: &str, doc: &str) -> Result<Task, String> {
    let (fm, _) = frontmatter::parse(doc);
    if fm.is_empty() {
        return Err("no frontmatter".into());
    }
    let text = |k: &str| match fm.get(k) {
        Some(Value::Text(t)) => t.clone(),
        _ => String::new(),
    };
    Ok(Task {
        name: name.to_string(),
        status: text("status"),
        paper: text("paper"),
        ocr_pages: text("ocr_pages").parse().ok(),
        batch_running: vec![],
    })
}

/// The batch worktrees (`.scratch/worktrees/batch-<date>/`) whose `tasks/<name>.md` says `running`.
pub fn running_in_batches(root: &Path, name: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(root.join(".scratch/worktrees")) else {
        return vec![];
    };
    let mut found: Vec<String> = entries
        .flatten()
        .filter_map(|e| {
            let dir = e.file_name().to_string_lossy().into_owned();
            if !dir.starts_with("batch-") || dir.ends_with("-logs") {
                return None;
            }
            let bytes = fs::read(e.path().join("tasks").join(format!("{name}.md"))).ok()?;
            let task = parse_task(name, &String::from_utf8_lossy(&bytes)).ok()?;
            (task.status == "running").then_some(dir)
        })
        .collect();
    found.sort();
    found
}

fn task_files(root: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = fs::read_dir(root.join("tasks")) else {
        return vec![];
    };
    let mut v: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let id = name.strip_suffix(".md")?.to_string();
            let path = e.path();
            (name.to_lowercase() != "readme.md" && path.is_file()).then_some((id, path))
        })
        .collect();
    v.sort();
    v
}

/// Scan `<root>/tasks/*.md` (README.md excluded), in file-name order.
pub fn list(root: &Path) -> TaskList {
    let mut out = TaskList::default();
    for (name, path) in task_files(root) {
        match fs::read(&path) {
            Err(e) => out.errors.push(TaskError {
                name,
                error: e.to_string(),
            }),
            Ok(bytes) => match parse_task(&name, &String::from_utf8_lossy(&bytes)) {
                Ok(mut t) => {
                    t.batch_running = running_in_batches(root, &t.name);
                    out.tasks.push(t);
                }
                Err(error) => out.errors.push(TaskError { name, error }),
            },
        }
    }
    out
}

// ---- Selection -------------------------------------------------------------

fn state_dir(root: &Path) -> PathBuf {
    root.join(STATE_DIR)
}

/// Temp file, then rename: a reader never sees half a file.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.tmp"));
    fs::write(&tmp, bytes)?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

#[derive(Serialize, Deserialize, Default)]
struct SelectionFile {
    #[serde(default)]
    tasks: Vec<String>,
}

/// The saved Selection (task names); empty when there is none or it cannot be read.
pub fn selection(root: &Path) -> Vec<String> {
    fs::read(state_dir(root).join(SELECTION_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice::<SelectionFile>(&b).ok())
        .map(|s| s.tasks)
        .unwrap_or_default()
}

fn save_selection(root: &Path, names: &[String]) -> Result<(), String> {
    let dir = state_dir(root);
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create {STATE_DIR}: {e}"))?;
    let text = serde_json::to_string_pretty(&SelectionFile { tasks: names.to_vec() })
        .map_err(|e| e.to_string())?;
    write_atomic(&dir.join(SELECTION_FILE), format!("{text}\n").as_bytes())
        .map_err(|e| format!("cannot save the selection: {e}"))
}

#[derive(Debug, PartialEq)]
pub enum SelectionError {
    Invalid(String),
    Io(String),
}

/// Save the Selection to `.scratch/dashboard/selection.json`. Every name must be a
/// task file; duplicates are dropped, the order kept.
pub fn set_selection(root: &Path, names: &[String]) -> Result<Vec<String>, SelectionError> {
    let known: Vec<String> = task_files(root).into_iter().map(|(n, _)| n).collect();
    let mut clean: Vec<String> = Vec::new();
    for n in names {
        if !safe_name(n) || !known.contains(n) {
            return Err(SelectionError::Invalid(format!("no such task: {n}")));
        }
        if !clean.contains(n) {
            clean.push(n.clone());
        }
    }
    save_selection(root, &clean).map_err(SelectionError::Io)?;
    Ok(clean)
}

// ---- Launcher --------------------------------------------------------------

/// The command Start runs, from the repository root. Start appends
/// `--ocr-cap N --date YYYY-MM-DD`.
#[derive(Debug, Clone)]
pub struct Launcher {
    pub program: String,
    pub args: Vec<String>,
}

impl Launcher {
    /// The CLI's launcher: `python tools/base/tasks.py run` (the `--launcher` default; tests
    /// that never start a batch use it as a placeholder).
    #[cfg(test)]
    pub fn default_cli() -> Launcher {
        Launcher {
            program: "python".into(),
            args: vec!["tools/base/tasks.py".into(), "run".into()],
        }
    }

    /// The CLI's generator: `python tools/base/tasks.py generate` (the `--generator` default;
    /// tests that never make a task use it as a placeholder).
    #[cfg(test)]
    pub fn default_generator() -> Launcher {
        Launcher {
            program: "python".into(),
            args: vec!["tools/base/tasks.py".into(), "generate".into()],
        }
    }

    /// `program arg ...`, split on white space (no quoting); None when empty.
    pub fn parse(text: &str) -> Option<Launcher> {
        let mut parts = text.split_whitespace().map(str::to_string);
        let program = parts.next()?;
        Some(Launcher {
            program,
            args: parts.collect(),
        })
    }
}

// ---- Generator -------------------------------------------------------------

/// One line of what `tasks.py generate` prints: `created <name>`, `exists <name>`,
/// `issue filed <name>` or `skipped <name>: <reason>`.
#[derive(Debug, Serialize, PartialEq)]
pub struct Generated {
    pub name: String,
    /// `created`, `exists`, `skipped` or `issue filed`.
    pub outcome: String,
    /// Why it was skipped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// The per-task lines of the generator's output; the summary line and anything else is ignored.
pub fn parse_generated(stdout: &str) -> Vec<Generated> {
    let made = |name: &str, outcome: &str, reason: Option<&str>| Generated {
        name: name.trim().to_string(),
        outcome: outcome.to_string(),
        reason: reason.map(|r| r.trim().to_string()),
    };
    stdout
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if let Some(name) = line.strip_prefix("issue filed ") {
                Some(made(name, "issue filed", None))
            } else if let Some(name) = line.strip_prefix("created ") {
                Some(made(name, "created", None))
            } else if let Some(name) = line.strip_prefix("exists ") {
                Some(made(name, "exists", None))
            } else {
                let rest = line.strip_prefix("skipped ")?;
                let (name, reason) = rest.split_once(": ")?;
                Some(made(name, "skipped", Some(reason)))
            }
        })
        .collect()
}

/// Run the generator (`launcher` with `extra` appended) from the repository root and parse its
/// output. Err: it did not start, or it exited with a failure (its own message is returned).
pub fn run_generator(root: &Path, launcher: &Launcher, extra: &[String]) -> Result<Vec<Generated>, String> {
    let mut cmd = Command::new(&launcher.program);
    cmd.args(&launcher.args)
        .args(extra)
        .current_dir(root)
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd
        .output()
        .map_err(|e| format!("cannot run `{}`: {e}", launcher.program))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        let text = git_text(&out);
        return Err(if text.is_empty() {
            format!("the generator failed ({})", out.status)
        } else {
            text
        });
    }
    Ok(parse_generated(&stdout))
}

/// Add the tasks the generator made or found (`created`, `exists`) to the saved Selection, after
/// the ones already in it. Names with no task file are left out; the Selection is saved only
/// when something was added. Returns the Selection.
pub fn select_generated(root: &Path, results: &[Generated]) -> Result<Vec<String>, String> {
    let known: Vec<String> = task_files(root).into_iter().map(|(n, _)| n).collect();
    let current = selection(root);
    let mut next: Vec<String> = current.iter().filter(|n| known.contains(n)).cloned().collect();
    let mut added = false;
    for r in results.iter().filter(|r| r.outcome == "created" || r.outcome == "exists") {
        if known.contains(&r.name) && !next.contains(&r.name) {
            next.push(r.name.clone());
            added = true;
        }
    }
    if !added {
        return Ok(current);
    }
    save_selection(root, &next)?;
    Ok(next)
}

// ---- Start -----------------------------------------------------------------

#[derive(Debug, Serialize, PartialEq)]
pub struct Started {
    pub tasks: Vec<String>,
    /// Short hash of the commit that queued them; None when they were queued and committed already.
    pub commit: Option<String>,
    pub date: String,
    /// The batch log, relative to the repository root.
    pub log: String,
    /// Things that went wrong without stopping the batch.
    pub warnings: Vec<String>,
}

/// The launcher this server started last. A second Start is refused while it is alive.
pub type BatchSlot = Mutex<Option<Child>>;

#[derive(Debug, PartialEq)]
pub enum StartError {
    /// The request cannot be honoured (nothing selected, a task is running, ...): 422.
    Invalid(String),
    /// Git refused (the commit failed, or the batch of that date exists): 409.
    Conflict(String),
    Io(String),
}

fn git(root: &Path, args: &[&str]) -> Result<std::process::Output, String> {
    Command::new("git")
        .arg("--literal-pathspecs")
        .arg("-C")
        .arg(root)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run git: {e}"))
}

fn git_text(out: &std::process::Output) -> String {
    let mut s = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let o = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !o.is_empty() {
        if !s.is_empty() {
            s.push('\n');
        }
        s.push_str(&o);
    }
    s
}

/// `text` with the `status:` line of its frontmatter set to `status`; the rest, line
/// endings included, is kept byte for byte. None when there is no such line.
pub fn with_status(text: &str, status: &str) -> Option<String> {
    let body = text.strip_prefix('\u{feff}').unwrap_or(text);
    let bom = &text[..text.len() - body.len()];
    let after_open = if body.starts_with("---\r\n") {
        5
    } else if body.starts_with("---\n") {
        4
    } else {
        return None;
    };
    let mut offset = after_open;
    for line in body[after_open..].split_inclusive('\n') {
        let bare = line.trim_end_matches(['\r', '\n']);
        if bare.trim_end() == "---" {
            return None;
        }
        if bare.starts_with("status:") {
            let eol = &line[bare.len()..];
            return Some(format!(
                "{bom}{}status: {status}{eol}{}",
                &body[..offset],
                &body[offset + line.len()..]
            ));
        }
        offset += line.len();
    }
    None
}

fn put_back(originals: &[(PathBuf, String)]) {
    for (path, text) in originals {
        let _ = write_atomic(path, text.as_bytes());
    }
}

/// Queue the saved Selection and start a batch.
///
/// Refuses (changing nothing) when nothing is selected, the batch this server started last is
/// still alive, a selected task is `running` (here or in a batch worktree), a selected file
/// cannot be read or has staged changes, or the batch of `date` already exists. Otherwise sets
/// `status: queued` in each selected file, commits those files only
/// (`git commit -- <paths>`: other changes stay out), spawns the launcher detached with stdout
/// and stderr appended to `.scratch/dashboard/batch-<date>.log` and clears the Selection. When
/// the commit fails, the files are put back as they were and the Selection is kept.
pub fn start(
    root: &Path,
    launcher: &Launcher,
    date: &str,
    ocr_cap: u32,
    slot: &BatchSlot,
) -> Result<Started, StartError> {
    let names = selection(root);
    if names.is_empty() {
        return Err(StartError::Invalid("no task is selected".into()));
    }
    let mut last = slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(child) = last.as_mut() {
        match child.try_wait() {
            Ok(None) => {
                return Err(StartError::Conflict(format!(
                    "a batch started from this dashboard is still running (process {}); wait for it to end",
                    child.id()
                )))
            }
            _ => *last = None,
        }
    }
    let files = task_files(root);
    let mut paths: Vec<(String, PathBuf)> = Vec::new();
    for n in &names {
        match files.iter().find(|(f, _)| f == n) {
            Some((_, p)) => paths.push((n.clone(), p.clone())),
            None => return Err(StartError::Invalid(format!("no such task: {n}"))),
        }
    }
    // Read every file and refuse before anything is written.
    let mut originals: Vec<(PathBuf, String)> = Vec::new();
    let mut running: Vec<String> = Vec::new();
    for (name, path) in &paths {
        let text = fs::read_to_string(path)
            .map_err(|e| StartError::Invalid(format!("cannot read tasks/{name}.md: {e}")))?;
        let task = parse_task(name, &text).map_err(|e| StartError::Invalid(format!("tasks/{name}.md: {e}")))?;
        if task.status == "running" {
            running.push(name.clone());
        }
        // The status of a task being run is written in the batch worktree only.
        for dir in running_in_batches(root, name) {
            running.push(format!("{name}, in {dir}"));
        }
        originals.push((path.clone(), text));
    }
    if !running.is_empty() {
        return Err(StartError::Invalid(format!(
            "cannot start: {} running ({})",
            if running.len() == 1 { "a selected task is" } else { "selected tasks are" },
            running.join("; ")
        )));
    }
    let rels: Vec<String> = names.iter().map(|n| format!("tasks/{n}.md")).collect();
    // `git commit -- <paths>` would commit staged edits of these files with the status change.
    let mut staged_args = vec!["diff", "--cached", "--name-only", "--"];
    staged_args.extend(rels.iter().map(String::as_str));
    let staged = git(root, &staged_args).map_err(StartError::Io)?;
    if !staged.status.success() {
        return Err(StartError::Io(format!("git diff --cached failed: {}", git_text(&staged))));
    }
    let staged = String::from_utf8_lossy(&staged.stdout).trim().replace('\n', ", ");
    if !staged.is_empty() {
        return Err(StartError::Invalid(format!(
            "staged changes in {staged}: commit or unstage them first (Start commits these files with the status change)"
        )));
    }
    let branch = format!("batch/{date}");
    let exists = git(root, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")])
        .map(|o| o.status.success())
        .map_err(StartError::Io)?;
    let worktree = format!(".scratch/worktrees/batch-{date}");
    if exists || root.join(&worktree).exists() {
        return Err(StartError::Conflict(format!(
            "{branch} or {worktree} already exists: a batch of {date} was started; wait for it to be reviewed or remove them"
        )));
    }

    let mut queued: Vec<(PathBuf, String)> = Vec::new();
    for ((name, path), (_, text)) in paths.iter().zip(&originals) {
        let Some(new) = with_status(text, "queued") else {
            return Err(StartError::Invalid(format!("tasks/{name}.md has no `status:` line")));
        };
        queued.push((path.clone(), new));
    }
    for (path, new) in &queued {
        if let Err(e) = write_atomic(path, new.as_bytes()) {
            put_back(&originals);
            return Err(StartError::Io(format!("cannot write {}: {e}", path.display())));
        }
    }

    let commit = match commit_paths(root, &rels, &names) {
        Ok(c) => c,
        Err(msg) => {
            put_back(&originals);
            let mut reset = vec!["reset", "-q", "--"];
            reset.extend(rels.iter().map(String::as_str));
            let _ = git(root, &reset);
            return Err(StartError::Conflict(format!("commit failed: {msg}")));
        }
    };

    let log = format!("{STATE_DIR}/batch-{date}.log");
    let (child, warning) = spawn_detached(root, launcher, date, ocr_cap, &root.join(&log))
        .map_err(|e| StartError::Io(format!("the tasks are queued and committed, but the launcher did not start: {e}")))?;
    let mut warnings: Vec<String> = warning.into_iter().collect();
    *last = Some(child);
    if let Err(e) = save_selection(root, &[]) {
        warnings.push(format!("the batch started, but the Selection could not be cleared: {e}"));
    }
    Ok(Started {
        tasks: names,
        commit,
        date: date.to_string(),
        log,
        warnings,
    })
}

/// Stage and commit exactly `rels`. Returns the short hash, or None when they hold no change.
fn commit_paths(root: &Path, rels: &[String], names: &[String]) -> Result<Option<String>, String> {
    let with = |first: &[&'static str]| -> Vec<&str> {
        let mut v: Vec<&str> = first.to_vec();
        v.extend(rels.iter().map(String::as_str));
        v
    };
    // `git commit -- <path>` knows only tracked files: a task made by `generate` and never committed needs an add.
    let add = git(root, &with(&["add", "--"]))?;
    if !add.status.success() {
        return Err(git_text(&add));
    }
    let changed = git(root, &with(&["diff", "--cached", "--quiet", "--"]))?;
    if changed.status.success() {
        return Ok(None); // already queued and committed
    }
    let message = format!(
        "tasks: queue {} from the dashboard\n\n{}\n",
        if names.len() == 1 { "1 task".to_string() } else { format!("{} tasks", names.len()) },
        names.join("\n")
    );
    let mut args = vec!["commit", "-q", "-m", message.as_str(), "--"];
    args.extend(rels.iter().map(String::as_str));
    let out = git(root, &args)?;
    if !out.status.success() {
        let text = git_text(&out);
        return Err(if text.is_empty() { "git commit failed".into() } else { text });
    }
    let hash = git(root, &["rev-parse", "--short", "HEAD"])?;
    Ok(Some(String::from_utf8_lossy(&hash.stdout).trim().to_string()))
}

/// The launcher command, with stdout and stderr on `log` and no stdin.
fn launcher_command(root: &Path, program: &str, args: &[String], log: &fs::File) -> Result<Command, String> {
    let out = log.try_clone().map_err(|e| e.to_string())?;
    let err = log.try_clone().map_err(|e| e.to_string())?;
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(root)
        .env("PYTHONUNBUFFERED", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err));
    Ok(cmd)
}

fn spawn_detached(
    root: &Path,
    launcher: &Launcher,
    date: &str,
    ocr_cap: u32,
    log: &Path,
) -> Result<(Child, Option<String>), String> {
    let mut args = launcher.args.clone();
    args.extend(["--ocr-cap".to_string(), ocr_cap.to_string(), "--date".to_string(), date.to_string()]);
    spawn_detached_args(root, &launcher.program, &args, log)
}

/// Run `program args` in `root`, detached from this process (it keeps running when the
/// Dashboard stops), stdout and stderr appended to `log`. Returns the child and, when
/// something degraded, a warning.
///
/// Windows: no console of its own (`CREATE_NO_WINDOW`: unlike `DETACHED_PROCESS`, the
/// launcher's own children, git and claude, share its hidden console instead of each opening
/// a visible one), a new process group, and `CREATE_BREAKAWAY_FROM_JOB`: under `cargo run`,
/// cargo's job object kills everything in it when the server stops. A job that forbids
/// breakaway makes CreateProcess fail with access denied; the launcher is then started without
/// it, and the warning says the run will stop with the server.
pub fn spawn_detached_args(
    root: &Path,
    program: &str,
    args: &[String],
    log: &Path,
) -> Result<(Child, Option<String>), String> {
    if let Some(dir) = log.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .map_err(|e| format!("cannot open {}: {e}", log.display()))?;
    let run_err = |e: std::io::Error| format!("cannot run `{program}`: {e}");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        const ERROR_ACCESS_DENIED: i32 = 5;
        let base = CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP;
        let mut cmd = launcher_command(root, program, args, &file)?;
        match cmd.creation_flags(base | CREATE_BREAKAWAY_FROM_JOB).spawn() {
            Ok(child) => Ok((child, None)),
            Err(e) if e.raw_os_error() == Some(ERROR_ACCESS_DENIED) => {
                let mut cmd = launcher_command(root, program, args, &file)?;
                let child = cmd.creation_flags(base).spawn().map_err(run_err)?;
                Ok((
                    child,
                    Some(
                        "this server runs in a job object that forbids breakaway (started by `cargo run`?): the run will stop when the server stops. Run the built binary instead."
                            .into(),
                    ),
                ))
            }
            Err(e) => Err(run_err(e)),
        }
    }
    #[cfg(not(windows))]
    {
        let mut cmd = launcher_command(root, program, args, &file)?;
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        let child = cmd.spawn().map_err(run_err)?;
        Ok((child, None))
    }
}

/// True while the child this server started last is still running.
pub fn slot_alive(slot: &BatchSlot) -> bool {
    let mut last = slot.lock().unwrap_or_else(|e| e.into_inner());
    match last.as_mut().map(|c| c.try_wait()) {
        Some(Ok(None)) => true,
        Some(_) => {
            *last = None;
            false
        }
        None => false,
    }
}

// ---- Batch log -------------------------------------------------------------

#[derive(Debug, Serialize, PartialEq)]
pub struct LogTail {
    /// Path relative to the repository root.
    pub file: String,
    /// The log's date (from its name).
    pub date: String,
    /// The last lines of the log (at most `LOG_TAIL_BYTES` bytes).
    pub text: String,
    pub size: u64,
    /// True when the start of the log is cut off.
    pub truncated: bool,
}

/// The newest `.scratch/dashboard/batch-<date>.log`, or None when there is none.
pub fn latest_log(root: &Path) -> Option<LogTail> {
    let dir = state_dir(root);
    let (date, path) = fs::read_dir(&dir)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let date = name.strip_prefix("batch-")?.strip_suffix(".log")?.to_string();
            e.path().is_file().then_some((date, e.path()))
        })
        .max_by(|a, b| a.0.cmp(&b.0))?;
    let mut f = fs::File::open(&path).ok()?;
    let size = f.metadata().ok()?.len();
    let cut = size > LOG_TAIL_BYTES;
    if cut {
        f.seek(SeekFrom::Start(size - LOG_TAIL_BYTES)).ok()?;
    }
    let mut buf = Vec::new();
    f.take(LOG_TAIL_BYTES).read_to_end(&mut buf).ok()?;
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    if cut {
        // Begin at a line start.
        if let Some(i) = text.find('\n') {
            text = text[i + 1..].to_string();
        }
    }
    Some(LogTail {
        file: format!("{STATE_DIR}/batch-{date}.log"),
        date,
        text,
        size,
        truncated: cut,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_task() {
        let t = parse_task("a", "---\nstatus: queued\npaper: P\nallowed: [x]\nocr_pages: 12\n---\nbody\n").unwrap();
        assert_eq!(
            t,
            Task {
                name: "a".into(),
                status: "queued".into(),
                paper: "P".into(),
                ocr_pages: Some(12),
                batch_running: vec![]
            }
        );
        let t = parse_task("b", "---\nstatus: done\nocr_pages: lots\n---\n").unwrap();
        assert_eq!(t.ocr_pages, None);
        assert!(parse_task("c", "no frontmatter").is_err());
    }

    #[test]
    fn with_status_changes_only_that_line() {
        let doc = "---\r\nstatus: failed\r\npaper: P\r\n---\r\nstatus: not this one\r\n";
        assert_eq!(
            with_status(doc, "queued").unwrap(),
            "---\r\nstatus: queued\r\npaper: P\r\n---\r\nstatus: not this one\r\n"
        );
        let lf = "---\npaper: P\nstatus: done\n---\nbody";
        assert_eq!(with_status(lf, "queued").unwrap(), "---\npaper: P\nstatus: queued\n---\nbody");
        // the body is never touched, and a file without the field is refused
        assert_eq!(with_status("---\npaper: P\n---\nstatus: x\n", "queued"), None);
        assert_eq!(with_status("status: x\n", "queued"), None);
    }

    #[test]
    fn generator_output_is_parsed_line_by_line() {
        let out = "created issue-a-111111\nexists issue-b-222222\nskipped issue-c-333333: issues/c.md is not decided\r\n\
                   skipped weird name: reason: with colon\nissue filed Some title\nnoise\ngenerated 1 task(s), filed 1 issue(s)\n";
        let g = |name: &str, outcome: &str, reason: Option<&str>| Generated {
            name: name.into(),
            outcome: outcome.into(),
            reason: reason.map(Into::into),
        };
        assert_eq!(
            parse_generated(out),
            vec![
                g("issue-a-111111", "created", None),
                g("issue-b-222222", "exists", None),
                g("issue-c-333333", "skipped", Some("issues/c.md is not decided")),
                g("weird name", "skipped", Some("reason: with colon")),
                g("Some title", "issue filed", None),
            ]
        );
        assert!(parse_generated("generated 0 task(s), filed 0 issue(s)\n").is_empty());
        assert!(parse_generated("error: no issue 'x' in issues/\n").is_empty());
    }

    #[test]
    fn generated_tasks_join_the_selection_in_order() {
        let root = std::env::temp_dir().join(format!("tasks-gensel-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("tasks")).unwrap();
        for n in ["a", "b", "c"] {
            fs::write(root.join("tasks").join(format!("{n}.md")), "---\nstatus: queued\n---\n").unwrap();
        }
        let r = |name: &str, outcome: &str| Generated { name: name.into(), outcome: outcome.into(), reason: None };
        set_selection(&root, &["b".to_string()]).unwrap();
        let sel = select_generated(&root, &[r("c", "created"), r("b", "exists"), r("a", "exists"), r("ghost", "created"), r("x", "skipped")]).unwrap();
        assert_eq!(sel, ["b", "c", "a"]);
        assert_eq!(selection(&root), ["b", "c", "a"]);
        // nothing new: the saved Selection is left alone
        assert_eq!(select_generated(&root, &[r("a", "exists")]).unwrap(), ["b", "c", "a"]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn launcher_parse() {
        let l = Launcher::parse("py -3 tools/base/tasks.py run").unwrap();
        assert_eq!(l.program, "py");
        assert_eq!(l.args, ["-3", "tools/base/tasks.py", "run"]);
        assert!(Launcher::parse("   ").is_none());
    }

    #[test]
    fn latest_log_is_the_newest_date_and_is_cut_at_a_line() {
        let root = std::env::temp_dir().join(format!("tasks-log-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        assert!(latest_log(&root).is_none());
        let dir = root.join(STATE_DIR);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("batch-2026-11-23.log"), "old\n").unwrap();
        fs::write(dir.join("selection.json"), "{}").unwrap();
        let line = "0123456789 progress line\n";
        let big = line.repeat((LOG_TAIL_BYTES as usize / line.len()) * 2);
        fs::write(dir.join("batch-2026-11-24.log"), &big).unwrap();
        let t = latest_log(&root).unwrap();
        assert_eq!(t.date, "2026-11-24");
        assert_eq!(t.file, ".scratch/dashboard/batch-2026-11-24.log");
        assert!(t.truncated);
        assert_eq!(t.size, big.len() as u64);
        assert!(t.text.len() as u64 <= LOG_TAIL_BYTES);
        assert!(t.text.starts_with("0123456789 progress line\n"));
        assert!(t.text.ends_with('\n'));
        fs::write(dir.join("batch-2026-11-24.log"), "short\n").unwrap();
        let t = latest_log(&root).unwrap();
        assert_eq!((t.text.as_str(), t.truncated), ("short\n", false));
        let _ = fs::remove_dir_all(&root);
    }
}

/// Start a desktop program on one file, detached from this server (it outlives it), with no
/// output kept. On Windows: its own process group and, when the job allows it, breakaway from
/// the job of `cargo run` (as `spawn_detached`).
/// Open `file` with the operating system's default application, detached.
pub fn open_default(file: &std::path::Path) -> std::io::Result<()> {
    use std::process::{Command, Stdio};
    #[cfg(windows)]
    let mut cmd = {
        // `start` resolves the file association; the empty string is its window title.
        let mut c = Command::new("cmd");
        c.arg("/C").arg("start").arg("").arg(file);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("open");
        c.arg(file);
        c
    };
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        c.arg(file);
        c
    };
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.spawn().map(|_| ())
}

pub fn spawn_gui(exe: &std::path::Path, file: &std::path::Path) -> std::io::Result<()> {
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(exe);
    cmd.arg(file).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        if cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB).spawn().is_ok() {
            return Ok(());
        }
        cmd.creation_flags(CREATE_NEW_PROCESS_GROUP).spawn().map(|_| ())
    }
    #[cfg(not(windows))]
    {
        cmd.spawn().map(|_| ())
    }
}
