//! `merlit tasks`: list and run the tasks in ROOT/tasks/ (format: tasks/README.md), formerly
//! `tools/base/tasks.py`. The texts, rules and decisions are the core's
//! (`merlit_core::tasks`); this module does the process and file work. The data is not in git
//! (ADR 0016), so a batch never touches the Data root while it runs (ADR 0017).
//!
//! - `list` prints every task: name, status, OCR pages, paper.
//! - `run` makes a batch ([`run::run`]): a Staging copy of the Data root in the state folder
//!   ([`changes`]); each `queued` task runs as a separate `claude -p` process in it, its
//!   `done` commands and checks too, and ends in a Change set (the files it changed, with their
//!   before and after content) judged by the guardrail; then the morning report.
//! - `accept DATE [TASK ...]` copies the Change sets of the batch (or of the named tasks) into the
//!   Data root, refusing a file that changed there since, and marks the tasks `accepted`; `reject
//!   DATE [TASK ...]` drops them and marks the tasks `rejected` ([`accept`]).
//! - `generate` fills tasks/ (and issues/) from the base itself; `backfill` makes the records tasks
//!   a synthesis question needs ([`generate`]).
//!
//! The agent, the `done` commands, the check and the regeneration of the generated files go through
//! [`Hooks`], so tests can replace them (they never start a real agent).

pub mod accept;
pub mod changes;
pub mod generate;
pub mod proc;
pub mod run;

use std::io::Write;
use std::path::{Path, PathBuf};

use merlit_core::check::Failure;
use merlit_core::tasks::{Task, TASKS_DIR};

/// An error as tasks.py raised it: an exception (its Python class name and message, as a failed
/// task's note shows `<Class>: <message>`), or the user's Ctrl-C.
#[derive(Debug, Clone, PartialEq)]
pub enum Fault {
    Error { kind: &'static str, message: String },
    Interrupted,
}

impl Fault {
    pub fn error(kind: &'static str, message: impl Into<String>) -> Fault {
        Fault::Error { kind, message: message.into() }
    }

    pub fn runtime(message: impl Into<String>) -> Fault {
        Fault::error("RuntimeError", message)
    }

    /// `str(e)`: the message.
    pub fn message(&self) -> String {
        match self {
            Fault::Error { message, .. } => message.clone(),
            Fault::Interrupted => "interrupted".into(),
        }
    }

    /// `f"{type(e).__name__}: {str(e)[:limit]}"`.
    pub fn note(&self, limit: usize) -> String {
        match self {
            Fault::Error { kind, message } => format!("{kind}: {}", merlit_core::pytext::head(message, limit)),
            Fault::Interrupted => "KeyboardInterrupt: ".into(),
        }
    }
}

fn os_error(e: std::io::Error) -> Fault {
    Fault::error("OSError", e.to_string())
}

/// A refusal to report to the user (`error: ...`, exit code 1), not a bug.
#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    User(String),
    Fault(Fault),
}

impl From<Fault> for Refusal {
    fn from(f: Fault) -> Refusal {
        Refusal::Fault(f)
    }
}

/// The steps of a batch that tests replace. Every method but [`Hooks::exe`] has the real behaviour
/// as its default (also callable as the `default_*` functions of [`run`]).
pub trait Hooks {
    /// The `merlit` the agents and `done` commands run: MERLIT_BIN and first on PATH.
    fn exe(&self) -> &Path;

    /// The agent program looked up on PATH (`claude`).
    fn claude(&self) -> &str {
        "claude"
    }

    /// Run one task's agent in the Staging copy `cwd` (`source`: the Data root it was made from):
    /// (exit code, tail of its output). `issue_day`: the date of the issues it files.
    #[allow(clippy::too_many_arguments)]
    fn run_agent(
        &mut self,
        task: &Task,
        cwd: &Path,
        source: &Path,
        timeout: u64,
        log: &Path,
        budget: f64,
        issue_day: &str,
    ) -> Result<(i32, String), Fault> {
        let mcp = log.with_file_name(format!("{}.mcp.json", task.name));
        let command = match agent_command(task, self.claude(), budget, issue_day, self.digiplot_exe().as_deref(), &mcp)
        {
            Ok(command) => command,
            // the task fails, the batch goes on
            Err(why) => return Ok((1, why)),
        };
        proc::run_agent(&command, &task.body, cwd, source, timeout, log, self.exe())
    }

    /// digiplot's desktop executable (the `digiplot_exe` machine setting): a digitising task starts
    /// `digiplot-mcp` from the same folder.
    fn digiplot_exe(&self) -> Option<PathBuf> {
        None
    }

    /// The errors `merlit check` finds under `root`; for a Staging copy, `source` is the Data
    /// root it was made from (the OCR responses the copy leaves out are read there).
    fn check_errors(&mut self, root: &Path, source: Option<&Path>) -> Result<Vec<Failure>, Fault> {
        Ok(crate::check::check_from(root, source).errors)
    }

    /// One `done` command through the shell, in the Staging copy `cwd` made from `source`: (exit code, tail of its output).
    fn run_shell(&mut self, command: &str, cwd: &Path, source: &Path, timeout: u64) -> Result<(i32, String), Fault> {
        proc::run_shell(command, cwd, source, timeout, self.exe())
    }

    /// Rewrite INDEX.md, library.bib and the records database of `root` from its papers. Some(warning)
    /// when the records database could not be rebuilt (a records.yaml does not validate) and was left as it was.
    fn regenerate(&mut self, root: &Path) -> Result<Option<String>, Fault> {
        run::default_regenerate(root)
    }
}

/// The real steps: `claude` on PATH, `exe` for the agents and the `done` commands.
pub struct System {
    pub exe: PathBuf,
    pub claude: String,
    pub digiplot_exe: Option<PathBuf>,
}

impl Hooks for System {
    fn exe(&self) -> &Path {
        &self.exe
    }

    fn claude(&self) -> &str {
        &self.claude
    }

    fn digiplot_exe(&self) -> Option<PathBuf> {
        self.digiplot_exe.clone()
    }
}

/// The `digiplot-mcp` program beside `digiplot_exe`.
pub fn digiplot_mcp_exe(digiplot_exe: Option<&Path>) -> Result<PathBuf, String> {
    let exe = digiplot_exe.ok_or("digiplot_exe is not set in the machine settings (env/<MACHINE>/settings.toml): a digitising task starts digiplot-mcp from its folder")?;
    let mcp = exe.with_file_name(if cfg!(windows) { "digiplot-mcp.exe" } else { "digiplot-mcp" });
    if mcp.is_file() {
        Ok(mcp)
    } else {
        Err(format!("{} is not a file: digiplot-mcp must sit beside digiplot_exe ({})", mcp.display(), exe.display()))
    }
}

/// The `claude -p` command of a task. A digitising task also gets `--mcp-config` naming digiplot's
/// MCP server (the batch agent runs with `--strict-mcp-config`, so it sees none of the user's), written to `mcp_config`.
pub fn agent_command(
    task: &Task,
    claude: &str,
    budget: f64,
    issue_day: &str,
    digiplot_exe: Option<&Path>,
    mcp_config: &Path,
) -> Result<Vec<String>, String> {
    use merlit_core::tasks as core;
    let command = core::agent_command(task, claude, budget, issue_day);
    if !core::digitises(task) {
        return Ok(command);
    }
    let mcp = digiplot_mcp_exe(digiplot_exe)?;
    if let Some(dir) = mcp_config.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(mcp_config, core::digiplot_mcp_config(&mcp.to_string_lossy()))
        .map_err(|e| format!("cannot write {}: {e}", mcp_config.display()))?;
    Ok(core::with_mcp_config(command, &mcp_config.to_string_lossy()))
}

/// The `*.md` files of the folder `dir` as Python's `sorted(dir.glob("*.md"))` lists them (on
/// Windows matched and sorted case-insensitively), README.md left out.
pub fn md_files(dir: &Path) -> Vec<String> {
    let windows = cfg!(windows);
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten().filter(|e| e.path().is_file()).map(|e| e.file_name().to_string_lossy().into_owned()).collect()
        })
        .unwrap_or_default();
    names.retain(|n| {
        let l = n.to_lowercase();
        (if windows { l.ends_with(".md") } else { n.ends_with(".md") }) && l != "readme.md"
    });
    if windows {
        names.sort_by_cached_key(|n| (n.to_lowercase(), n.clone()));
    } else {
        names.sort();
    }
    names
}

/// The stem of a file name (`x.md` -> `x`).
pub fn stem(name: &str) -> &str {
    name.rfind('.').filter(|&i| i > 0).map_or(name, |i| &name[..i])
}

/// A file read as Python's `read_text` read it (universal newlines); lossy where it was strict.
pub fn read_text(path: &Path) -> std::io::Result<String> {
    std::fs::read(path).map(|b| merlit_core::pytext::universal_newlines(&String::from_utf8_lossy(&b)))
}

/// Every task of `root` (README.md excluded) in file-name order, with its path.
pub fn load_tasks(root: &Path) -> Vec<(Task, PathBuf)> {
    let dir = root.join(TASKS_DIR);
    md_files(&dir)
        .into_iter()
        .map(|name| {
            let path = dir.join(&name);
            let raw = std::fs::read(&path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
            (Task::parse(stem(&name), &raw), path)
        })
        .collect()
}

/// Rewrite the `status:` line of a task file in place (the rest untouched).
pub fn set_status(path: &Path, status: &str) -> Result<(), Fault> {
    let raw = std::fs::read(path).map_err(os_error)?;
    let raw = String::from_utf8(raw).map_err(|e| Fault::error("UnicodeDecodeError", e.to_string()))?;
    let text = merlit_core::tasks::set_status_text(&raw, status)
        .map_err(|why| Fault::error("ValueError", format!("{}: {why}", path.display())))?;
    std::fs::write(path, text).map_err(os_error)
}

/// The exit code of a `merlit tasks` step, its refusal printed as tasks.py printed it: a
/// [`Refusal::User`] is `error: <why>` on `out` and exit 1; another failure is reported on `err`
/// (exit 1; tasks.py died with a traceback there); a Ctrl-C exits 130.
pub fn finish(result: Result<u8, Refusal>, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    match result {
        Ok(code) => code,
        Err(Refusal::User(why)) => {
            let _ = writeln!(out, "error: {why}");
            1
        }
        Err(Refusal::Fault(Fault::Interrupted)) => {
            let _ = writeln!(err, "merlit: interrupted");
            130
        }
        Err(Refusal::Fault(f)) => {
            let _ = writeln!(err, "merlit: {}", f.note(usize::MAX));
            1
        }
    }
}

/// `merlit tasks list`.
pub fn list(root: &Path, out: &mut dyn Write) -> u8 {
    let tasks = load_tasks(root);
    if tasks.is_empty() {
        let _ = writeln!(out, "no tasks");
        return 0;
    }
    let head = ["task".to_string(), "status".into(), "ocr_pages".into(), "paper".into()];
    let rows: Vec<[String; 4]> = tasks
        .iter()
        .map(|(t, _)| [t.name.clone(), t.status_shown(), t.ocr_pages().to_string(), t.paper_shown()])
        .collect();
    let widths: Vec<usize> =
        (0..3).map(|i| rows.iter().chain([&head]).map(|r| r[i].chars().count()).max().unwrap_or(0)).collect();
    for r in std::iter::once(&head).chain(rows.iter()) {
        let cols: Vec<String> = (0..3).map(|i| format!("{:<w$}", r[i], w = widths[i])).collect();
        let _ = writeln!(out, "{}  {}", cols.join("  "), r[3]);
    }
    0
}
