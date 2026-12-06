//! `literarthur tasks`: list and run the tasks in ROOT/tasks/ (format: tasks/README.md), formerly
//! `tools/base/tasks.py`. The texts, rules and decisions are the core's
//! (`literarthur_core::tasks`); this module does the git, process and file work.
//!
//! - `list` prints every task: name, status, OCR pages, paper.
//! - `run` makes a batch ([`run::run`]): branch `batch/<date>` in its own git worktree,
//!   ROOT/.scratch/worktrees/batch-<date>, from the tasks committed at HEAD; each `queued` task runs
//!   as a separate `claude -p` process and ends in one commit with a `Task: tasks/<name>.md`
//!   trailer, checked by the guardrail; then tasks/reports/<date>.md.
//! - `accept DATE [TASK ...]` merges the batch branch (or cherry-picks the named tasks' commits) and
//!   marks them `accepted`; `reject DATE [TASK ...]` marks them `rejected` ([`accept`]).
//! - `generate` fills tasks/ (and issues/) from the base itself; `backfill` makes the records tasks
//!   a synthesis question needs ([`generate`]).
//!
//! The agent, the `done` commands, the check, the commits and the regeneration of the generated
//! files go through [`Hooks`], so tests can replace them (they never start a real agent).

pub mod accept;
pub mod generate;
pub mod proc;
pub mod run;

use std::io::Write;
use std::path::{Path, PathBuf};

use literarthur_core::check::Failure;
use literarthur_core::tasks::{Task, TASKS_DIR};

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
            Fault::Error { kind, message } => format!("{kind}: {}", literarthur_core::pytext::head(message, limit)),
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
    /// The `literarthur` the agents and `done` commands run: LITERARTHUR_BIN and first on PATH.
    fn exe(&self) -> &Path;

    /// The agent program looked up on PATH (`claude`).
    fn claude(&self) -> &str {
        "claude"
    }

    /// Run one task's agent in `cwd`: (exit code, tail of its output). `issue_day`: the date of the
    /// issues it files.
    fn run_agent(&mut self, task: &Task, cwd: &Path, timeout: u64, log: &Path, budget: f64, issue_day: &str) -> Result<(i32, String), Fault> {
        let command = literarthur_core::tasks::agent_command(task, self.claude(), budget, issue_day);
        proc::run_agent(&command, &task.body, cwd, timeout, log, self.exe())
    }

    /// The errors `literarthur check` finds under `root` (the check the pre-commit hook runs).
    fn check_errors(&mut self, root: &Path) -> Result<Vec<Failure>, Fault> {
        Ok(crate::check::check(root).errors)
    }

    /// One `done` command through the shell: (exit code, tail of its output).
    fn run_shell(&mut self, command: &str, cwd: &Path, timeout: u64) -> Result<(i32, String), Fault> {
        proc::run_shell(command, cwd, timeout, self.exe())
    }

    /// Stage everything in the worktree, commit, return the short hash; `verify` false skips the
    /// pre-commit hook.
    fn commit_all(&mut self, wt: &Path, message: &str, verify: bool) -> Result<String, Fault> {
        run::default_commit_all(wt, message, verify)
    }

    /// Rewrite INDEX.md, library.bib and the records database of `root` from its papers.
    fn regenerate(&mut self, root: &Path) -> Result<(), Fault> {
        run::default_regenerate(root)
    }
}

/// The real steps: `claude` on PATH, `exe` for the agents and the `done` commands.
pub struct System {
    pub exe: PathBuf,
    pub claude: String,
}

impl Hooks for System {
    fn exe(&self) -> &Path {
        &self.exe
    }

    fn claude(&self) -> &str {
        &self.claude
    }
}

/// The `*.md` files of the folder `dir` as Python's `sorted(dir.glob("*.md"))` lists them (on
/// Windows matched and sorted case-insensitively), README.md left out.
pub fn md_files(dir: &Path) -> Vec<String> {
    let windows = cfg!(windows);
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| rd.flatten().filter(|e| e.path().is_file()).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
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
    std::fs::read(path).map(|b| literarthur_core::pytext::universal_newlines(&String::from_utf8_lossy(&b)))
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
    let text = literarthur_core::tasks::set_status_text(&raw, status).map_err(|why| Fault::error("ValueError", format!("{}: {why}", path.display())))?;
    std::fs::write(path, text).map_err(os_error)
}

/// The exit code of a `literarthur tasks` step, its refusal printed as tasks.py printed it: a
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
            let _ = writeln!(err, "literarthur: interrupted");
            130
        }
        Err(Refusal::Fault(f)) => {
            let _ = writeln!(err, "literarthur: {}", f.note(usize::MAX));
            1
        }
    }
}

/// `literarthur tasks list`.
pub fn list(root: &Path, out: &mut dyn Write) -> u8 {
    let tasks = load_tasks(root);
    if tasks.is_empty() {
        let _ = writeln!(out, "no tasks");
        return 0;
    }
    let head = ["task".to_string(), "status".into(), "ocr_pages".into(), "paper".into()];
    let rows: Vec<[String; 4]> = tasks.iter().map(|(t, _)| [t.name.clone(), t.status_shown(), t.ocr_pages().to_string(), t.paper_shown()]).collect();
    let widths: Vec<usize> = (0..3).map(|i| rows.iter().chain([&head]).map(|r| r[i].chars().count()).max().unwrap_or(0)).collect();
    for r in std::iter::once(&head).chain(rows.iter()) {
        let cols: Vec<String> = (0..3).map(|i| format!("{:<w$}", r[i], w = widths[i])).collect();
        let _ = writeln!(out, "{}  {}", cols.join("  "), r[3]);
    }
    0
}
