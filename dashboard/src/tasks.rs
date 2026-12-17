//! Task stack: `tasks/*.md` (format: tasks/README.md), the Selection of tasks the
//! user ticked, and Start, which marks the selected tasks `queued` in the Data root and launches
//! the CLI's own batch runner (`merlit tasks run`) detached. The Dashboard never runs a batch
//! itself: it tails the log the launcher writes and looks at the Staging copies' task files for a
//! `running` status. Batch review lists the Change sets a batch left (what each task changed, with
//! a per-file before and after) and accepts or rejects them through the CLI's own code
//! (`merlit_cli::tasks::accept`).

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::issues::safe_name;
use merlit_core::frontmatter::{self, Value};

const SELECTION_FILE: &str = "selection.json";
/// Most bytes of a batch log the Tasks view receives.
pub const LOG_TAIL_BYTES: u64 = 64 * 1024;

#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Debug, Serialize, PartialEq)]
pub struct Task {
    /// File name without `.md`.
    pub name: String,
    /// `status` of the file (empty when missing).
    pub status: String,
    pub paper: String,
    /// Most OCR pages the task may spend; None when missing or not an integer.
    pub ocr_pages: Option<u32>,
    /// Dates of the batches whose Staging copy holds this task as `running`: the status of a task
    /// being run is written only there, not in the Data root.
    pub batch_running: Vec<String>,
}

#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Debug, Serialize, PartialEq)]
pub struct TaskError {
    pub name: String,
    pub error: String,
}

/// The holder of the Data root's `.lock`: a Batch or an Ingest run, here or on another desktop.
#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Debug, Serialize, PartialEq)]
pub struct LockHolder {
    pub machine: String,
    /// `batch` or `ingest`.
    pub kind: String,
    pub started: String,
    pub pid: i64,
}

/// The lock holder of the Data root; None when it is free (or the file cannot be read).
pub fn lock_holder(root: &Path) -> Option<LockHolder> {
    merlit_cli::lock::read(root).ok().flatten().map(|h| LockHolder {
        machine: h.machine,
        kind: h.kind,
        started: h.started,
        pid: h.pid,
    })
}

/// Start's refusal while the Data root is locked by a run (it may be on another desktop). A lock of
/// this machine whose process is gone counts as free: the launcher reclaims it with a warning.
pub fn check_unlocked(root: &Path) -> Result<(), String> {
    check_unlocked_as(root, &merlit_cli::settings::machine_name(), &merlit_cli::ingest::pid_alive)
}

pub fn check_unlocked_as(root: &Path, machine: &str, alive: &dyn Fn(i64) -> bool) -> Result<(), String> {
    use merlit_cli::lock;
    match lock::read(root) {
        Ok(None) => Ok(()),
        Ok(Some(h)) if lock::is_stale(&h, machine, alive) => Ok(()),
        Ok(Some(h)) => Err(lock::refusal(&h)),
        Err(e) => Err(format!("{e}; if no run is live, run `merlit tasks unlock --force`")),
    }
}

#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Debug, Serialize, Default)]
pub struct TaskList {
    pub tasks: Vec<Task>,
    pub errors: Vec<TaskError>,
    /// Who holds the Data root lock, if anyone.
    pub lock: Option<LockHolder>,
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

/// The dates of the batches whose Staging copy (`staging/<date>/` in the state folder) says
/// `tasks/<name>.md` is `running`.
pub fn running_in_batches(root: &Path, name: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(merlit_cli::tasks::changes::staging_root(root)) else {
        return vec![];
    };
    let mut found: Vec<String> = entries
        .flatten()
        .filter_map(|e| {
            let date = e.file_name().to_string_lossy().into_owned();
            // `<date>.base` (the mirror) and `<date>-logs` are not Staging copies
            if !merlit_core::tasks::valid_date(&date) {
                return None;
            }
            let bytes = fs::read(e.path().join("tasks").join(format!("{name}.md"))).ok()?;
            let task = parse_task(name, &String::from_utf8_lossy(&bytes)).ok()?;
            (task.status == "running").then_some(date)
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
    let mut out = TaskList { lock: lock_holder(root), ..TaskList::default() };
    for (name, path) in task_files(root) {
        match fs::read(&path) {
            Err(e) => out.errors.push(TaskError { name, error: e.to_string() }),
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
    merlit_cli::ingest::state_dir(root)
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
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let text = serde_json::to_string_pretty(&SelectionFile { tasks: names.to_vec() }).map_err(|e| e.to_string())?;
    write_atomic(&dir.join(SELECTION_FILE), format!("{text}\n").as_bytes())
        .map_err(|e| format!("cannot save the selection: {e}"))
}

#[derive(Debug, PartialEq)]
pub enum SelectionError {
    Invalid(String),
    Io(String),
}

/// Save the Selection to `selection.json` in the Dashboard's state folder. Every name must be a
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
    /// The CLI's batch runner: `merlit tasks run` (the `--launcher` default; tests that never
    /// start a batch use it as a placeholder).
    #[cfg(test)]
    pub fn default_cli() -> Launcher {
        Launcher { program: "merlit".into(), args: vec!["tasks".into(), "run".into()] }
    }

    /// The CLI's generator: `merlit tasks generate` (the `--generator` default; tests that
    /// never make a task use it as a placeholder).
    #[cfg(test)]
    pub fn default_generator() -> Launcher {
        Launcher { program: "merlit".into(), args: vec!["tasks".into(), "generate".into()] }
    }

    /// `program arg ...`, split on white space (no quoting); None when empty.
    pub fn parse(text: &str) -> Option<Launcher> {
        let mut parts = text.split_whitespace().map(str::to_string);
        let program = parts.next()?;
        Some(Launcher { program, args: parts.collect() })
    }
}

/// How to put the matching `merlit` on PATH, for the handshake's refusals.
pub const CLI_INSTALL_HINT: &str =
    "install the one this dashboard was built with: run dashboard/install.ps1, or `cargo install --path crates/merlit --locked --force`";

/// What `merlit --version` prints for the CLI this server was built with (and links).
pub fn cli_version_line() -> String {
    format!("merlit {}", merlit_cli::VERSION)
}

/// `launcher` with its program resolved to an absolute path, looked up on PATH (as `shutil.which`
/// does: on Windows `Command::new` would look in this server's own folder first, where the
/// `merlit.exe` of a `cargo run` sits). When the program is `merlit`, it must
/// also be the build this server links: its `--version` must print [`cli_version_line`], or the
/// launcher is refused with an install hint. Another program (a `--launcher` of the user's own)
/// is only resolved. Nothing is written either way.
pub fn checked_launcher(launcher: &Launcher) -> Result<Launcher, String> {
    let program = &launcher.program;
    let found = if program.contains('/') || (cfg!(windows) && program.contains('\\')) {
        merlit_cli::ingest::which(program)
    } else {
        // PATH only: not the working directory either (`which` looks there first on Windows)
        let path = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&path)
            .filter(|dir| !dir.as_os_str().is_empty())
            .find_map(|dir| merlit_cli::ingest::which(&dir.join(program).to_string_lossy()))
    }
    .ok_or_else(|| format!("`{program}` is not a program on PATH; {CLI_INSTALL_HINT}"))?;
    let path = std::path::absolute(&found).unwrap_or(found);
    let is_cli = path.file_stem().is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case("merlit"));
    if is_cli {
        let mut cmd = Command::new(&path);
        cmd.arg("--version").stdin(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let out =
            cmd.output().map_err(|e| format!("cannot run `{} --version`: {e}; {CLI_INSTALL_HINT}", path.display()))?;
        let said = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let want = cli_version_line();
        if !out.status.success() || said != want {
            let said = if said.is_empty() { "nothing".to_string() } else { format!("`{said}`") };
            return Err(format!(
                "{} is another build of merlit than this dashboard's: its --version says {said}, this dashboard needs `{want}`; {CLI_INSTALL_HINT}",
                path.display()
            ));
        }
    }
    Ok(Launcher { program: path.to_string_lossy().into_owned(), args: launcher.args.clone() })
}

// ---- Generator -------------------------------------------------------------

/// One line of what `merlit tasks generate` prints: `created <name>`, `exists <name>`,
/// `issue filed <name>` or `skipped <name>: <reason>`.
#[cfg_attr(test, derive(tsify::Tsify))]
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
    let launcher = &checked_launcher(launcher)?;
    let mut cmd = Command::new(&launcher.program);
    cmd.args(&launcher.args).args(extra).current_dir(root).stdin(Stdio::null());
    merlit_cli::dataroot::pin_data_and_state(&mut cmd, root);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().map_err(|e| format!("cannot run `{}`: {e}", launcher.program))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        let text = process_text(&out);
        return Err(if text.is_empty() { format!("the generator failed ({})", out.status) } else { text });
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

#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Debug, Serialize, PartialEq)]
pub struct BatchStarted {
    pub tasks: Vec<String>,
    pub date: String,
    /// The batch log (its absolute path).
    pub log: String,
    /// Things that went wrong without stopping the batch.
    pub warnings: Vec<String>,
}

/// The launcher this server started last. A second Start is refused while it is alive.
pub type BatchSlot = Mutex<Option<Run>>;

/// What runs when a launcher ends: its exit status (None when it could not be read).
pub type EndHook = Box<dyn FnOnce(Option<std::process::ExitStatus>) + Send>;

/// A launcher this server started, and what to tell when it ends. [`Run::alive`] is the one place
/// that takes the exit status of the child, so whoever asks first (a Start, a Maintenance command,
/// the watcher of [`watch`]) hands it to `on_end` and nobody else loses it.
pub struct Run {
    child: Child,
    on_end: Option<EndHook>,
}

impl From<Child> for Run {
    fn from(child: Child) -> Self {
        Run { child, on_end: None }
    }
}

impl Run {
    /// A run of `child` that tells `on_end` how it ended.
    pub fn new(child: Child, on_end: Option<EndHook>) -> Self {
        Run { child, on_end }
    }

    fn alive(&mut self) -> bool {
        match self.child.try_wait() {
            Ok(None) => true,
            ended => {
                if let Some(hook) = self.on_end.take() {
                    hook(ended.ok().flatten());
                }
                false
            }
        }
    }
}

/// Ask `slot` now and then until its run has ended, so that its `on_end` is called also when no
/// request asks (the thread ends with the run; a Batch or an Ingest run outlives the server).
pub fn watch(slot: std::sync::Arc<BatchSlot>) {
    std::thread::spawn(move || {
        while slot_alive(&slot) {
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    });
}

/// Start's refusal with an empty Selection.
pub const NOTHING_SELECTED: &str = "no task is selected";

/// Start's refusal of selected tasks that run (`names`: each, or "name, in batch-dir").
pub fn running_refusal(names: &[String]) -> String {
    format!(
        "cannot start: {} running ({})",
        if names.len() == 1 { "a selected task is" } else { "selected tasks are" },
        names.join("; ")
    )
}

#[derive(Debug, PartialEq)]
pub enum StartError {
    /// The request cannot be honoured (nothing selected, a task is running, ...): 422.
    Invalid(String),
    /// The batch of that date exists, or one started from here is still running: 409.
    Conflict(String),
    Io(String),
}

fn process_text(out: &std::process::Output) -> String {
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
            return Some(format!("{bom}{}status: {status}{eol}{}", &body[..offset], &body[offset + line.len()..]));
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
/// still alive, a selected task is `running` (in the Data root or in a Staging copy), a selected
/// file cannot be read, the batch of `date` already exists, or the launcher is not on PATH or is
/// another build of `merlit` ([`checked_launcher`]). Otherwise sets `status: queued` in each
/// selected file of the Data root (nothing is committed: the base is not in git), spawns the
/// launcher (by its resolved path) detached with stdout and stderr appended to `batch-<date>.log`
/// in the Dashboard state folder and clears the Selection. When the launcher does not start, the
/// files are put back as they were and the Selection is kept. `on_end` is told how the launcher ended.
pub fn start(
    root: &Path,
    launcher: &Launcher,
    date: &str,
    ocr_cap: u32,
    slot: &BatchSlot,
    on_end: Option<EndHook>,
) -> Result<BatchStarted, StartError> {
    let names = selection(root);
    if names.is_empty() {
        return Err(StartError::Invalid(NOTHING_SELECTED.into()));
    }
    let mut last = slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(run) = last.as_mut() {
        if run.alive() {
            return Err(StartError::Conflict(format!(
                "a batch started from this dashboard is still running (process {}); wait for it to end",
                run.child.id()
            )));
        }
        *last = None;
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
        let text =
            fs::read_to_string(path).map_err(|e| StartError::Invalid(format!("cannot read tasks/{name}.md: {e}")))?;
        let task = parse_task(name, &text).map_err(|e| StartError::Invalid(format!("tasks/{name}.md: {e}")))?;
        if task.status == "running" {
            running.push(name.clone());
        }
        // The status of a task being run is written in the Staging copy only.
        for dir in running_in_batches(root, name) {
            running.push(format!("{name}, in {dir}"));
        }
        originals.push((path.clone(), text));
    }
    if !running.is_empty() {
        return Err(StartError::Invalid(running_refusal(&running)));
    }
    check_batch_free(root, date)?;
    check_unlocked(root).map_err(StartError::Conflict)?;
    // the runner that will be started, resolved and checked before anything is written
    let launcher = &checked_launcher(launcher).map_err(StartError::Invalid)?;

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

    let log = merlit_cli::ingest::state_file(root, &format!("batch-{date}.log"));
    let (child, warning) = match spawn_detached(root, launcher, date, ocr_cap, &log) {
        Ok(started) => started,
        Err(e) => {
            put_back(&originals);
            return Err(StartError::Io(format!("the launcher did not start, the tasks are as they were: {e}")));
        }
    };
    let mut warnings: Vec<String> = warning.into_iter().collect();
    *last = Some(Run::new(child, on_end));
    if let Err(e) = save_selection(root, &[]) {
        warnings.push(format!("the batch started, but the Selection could not be cleared: {e}"));
    }
    Ok(BatchStarted { tasks: names, date: date.to_string(), log: log.to_string_lossy().into_owned(), warnings })
}

/// Start's refusal when the batch of `date` exists: its Staging copy or its mirror is there (it
/// runs, or died), or it still holds Change sets to accept or reject.
pub fn check_batch_free(root: &Path, date: &str) -> Result<(), StartError> {
    use merlit_cli::tasks::changes;
    if changes::batch_exists(root, date) {
        return Err(StartError::Conflict(format!(
            "batch {date} already exists ({}): a batch of {date} was started; accept or reject its Change sets, or remove the folders",
            changes::batch_folders(root, date)
        )));
    }
    Ok(())
}

/// The launcher command, with stdout and stderr on `log` and no stdin.
fn launcher_command(root: &Path, program: &str, args: &[String], log: &fs::File) -> Result<Command, String> {
    let out = log.try_clone().map_err(|e| e.to_string())?;
    let err = log.try_clone().map_err(|e| e.to_string())?;
    let mut cmd = Command::new(program);
    cmd.args(args).current_dir(root).stdin(Stdio::null()).stdout(Stdio::from(out)).stderr(Stdio::from(err));
    merlit_cli::dataroot::pin_data_and_state(&mut cmd, root);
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
/// launcher's own children, claude and the `done` commands, share its hidden console instead of each opening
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
    match last.as_mut().map(Run::alive) {
        Some(true) => true,
        Some(false) => {
            *last = None;
            false
        }
        None => false,
    }
}

// ---- What a Batch runs -------------------------------------------------------

/// A task file as the batch runner reads it (`merlit tasks run`: the core's `Task::parse`, its
/// status read lossily, and `task_errors`, the task rules of `merlit check`): the task, and
/// whether the runner takes it as valid (a file that is not UTF-8 is not).
fn runner_view(name: &str, rel: &str, bytes: &[u8]) -> (merlit_core::tasks::Task, bool) {
    let task = merlit_core::tasks::Task::parse(name, &String::from_utf8_lossy(bytes));
    let valid = std::str::from_utf8(bytes).is_ok_and(|raw| merlit_core::tasks::task_errors(rel, raw).is_empty());
    (task, valid)
}

/// Why the runner skips a queued task (the core's `Skip`).
pub const INVALID_SKIP: &str = "invalid task file";
pub const PENDING_SKIP: &str = "its Change set waits to be accepted or rejected";
pub const CAP_SKIP: &str = "over the OCR cap";

/// One task the launcher runs after Start.
#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BatchTask {
    pub name: String,
    pub paper: String,
    /// Its status now ("queued" for one queued already).
    pub status: String,
    pub ocr_pages: u64,
    /// In the Selection (Start queues it); else queued already.
    pub selected: bool,
    /// The launcher runs it; else `skip` says why it skips it.
    pub runs: bool,
    /// `invalid task file` (the runner's `task_errors` rejects it; it spends no OCR page), `its
    /// Change set waits to be accepted or rejected` (it ran in an earlier batch: running it again
    /// would pay for it twice) or `over the OCR cap` (counted in the runner's order).
    pub skip: Option<&'static str>,
}

/// What a Start now would make the launcher run, and what that rests on.
#[derive(Debug)]
pub struct BatchPreview {
    pub date: String,
    /// Every task queued once Start has queued the Selection, in the launcher's order.
    pub tasks: Vec<BatchTask>,
    /// Each file read for it (path, bytes): the Selection's as Start would write it, the others as
    /// they are.
    pub files: Vec<(String, Vec<u8>)>,
}

/// What `merlit tasks run` would run after a Start of the Selection now, at `date` with
/// `ocr_cap`: the selected tasks, which Start sets to queued, and every other task queued in the
/// Data root, which the runner runs too. The files are listed in the runner's own order
/// (`merlit_cli::tasks::load_tasks`) and the decisions made by the runner's own code (the
/// core's `Task`, `task_errors` and `plan`). Refused as Start refuses (nothing selected, a selected
/// task missing or running, the batch of `date` started).
pub fn batch_preview(root: &Path, date: &str, ocr_cap: u32) -> Result<BatchPreview, StartError> {
    let names = selection(root);
    if names.is_empty() {
        return Err(StartError::Invalid(NOTHING_SELECTED.into()));
    }
    let list = list(root);
    let mut running = Vec::new();
    for name in &names {
        if let Some(e) = list.errors.iter().find(|e| &e.name == name) {
            return Err(StartError::Invalid(format!("tasks/{name}.md: {}", e.error)));
        }
        let Some(t) = list.tasks.iter().find(|t| &t.name == name) else {
            return Err(StartError::Invalid(format!("no such task: {name}")));
        };
        if t.status == "running" {
            running.push(name.clone());
        }
        running.extend(t.batch_running.iter().map(|dir| format!("{name}, in {dir}")));
    }
    if !running.is_empty() {
        return Err(StartError::Invalid(running_refusal(&running)));
    }
    check_batch_free(root, date)?;
    let mut queued = Vec::new();
    let mut files = Vec::new();
    for (task, path) in merlit_cli::tasks::load_tasks(root) {
        let name = task.name;
        let rel = format!("tasks/{name}.md");
        let selected = names.contains(&name);
        let text = fs::read(&path).map_err(|e| StartError::Invalid(format!("cannot read {rel}: {e}")))?;
        let (bytes, now) = if selected {
            let text = String::from_utf8_lossy(&text).into_owned();
            let Some(queued) = with_status(&text, "queued") else {
                return Err(StartError::Invalid(format!("{rel} has no `status:` line")));
            };
            let now = parse_task(&name, &text).map(|t| t.status).unwrap_or_default();
            (queued.into_bytes(), now)
        } else {
            (text, String::new())
        };
        let (task, valid) = runner_view(&name, &rel, &bytes);
        if task.status() != "queued" {
            if selected {
                return Err(StartError::Invalid(format!(
                    "{rel} would not read as queued to the batch runner once Start has set it, so it would not run"
                )));
            }
            continue;
        }
        let status = if selected { now } else { task.status().to_string() };
        let paper = task.paper().to_string();
        let row = BatchTask { name, paper, status, ocr_pages: task.ocr_pages(), selected, runs: true, skip: None };
        queued.push((row, valid));
        files.push((rel, bytes));
    }
    // As `run`: a task file `task_errors` rejects is skipped first and spends nothing, then a task whose
    // Change set waits (it is not run twice); then the OCR cap.
    let plan: Vec<merlit_core::tasks::Queued> = queued
        .iter()
        .map(|(t, valid)| merlit_core::tasks::Queued {
            valid: *valid,
            pages: t.ocr_pages,
            pending: merlit_cli::tasks::changes::pending_batch(root, &t.name),
        })
        .collect();
    let decisions = merlit_core::tasks::plan(&plan, u64::from(ocr_cap));
    let tasks = queued
        .into_iter()
        .zip(decisions)
        .map(|((mut t, _), skip)| {
            t.skip = skip.map(|s| match s {
                merlit_core::tasks::Skip::Invalid => INVALID_SKIP,
                merlit_core::tasks::Skip::Pending { .. } => PENDING_SKIP,
                merlit_core::tasks::Skip::Cap { .. } => CAP_SKIP,
            });
            t.runs = t.skip.is_none();
            t
        })
        .collect();
    Ok(BatchPreview { date: date.to_string(), tasks, files })
}

// ---- Batch review ------------------------------------------------------------

/// One path of a Change set, as the Batch review lists it.
#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Debug, Serialize, PartialEq)]
pub struct ReviewFile {
    pub path: String,
    /// `added`, `changed` or `removed`.
    pub kind: String,
    /// INDEX.md, library.bib or the records database: accepting regenerates them, it does not copy them.
    pub generated: bool,
    /// Size in bytes of the file before the task (None for an added file).
    pub before_bytes: Option<u64>,
    /// Size in bytes of the file the task left (None for a removed file).
    pub after_bytes: Option<u64>,
}

/// The Change set of one task of a batch.
#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Debug, Serialize, PartialEq)]
pub struct ReviewTask {
    pub task: String,
    /// `done`, or `failed` (its edits were dropped; the issue the launcher filed for it is the Change set).
    pub status: String,
    /// The guardrail's reason, or the agent's stop.
    pub note: String,
    pub paper: String,
    pub ocr_pages: u64,
    pub files: Vec<ReviewFile>,
}

/// The Change sets of one batch still to accept or reject, in the batch's order.
#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Debug, Serialize, PartialEq)]
pub struct ReviewBatch {
    pub date: String,
    pub tasks: Vec<ReviewTask>,
}

/// Every batch with a Change set left, newest first; `errors` names the ones that cannot be read.
#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Debug, Serialize, Default, PartialEq)]
pub struct BatchReview {
    pub batches: Vec<ReviewBatch>,
    pub errors: Vec<String>,
}

/// The Change sets of every batch of the Data root.
pub fn review(root: &Path) -> BatchReview {
    use merlit_cli::tasks::changes;
    let mut out = BatchReview::default();
    for date in changes::batch_dates(root) {
        let sets = match changes::batch_sets(root, &date) {
            Ok(sets) => sets,
            Err(e) => {
                out.errors.push(e);
                continue;
            }
        };
        let size = |set: &changes::ChangeSet, path: &str, after: bool| {
            changes::side_path(root, set, path, after).ok().and_then(|p| fs::metadata(p).ok()).map(|m| m.len())
        };
        let tasks = sets
            .iter()
            .map(|s| ReviewTask {
                task: s.task.clone(),
                status: s.status.clone(),
                note: s.note.clone(),
                paper: s.paper.clone(),
                ocr_pages: s.ocr_pages,
                files: s
                    .files
                    .iter()
                    .map(|f| ReviewFile {
                        path: f.path.clone(),
                        kind: f.kind.clone(),
                        generated: f.generated,
                        before_bytes: if f.kind == "added" { None } else { size(s, &f.path, false) },
                        after_bytes: if f.kind == "removed" { None } else { size(s, &f.path, true) },
                    })
                    .collect(),
            })
            .collect();
        out.batches.push(ReviewBatch { date, tasks });
    }
    out
}

/// A file of a Change set, its two sides as text (for the per-file diff the view draws).
#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Debug, Serialize, PartialEq)]
pub struct ReviewDiff {
    pub path: String,
    pub kind: String,
    /// Not shown as text: not UTF-8, or larger than `TEXT_LIMIT` bytes.
    pub binary: bool,
    pub before: Option<String>,
    pub after: Option<String>,
}

/// The most bytes of a side of a file the Batch review sends as text.
pub const TEXT_LIMIT: usize = 1_000_000;

#[derive(Debug, PartialEq)]
pub enum ReviewError {
    /// The request names something that is not there: 404.
    NotFound(String),
    /// The request is malformed: 422.
    Invalid(String),
    /// The Data root or the batch is not in a state that takes it (a changed file, a task not queued): 409.
    Conflict(String),
    Io(String),
}

/// A side of a Change set file as text; None for a side that is not text.
fn side_text(bytes: Option<Vec<u8>>) -> (Option<String>, bool) {
    match bytes {
        None => (None, false),
        Some(b) if b.len() > TEXT_LIMIT || b.contains(&0) => (None, true),
        Some(b) => match String::from_utf8(b) {
            Ok(t) => (Some(t), false),
            Err(_) => (None, true),
        },
    }
}

/// `path` of the Change set of `task` in the batch of `date`, with its two sides as text.
pub fn review_diff(root: &Path, date: &str, task: &str, path: &str) -> Result<ReviewDiff, ReviewError> {
    use merlit_cli::tasks::changes;
    if !merlit_core::tasks::valid_date(date) || !crate::issues::safe_name(task) {
        return Err(ReviewError::Invalid("not a batch date or a task name".into()));
    }
    let sets = changes::batch_sets(root, date).map_err(ReviewError::Io)?;
    let set = sets
        .iter()
        .find(|s| s.task == task)
        .ok_or_else(|| ReviewError::NotFound(format!("no Change set of {task} in batch {date}")))?;
    let file = set
        .files
        .iter()
        .find(|f| f.path == path)
        .ok_or_else(|| ReviewError::NotFound(format!("{path} is not in the Change set of {task}")))?;
    let (before, b_bin) = side_text(changes::read_side(root, set, path, false).map_err(ReviewError::Io)?);
    let (after, a_bin) = side_text(changes::read_side(root, set, path, true).map_err(ReviewError::Io)?);
    Ok(ReviewDiff { path: file.path.clone(), kind: file.kind.clone(), binary: b_bin || a_bin, before, after })
}

/// Accept (`accept`) or reject the Change sets of the batch of `date`, all of them or the named
/// tasks', with the CLI's own code (`merlit tasks accept|reject`, which takes the same
/// refusals); the message is what the command prints.
pub fn settle(root: &Path, accept: bool, date: &str, names: &[String]) -> Result<String, ReviewError> {
    use merlit_cli::tasks::{self, Refusal};
    if let Some(bad) = names.iter().find(|n| !crate::issues::safe_name(n)) {
        return Err(ReviewError::Invalid(format!("not a task name: {bad}")));
    }
    let mut out = Vec::new();
    let result = if accept {
        let mut hooks = tasks::System {
            exe: std::env::current_exe().unwrap_or_default(),
            claude: "claude".into(),
            digiplot_exe: None,
        };
        tasks::accept::accept(root, date, names, &mut hooks, &mut out)
    } else {
        tasks::accept::reject(root, date, names, &mut out)
    };
    match result {
        Ok(_) => Ok(String::from_utf8_lossy(&out).trim().to_string()),
        Err(Refusal::User(m)) => Err(ReviewError::Conflict(m)),
        Err(Refusal::Fault(f)) => Err(ReviewError::Io(f.message())),
    }
}

// ---- Batch log -------------------------------------------------------------

#[cfg_attr(test, derive(tsify::Tsify))]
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

/// The newest `batch-<date>.log` of the Dashboard state folder, or None when there is none.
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
        file: merlit_cli::ingest::state_file(root, &format!("batch-{date}.log")).to_string_lossy().into_owned(),
        date,
        text,
        size,
        truncated: cut,
    })
}

/// Open `file` with the operating system's default application, detached. In tests the start is
/// only recorded (`figures::LAUNCH`, program `open-default`), so no test opens a window.
#[cfg(test)]
pub fn open_default(file: &std::path::Path) -> std::io::Result<()> {
    crate::figures::LAUNCH(std::path::Path::new("open-default"), &[file.as_os_str()])
}

/// Open `file` with the operating system's default application, detached.
#[cfg(not(test))]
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

/// Start a desktop program on one file, detached from this server (it outlives it), with no
/// output kept (`merlit_cli::spawn::gui`).
pub fn spawn_gui(exe: &std::path::Path, file: &std::path::Path) -> std::io::Result<()> {
    #[cfg(test)]
    return crate::figures::LAUNCH(exe, &[file.as_os_str()]);
    #[cfg(not(test))]
    merlit_cli::spawn::gui(exe, [file])
}

/// A Change set recorded the way `merlit tasks run` records one, for the tests of the Batch
/// review: `before` and `after` are the files (path, bytes) of the Staging copy as the task found
/// it and left it.
#[cfg(test)]
pub(crate) fn test_change_set(
    root: &Path,
    date: &str,
    task: &str,
    seq: usize,
    status: &str,
    before: &[(&str, &[u8])],
    after: &[(&str, &[u8])],
) {
    use merlit_cli::tasks::changes;
    let dir = root.with_extension(format!("{date}-{task}.sets"));
    let _ = fs::remove_dir_all(&dir);
    let (base, work) = (dir.join("base"), dir.join("work"));
    for (side, files) in [(&base, before), (&work, after)] {
        fs::create_dir_all(side).unwrap();
        for (path, bytes) in files {
            let file = side.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, bytes).unwrap();
        }
    }
    let files = changes::diff(&changes::snapshot(&base).unwrap(), &changes::snapshot(&work).unwrap());
    let set = changes::ChangeSet {
        task: task.into(),
        batch: date.into(),
        seq,
        status: status.into(),
        note: if status == "failed" { "agent exited 1: boom".into() } else { String::new() },
        paper: "P".into(),
        ocr_pages: 0,
        files,
    };
    changes::write_change_set(root, &set, &base, &work).unwrap();
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The exit of a run is told once to the hook whoever asks first (here the caller of `slot_alive`,
    /// then nobody but the watcher), and the slot is free after.
    #[test]
    fn the_end_of_a_run_is_told_once_whoever_reaps_it() {
        use std::sync::{mpsc, Arc};
        for asked_here in [true, false] {
            let child =
                Command::new(std::env::current_exe().unwrap()).arg("--list").stdout(Stdio::null()).spawn().unwrap();
            let (tx, rx) = mpsc::channel();
            let slot: Arc<BatchSlot> =
                Arc::new(Mutex::new(Some(Run::new(child, Some(Box::new(move |exit| tx.send(exit).unwrap()))))));
            watch(slot.clone());
            let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
            while asked_here && slot_alive(&slot) {
                assert!(std::time::Instant::now() < end, "the run does not end");
            }
            let exit = rx.recv_timeout(std::time::Duration::from_secs(60)).expect("the hook is called");
            assert!(exit.is_some_and(|e| e.success()), "{exit:?}");
            assert!(rx.recv_timeout(std::time::Duration::from_millis(1200)).is_err(), "the hook is called once");
            assert!(!slot_alive(&slot));
            assert!(slot.lock().unwrap().is_none());
        }
    }

    // How a task file is read (status, paper, OCR pages, validity) is the runner's own code, the
    // core's `Task` and `task_errors`; the core's `a_task_is_read_as_tasks_py_read_it` holds that
    // reading against the one tools/base/tasks.py made of the samples this module tested it with.

    /// The steps of `merlit tasks run` with the agent replaced: it runs nothing, and the
    /// check, the `done` commands and the regeneration pass. Records the tasks it was asked to run.
    struct NoAgent {
        exe: PathBuf,
        ran: Vec<String>,
    }

    impl merlit_cli::tasks::Hooks for NoAgent {
        fn exe(&self) -> &Path {
            &self.exe
        }
        fn run_agent(
            &mut self,
            task: &merlit_core::tasks::Task,
            _cwd: &Path,
            _source: &Path,
            _timeout: u64,
            _log: &Path,
            _budget: f64,
            _day: &str,
        ) -> Result<(i32, String), merlit_cli::tasks::Fault> {
            self.ran.push(task.name.clone());
            Ok((0, String::new()))
        }
        fn check_errors(
            &mut self,
            _root: &Path,
            _source: Option<&Path>,
        ) -> Result<Vec<merlit_core::check::Failure>, merlit_cli::tasks::Fault> {
            Ok(vec![])
        }
        fn run_shell(
            &mut self,
            _command: &str,
            _cwd: &Path,
            _source: &Path,
            _timeout: u64,
        ) -> Result<(i32, String), merlit_cli::tasks::Fault> {
            Ok((0, String::new()))
        }
        fn regenerate(&mut self, _root: &Path) -> Result<Option<String>, merlit_cli::tasks::Fault> {
            Ok(None)
        }
    }

    /// What `batch_preview` says the runner runs is what the runner's own `run` decides, on the
    /// same files: the order (`x-2` before `x`, case as the platform sorts it), invalid task files
    /// skipped without spending, the OCR cap.
    #[test]
    fn the_batch_preview_is_what_the_runners_own_run_decides() {
        let root = std::env::temp_dir().join(format!("merlit-launcher-drift-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("tasks")).unwrap();
        let task = |status: &str, pages: u32| {
            format!("---\nstatus: {status}\npaper: P\nallowed: [notes/*.md]\ndone: [true]\nocr_pages: {pages}\n---\nDo it.\n")
        };
        let files = [
            ("x", task("queued", 2)),
            ("x-2", task("queued", 2)),
            ("a-task", task("queued", 1)),
            ("B-task", task("queued", 1)),
            ("inv", "---\nstatus: queued\npaper: P\ndone: [true]\nocr_pages: 1\n---\nno allowed\n".to_string()),
            ("empty", "---\nstatus: queued\npaper: P\nallowed: [a]\ndone: [true]\nocr_pages: 0\n---\n\n".to_string()),
            // the launcher could not set these statuses (lone CRs; two status lines): both skipped as
            // invalid, where tasks.py ran the first and stopped on it
            ("cr", task("queued", 1).replace('\n', "\r")),
            ("dup", task("queued", 1).replacen("paper:", "status: queued\npaper:", 1)),
            ("done-one", task("done", 0)),
            ("sel", task("failed", 0)),
            ("sel-big", task("done", 3)),
        ];
        for (name, text) in &files {
            fs::write(root.join(format!("tasks/{name}.md")), text).unwrap();
        }
        // not UTF-8: the runner reads its status lossily and takes it as invalid
        let mut latin = task("queued", 0).into_bytes();
        latin.extend(b"caf\xe9\n");
        fs::write(root.join("tasks/latin.md"), latin).unwrap();
        fs::write(root.join("tasks/README.md"), "# Tasks\n").unwrap();
        // queued, valid, but its Change set of an earlier batch still waits: it is not run (and paid for) twice
        fs::write(root.join("tasks/waiting.md"), task("queued", 2)).unwrap();
        test_change_set(&root, "2098-12-31", "waiting", 0, "done", &[], &[("notes/waiting.md", b"x\n")]);
        set_selection(&root, &["sel".to_string(), "sel-big".to_string()]).unwrap();
        let (date, cap) = ("2099-01-01", 5);

        let preview = batch_preview(&root, date, cap).unwrap();
        let shown: Vec<(String, bool, Option<&str>)> =
            preview.tasks.iter().map(|t| (t.name.clone(), t.runs, t.skip)).collect();

        // Start (its launcher a stand-in that does nothing), then the runner on what Start queued
        let slot = Mutex::new(None);
        let stub = Launcher { program: std::env::current_exe().unwrap().display().to_string(), args: vec![] };
        start(&root, &stub, date, cap, &slot, None).unwrap();
        let mut hooks = NoAgent { exe: std::env::current_exe().unwrap(), ran: vec![] };
        let options =
            merlit_cli::tasks::run::Options { ocr_cap: i64::from(cap), date: Some(date.into()), ..Default::default() };
        let mut out = Vec::new();
        let code = merlit_cli::tasks::run::run(&root, &options, &mut hooks, &mut out).unwrap();
        assert_eq!(code, 0, "{}", String::from_utf8_lossy(&out));
        let rows = merlit_cli::tasks::run::report_rows(&root, date).unwrap();
        let decided: Vec<(String, bool, Option<&str>)> = rows
            .iter()
            .map(|(name, status, note)| {
                let skip = if note.starts_with("skipped: invalid task file") {
                    Some(INVALID_SKIP)
                } else if note.starts_with("skipped: its Change set of batch 2098-12-31 waits") {
                    Some(PENDING_SKIP)
                } else if note.starts_with("skipped:") && note.contains("would pass the cap") {
                    Some(CAP_SKIP)
                } else {
                    None
                };
                (name.clone(), status == "done", skip)
            })
            .collect();
        assert_eq!(shown, decided);
        let runs: Vec<&str> = preview.tasks.iter().filter(|t| t.runs).map(|t| t.name.as_str()).collect();
        assert_eq!(hooks.ran, runs);
        // the case the test is about: both orders and every kind of skip are in it
        let names: Vec<&str> = shown.iter().map(|t| t.0.as_str()).collect();
        let at = |n: &str| names.iter().position(|m| *m == n).unwrap();
        assert!(at("x-2") < at("x"));
        assert!(shown.iter().any(|t| t.2 == Some(INVALID_SKIP)) && shown.iter().any(|t| t.2 == Some(CAP_SKIP)));
        assert!(shown.iter().any(|t| t.0 == "waiting" && !t.1 && t.2 == Some(PENDING_SKIP)), "{shown:?}");
        assert!(!names.contains(&"done-one"));
        for name in ["latin", "inv", "cr", "dup"] {
            assert!(shown.iter().any(|t| t.0 == name && t.2 == Some(INVALID_SKIP)), "{name}");
        }
        // Start queued the two selected tasks in the Data root itself, and the batch left every task file as it was
        let status =
            |n: &str| parse_task(n, &fs::read_to_string(root.join(format!("tasks/{n}.md"))).unwrap()).unwrap().status;
        assert_eq!(
            (status("sel"), status("sel-big"), status("done-one")),
            ("queued".into(), "queued".into(), "done".into())
        );
        let _ = fs::remove_dir_all(merlit_cli::dataroot::state_root(&root).unwrap());
        let _ = fs::remove_dir_all(&root);
    }

    /// A stand-in for the batch runner that would run for a minute.
    fn sleeping_runner() -> (&'static str, Vec<String>) {
        if cfg!(windows) {
            ("ping", vec!["-n".into(), "60".into(), "127.0.0.1".into()])
        } else {
            ("sleep", vec!["60".into()])
        }
    }

    fn alive(pid: u32) -> bool {
        if cfg!(windows) {
            let out =
                Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"]).output().unwrap();
            String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
        } else {
            Command::new("kill").args(["-0", &pid.to_string()]).status().is_ok_and(|s| s.success())
        }
    }

    /// Run by `the_detached_runner_outlives_the_dashboard` in a process of its own, which stands for
    /// the Dashboard: starts the stand-in runner as Start does (`spawn_detached_args`), writes its
    /// process id, then waits to be killed. Does nothing when run alone.
    #[test]
    #[ignore = "a helper process of the_detached_runner_outlives_the_dashboard"]
    fn detach_helper() {
        let Some(dir) = std::env::var_os("MERLIT_DETACH_TEST_DIR").map(PathBuf::from) else {
            return;
        };
        let (program, args) = sleeping_runner();
        let (child, warning) = spawn_detached_args(&dir, program, &args, &dir.join("runner.log")).unwrap();
        fs::write(dir.join("runner.tmp"), format!("{}\n{}\n", child.id(), warning.unwrap_or_default())).unwrap();
        fs::rename(dir.join("runner.tmp"), dir.join("runner.pid")).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(120));
    }

    /// Start's runner is detached: when the Dashboard's process is killed, the runner keeps running
    /// (Windows: `CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP`, with `CREATE_BREAKAWAY_FROM_JOB` when
    /// the job allows it; Unix: a process group of its own), with the same flags whatever the runner
    /// program (they were tasks.py's and are now `merlit tasks run`'s).
    // scenario: dashboard/Batch outlives the Dashboard
    #[test]
    fn the_detached_runner_outlives_the_dashboard() {
        let dir = std::env::temp_dir().join(format!("merlit-detach-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut parent = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "tasks::tests::detach_helper", "--test-threads", "1"])
            .env("MERLIT_DETACH_TEST_DIR", &dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let written = loop {
            if let Ok(text) = fs::read_to_string(dir.join("runner.pid")) {
                break text;
            }
            assert!(std::time::Instant::now() < deadline, "the helper did not start the runner");
            std::thread::sleep(std::time::Duration::from_millis(100));
        };
        let pid: u32 = written.lines().next().unwrap().parse().unwrap();
        assert!(alive(pid), "the runner did not start");
        parent.kill().unwrap();
        parent.wait().unwrap();
        std::thread::sleep(std::time::Duration::from_secs(2));
        let survived = alive(pid);
        merlit_cli::ingest::kill_tree(pid);
        assert!(survived, "the runner died with the process that started it ({written})");
        let _ = fs::remove_dir_all(&dir);
    }

    /// A stand-in `merlit` in `dir` whose `--version` prints `said`.
    fn fake_cli(dir: &Path, said: &str) -> PathBuf {
        fs::create_dir_all(dir).unwrap();
        if cfg!(windows) {
            let path = dir.join("merlit.cmd");
            fs::write(&path, format!("@echo {said}\r\n")).unwrap();
            path
        } else {
            let path = dir.join("merlit");
            fs::write(&path, format!("#!/bin/sh\necho '{said}'\n")).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            }
            path
        }
    }

    fn run_launcher(program: &Path) -> Launcher {
        Launcher { program: program.display().to_string(), args: vec!["tasks".into(), "run".into()] }
    }

    // scenario: dashboard/Other build of merlit is refused
    #[test]
    fn the_launcher_must_be_this_servers_build_of_the_cli() {
        let dir = std::env::temp_dir().join(format!("merlit-handshake-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        // the same build: run by its absolute path, its arguments kept
        let same = fake_cli(&dir.join("same"), &cli_version_line());
        let got = checked_launcher(&run_launcher(&same)).unwrap();
        assert!(Path::new(&got.program).is_absolute(), "{}", got.program);
        assert_eq!(fs::canonicalize(&got.program).unwrap(), fs::canonicalize(&same).unwrap());
        assert_eq!(got.args, ["tasks", "run"]);
        // a stale install: refused, with what it says and how to install the right one
        let stale = fake_cli(&dir.join("stale"), "merlit 0.1.0 (build 0000000000000000)");
        let err = checked_launcher(&run_launcher(&stale)).unwrap_err();
        for part in [
            "another build of merlit",
            "says `merlit 0.1.0 (build 0000000000000000)`",
            &cli_version_line(),
            "install.ps1",
        ] {
            assert!(err.contains(part), "{part}: {err}");
        }
        assert!(
            cli_version_line().starts_with(&format!("merlit {} (build ", env!("CARGO_PKG_VERSION")))
                && !cli_version_line().ends_with("(build 0000000000000000)")
        );
        // no such program
        let err = checked_launcher(&Launcher { program: "no-such-merlit-launcher".into(), args: vec![] }).unwrap_err();
        assert!(err.contains("not a program on PATH") && err.contains("install.ps1"), "{err}");
        // another program (a launcher of the user's own) is only resolved
        let other = std::env::current_exe().unwrap().display().to_string();
        let other = checked_launcher(&Launcher { program: other, args: vec!["--version".into()] }).unwrap();
        assert!(Path::new(&other.program).is_absolute() && other.args == ["--version"]);
        let _ = fs::remove_dir_all(&dir);
    }

    const LOCK_TEXT: &str = "machine = \"{M}\"\nkind = \"ingest\"\nstarted = \"2026-12-11T09:00:00\"\npid = 4242\n";

    #[test]
    fn a_lock_of_this_machine_with_a_dead_pid_is_free_for_start_but_not_another_machines() {
        let root = std::env::temp_dir().join(format!("merlit-lock-free-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        assert!(check_unlocked_as(&root, "PC-A", &|_| true).is_ok());
        fs::write(root.join(".lock"), LOCK_TEXT.replace("{M}", "PC-A")).unwrap();
        assert!(check_unlocked_as(&root, "PC-A", &|_| false).is_ok());
        assert!(check_unlocked_as(&root, "PC-A", &|_| true).unwrap_err().contains("PC-A"));
        assert!(check_unlocked_as(&root, "PC-B", &|_| false).unwrap_err().contains("PC-A"));
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Locked Data root is shown and refuses a start
    #[test]
    fn start_is_refused_while_the_data_root_is_locked() {
        let root = std::env::temp_dir().join(format!("merlit-lock-start-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("tasks")).unwrap();
        let text = "---\nstatus: failed\npaper: P\nallowed: [notes/*.md]\ndone: [true]\nocr_pages: 0\n---\nDo it.\n";
        fs::write(root.join("tasks/a.md"), text).unwrap();
        fs::write(root.join(".lock"), LOCK_TEXT.replace("{M}", "OTHER-DESKTOP")).unwrap();
        set_selection(&root, &["a".to_string()]).unwrap();
        let slot = Mutex::new(None);
        match start(&root, &run_launcher(&root.join("none")), "2099-01-03", 0, &slot, None) {
            Err(StartError::Conflict(m)) => assert!(m.contains("OTHER-DESKTOP") && m.contains("ingest"), "{m}"),
            Err(_) => panic!("refused, but not as a lock Conflict"),
            Ok(_) => panic!("started"),
        }
        assert_eq!(fs::read_to_string(root.join("tasks/a.md")).unwrap(), text);
        assert_eq!(selection(&root), ["a"]);
        assert_eq!(lock_holder(&root).unwrap().machine, "OTHER-DESKTOP");
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Other build of merlit is refused
    #[test]
    fn start_refuses_a_stale_cli_before_writing_anything() {
        let root = std::env::temp_dir().join(format!("merlit-stale-start-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("tasks")).unwrap();
        let text = "---\nstatus: failed\npaper: P\nallowed: [notes/*.md]\ndone: [true]\nocr_pages: 0\n---\nDo it.\n";
        fs::write(root.join("tasks/a.md"), text).unwrap();
        set_selection(&root, &["a".to_string()]).unwrap();
        let stale = fake_cli(&root.join(".scratch/bin"), "merlit 0.0.9 (build 1)");
        let slot = Mutex::new(None);
        match start(&root, &run_launcher(&stale), "2099-01-02", 0, &slot, None) {
            Err(StartError::Invalid(m)) => assert!(m.contains("another build of merlit"), "{m}"),
            Err(_) => panic!("refused, but not as a stale launcher"),
            Ok(_) => panic!("started"),
        }
        assert_eq!(fs::read_to_string(root.join("tasks/a.md")).unwrap(), text);
        assert_eq!(selection(&root), ["a"]);
        assert!(slot.lock().unwrap().is_none());
        assert!(!merlit_cli::ingest::state_file(&root, "batch-2099-01-02.log").exists());
        let _ = fs::remove_dir_all(&root);
    }

    /// The Batch review lists the Change sets with their files, shows a file's two sides, and accepts
    /// or rejects through the CLI's own code, with its refusals.
    // scenario: dashboard/Change set is reviewed by file
    // scenario: dashboard/Change sets are accepted or rejected
    #[test]
    fn the_batch_review_lists_shows_accepts_and_rejects_change_sets() {
        let root = std::env::temp_dir().join(format!("merlit-review-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("tasks")).unwrap();
        fs::create_dir_all(root.join("notes")).unwrap();
        for n in ["a", "b", "c"] {
            fs::write(
                root.join(format!("tasks/{n}.md")),
                format!(
                    "---\nstatus: queued\npaper: P\nallowed: [notes/*.md]\ndone: [true]\nocr_pages: 0\n---\nDo {n}.\n"
                ),
            )
            .unwrap();
        }
        fs::write(root.join("notes/old.md"), "old\nsame\n").unwrap();
        let date = "2099-02-03";
        test_change_set(
            &root,
            date,
            "a",
            0,
            "done",
            &[("notes/old.md", b"old\nsame\n")],
            &[("notes/old.md", b"new\nsame\n"), ("notes/a.md", b"a\n")],
        );
        test_change_set(
            &root,
            date,
            "b",
            1,
            "done",
            &[],
            &[("notes/b.md", b"b\n"), ("notes/blob.bin", &[0xff, 0xfe, 0, 1])],
        );
        test_change_set(&root, date, "c", 2, "failed", &[], &[]);

        // the list: batches newest first, each task with its files, kinds and sizes
        let listed = review(&root);
        assert!(listed.errors.is_empty(), "{:?}", listed.errors);
        assert_eq!(listed.batches.len(), 1);
        let batch = &listed.batches[0];
        assert_eq!(batch.date, date);
        assert_eq!(
            batch.tasks.iter().map(|t| (t.task.as_str(), t.status.as_str())).collect::<Vec<_>>(),
            [("a", "done"), ("b", "done"), ("c", "failed")]
        );
        let files: Vec<(&str, &str, Option<u64>, Option<u64>)> = batch.tasks[0]
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.kind.as_str(), f.before_bytes, f.after_bytes))
            .collect();
        assert_eq!(files, [("notes/a.md", "added", None, Some(2)), ("notes/old.md", "changed", Some(9), Some(9))]);
        assert_eq!(batch.tasks[2].note, "agent exited 1: boom");

        // a file's two sides as text; a binary one has none; the refusals
        let d = review_diff(&root, date, "a", "notes/old.md").unwrap();
        assert_eq!(
            (d.before.as_deref(), d.after.as_deref(), d.binary, d.kind.as_str()),
            (Some("old\nsame\n"), Some("new\nsame\n"), false, "changed")
        );
        let d = review_diff(&root, date, "a", "notes/a.md").unwrap();
        assert_eq!((d.before, d.after.as_deref(), d.kind.as_str()), (None, Some("a\n"), "added"));
        let d = review_diff(&root, date, "b", "notes/blob.bin").unwrap();
        assert!(d.binary && d.before.is_none() && d.after.is_none());
        assert!(matches!(review_diff(&root, date, "a", "notes/b.md"), Err(ReviewError::NotFound(_))));
        assert!(matches!(review_diff(&root, date, "zzz", "x"), Err(ReviewError::NotFound(_))));
        assert!(matches!(review_diff(&root, "tomorrow", "a", "x"), Err(ReviewError::Invalid(_))));
        assert!(matches!(review_diff(&root, date, "../a", "x"), Err(ReviewError::Invalid(_))));
        assert!(matches!(settle(&root, true, date, &["../a".to_string()]), Err(ReviewError::Invalid(_))));

        // accept b: copied into the Data root, its status set, its Change set gone
        assert_eq!(
            settle(&root, true, date, &["b".to_string()]).unwrap(),
            format!("accepted: b (batch {date}); 2 file(s) copied into the Data root")
        );
        assert_eq!(fs::read_to_string(root.join("notes/b.md")).unwrap(), "b\n");
        assert!(fs::read_to_string(root.join("tasks/b.md")).unwrap().contains("status: accepted"));
        assert_eq!(review(&root).batches[0].tasks.iter().map(|t| t.task.as_str()).collect::<Vec<_>>(), ["a", "c"]);

        // the user edits the file a changes: accept refuses, naming it, and changes nothing
        fs::write(root.join("notes/old.md"), "old\nedited\n").unwrap();
        match settle(&root, true, date, &["a".to_string()]) {
            Err(ReviewError::Conflict(m)) => {
                assert!(m.contains("notes/old.md") && m.contains("nothing was accepted"), "{m}")
            }
            other => panic!("{other:?}"),
        }
        assert!(
            !root.join("notes/a.md").exists()
                && fs::read_to_string(root.join("tasks/a.md")).unwrap().contains("status: queued")
        );
        // the whole batch is rejected instead
        assert_eq!(settle(&root, false, date, &[]).unwrap(), format!("rejected: a, c (batch {date})"));
        assert!(fs::read_to_string(root.join("tasks/a.md")).unwrap().contains("status: rejected"));
        assert_eq!(fs::read_to_string(root.join("notes/old.md")).unwrap(), "old\nedited\n");
        assert!(review(&root).batches.is_empty());
        assert!(matches!(settle(&root, true, date, &[]), Err(ReviewError::Conflict(_))));
        let _ = fs::remove_dir_all(merlit_cli::dataroot::state_root(&root).unwrap());
        let _ = fs::remove_dir_all(&root);
    }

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

    // scenario: dashboard/Made task joins the Selection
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
        let sel = select_generated(
            &root,
            &[r("c", "created"), r("b", "exists"), r("a", "exists"), r("ghost", "created"), r("x", "skipped")],
        )
        .unwrap();
        assert_eq!(sel, ["b", "c", "a"]);
        assert_eq!(selection(&root), ["b", "c", "a"]);
        // nothing new: the saved Selection is left alone
        assert_eq!(select_generated(&root, &[r("a", "exists")]).unwrap(), ["b", "c", "a"]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn launcher_parse() {
        let l = Launcher::parse("merlit  tasks run").unwrap();
        assert_eq!(l.program, "merlit");
        assert_eq!(l.args, ["tasks", "run"]);
        assert!(Launcher::parse("   ").is_none());
    }

    #[test]
    fn latest_log_is_the_newest_date_and_is_cut_at_a_line() {
        let root = std::env::temp_dir().join(format!("tasks-log-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        assert!(latest_log(&root).is_none());
        let dir = state_dir(&root);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("batch-2026-11-23.log"), "old\n").unwrap();
        fs::write(dir.join("selection.json"), "{}").unwrap();
        let line = "0123456789 progress line\n";
        let big = line.repeat((LOG_TAIL_BYTES as usize / line.len()) * 2);
        fs::write(dir.join("batch-2026-11-24.log"), &big).unwrap();
        let t = latest_log(&root).unwrap();
        assert_eq!(t.date, "2026-11-24");
        assert_eq!(t.file, merlit_cli::ingest::state_file(&root, "batch-2026-11-24.log").to_string_lossy());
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
