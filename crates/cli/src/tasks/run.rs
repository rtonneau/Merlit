//! `literarthur tasks run`: a batch of the queued tasks, in its own worktree.
//!
//! It reads the tasks committed at HEAD (none queued: it stops there), creates branch
//! `batch/<date>` (date defaults to today) in its own git worktree,
//! ROOT/.scratch/worktrees/batch-<date> (`.scratch/` is gitignored), so the user's checkout is
//! untouched, and runs the worktree's `queued` tasks in file-name order, each as a separate
//! `claude -p` process whose prompt is the task body. Per task: status `running` then `done`
//! (written in the worktree's task file), INDEX.md, library.bib and the records database
//! regenerated, and one commit that carries a `Task: tasks/<name>.md` trailer. A task whose
//! `ocr_pages` would take the running total past `--ocr-cap` (default 0: no OCR credits) is skipped
//! and stays `queued`; so is an invalid task file. An agent that exits non-zero, times out or
//! cannot start leaves its edits out and the task `failed`.
//!
//! Guardrail, after each task's commit: every changed path must match the task's `allowed` globs
//! (or be the task file, a generated file or a new issues/*.md); no record may become (or change
//! while) `verified`; then each `done` command must exit 0 in the worktree and leave it clean, and
//! `literarthur check` must find no error that was not there before the agent ran. Any failure
//! resets the commit, marks the task `failed` with the reason in the report, and files an issue.
//! An agent that files an issue and changes no content is recorded `failed` (stopped by agent), its
//! issue kept. The batch ends with tasks/reports/<date>.md, committed on the branch; the worktree
//! is left in place for review.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use literarthur_core::check::Failure;
use literarthur_core::frontmatter::py_get;
use literarthur_core::pytext::{repr_str, splitlines, strip};
use literarthur_core::records::{self, Scalar, Value};
use literarthur_core::tasks::{
    self as core, commit_message, first_five, one_line, plan, report_text, stopped_by_agent, stray_paths, valid_date, Row, Task, BATCH_PREFIX, DB_FILES,
    INSTALL_HINT, PAPERS_DIR, REPORTS_DIR, TASKS_DIR,
};

use super::proc::git;
use super::{load_tasks, os_error, set_status, Fault, Hooks};

/// The options of `run`.
#[derive(Debug, Clone)]
pub struct Options {
    pub ocr_cap: i64,
    /// YYYY-MM-DD; today when None.
    pub date: Option<String>,
    /// Seconds per task.
    pub timeout: u64,
    /// Dollars per task.
    pub budget: f64,
}

impl Default for Options {
    fn default() -> Options {
        Options { ocr_cap: 0, date: None, timeout: core::DEFAULT_TIMEOUT, budget: core::DEFAULT_BUDGET }
    }
}

/// The local date, YYYY-MM-DD.
pub fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

fn clock() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

/// The worktree of the batch of `date`.
pub fn worktree(root: &Path, date: &str) -> PathBuf {
    root.join(".scratch").join("worktrees").join(format!("batch-{date}"))
}

// ---- git ------------------------------------------------------------------------

/// The tasks as committed at HEAD: (name, status), read through git, not the working tree.
fn committed_tasks(root: &Path) -> Result<Vec<(String, String)>, Fault> {
    let out = git(root, &["ls-tree", "-r", "--name-only", "HEAD", "--", &format!("{TASKS_DIR}/")], false)?.stdout;
    let mut rels: Vec<&str> = out.lines().collect();
    rels.sort_unstable();
    let mut found = Vec::new();
    for rel in rels {
        let name = rel.rsplit('/').next().unwrap_or(rel);
        if rel.matches('/').count() != 1 || !name.ends_with(".md") || name.to_lowercase() == "readme.md" {
            continue;
        }
        let text = git(root, &["show", &format!("HEAD:{rel}")], true)?.stdout;
        let task = Task::parse(&name[..name.len() - 3], &text);
        found.push((task.name.clone(), task.status().to_string()));
    }
    Ok(found)
}

pub(crate) fn branch_exists(root: &Path, branch: &str) -> Result<bool, Fault> {
    Ok(git(root, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")], false)?.ok())
}

fn is_ignored(root: &Path, rel: &str) -> Result<bool, Fault> {
    Ok(git(root, &["check-ignore", "-q", rel], false)?.ok())
}

/// [`Hooks::commit_all`]'s default: `git add -A`, `git commit -q [--no-verify] -m`, the short hash.
pub fn default_commit_all(wt: &Path, message: &str, verify: bool) -> Result<String, Fault> {
    git(wt, &["add", "-A"], true)?;
    let mut args = vec!["commit", "-q"];
    if !verify {
        args.push("--no-verify");
    }
    args.extend(["-m", message]);
    git(wt, &args, true)?;
    Ok(strip(&git(wt, &["rev-parse", "--short", "HEAD"], true)?.stdout).to_string())
}

/// Drop every uncommitted change in the worktree (tracked and untracked).
fn discard_changes(wt: &Path) -> Result<(), Fault> {
    git(wt, &["reset", "-q", "--hard", "HEAD"], true)?;
    git(wt, &["clean", "-q", "-fd"], true)?;
    Ok(())
}

/// Put INDEX.md, library.bib, records.sql and records.sqlite back as HEAD has them (a file HEAD
/// lacks is removed), so each is either regenerated from the base or HEAD's copy, never what the
/// agent wrote.
pub fn restore_generated(wt: &Path) -> Result<(), Fault> {
    for name in core::GENERATED.iter().chain(DB_FILES.iter()) {
        if git(wt, &["cat-file", "-e", &format!("HEAD:{name}")], false)?.ok() {
            git(wt, &["checkout", "HEAD", "--", name], true)?;
        } else if wt.join(name).is_file() {
            std::fs::remove_file(wt.join(name)).map_err(os_error)?;
        }
    }
    Ok(())
}

/// [`Hooks::regenerate`]'s default: INDEX.md and library.bib from the cards (`literarthur build
/// index`, `bib`), and records.sql and records.sqlite from the records.yaml files (`literarthur
/// build db`) once the base has any; a records.yaml that does not validate leaves the database
/// alone (`literarthur check` reports it). RuntimeError when index or bib fails.
pub fn default_regenerate(root: &Path) -> Result<(), Fault> {
    for kind in ["index", "bib"] {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let rc = if kind == "index" {
            crate::build::index::run(root, &mut out, &mut err)
        } else {
            crate::build::bib::run(root, None, &mut out, &mut err)
        };
        if rc != 0 {
            out.extend(err);
            return Err(Fault::runtime(format!("literarthur build {kind} failed (exit {rc}): {}", strip(&String::from_utf8_lossy(&out)))));
        }
    }
    let has_records = std::fs::read_dir(root.join(PAPERS_DIR)).map(|rd| rd.flatten().any(|e| e.path().join("records.yaml").is_file())).unwrap_or(false);
    if has_records || DB_FILES.iter().any(|n| root.join(n).is_file()) {
        let mut out = Vec::new();
        let rc = crate::build::db::run(root, &mut out);
        if rc != 0 && rc != 1 {
            return Err(Fault::runtime(format!("literarthur build db failed (exit {rc}): {}", strip(&String::from_utf8_lossy(&out)))));
        }
    }
    Ok(())
}

/// (status, path) of what `git diff <rev>` changes: status A, M or D, POSIX-style path, renames
/// counted as a delete plus an add.
fn changed_status(wt: &Path, rev: &[&str]) -> Result<Vec<(String, String)>, Fault> {
    let mut args = vec!["diff", "-z", "--no-renames", "--name-status"];
    args.extend(rev);
    let out = git(wt, &args, true)?.stdout;
    let parts: Vec<&str> = out.split('\0').collect();
    Ok(parts.chunks(2).filter(|c| c.len() == 2).map(|c| (c[0].to_string(), c[1].to_string())).collect())
}

/// Paths git sees as changed in the worktree (ignored files and __pycache__ left aside).
fn untracked_or_modified(wt: &Path) -> Result<Vec<String>, Fault> {
    let out = git(wt, &["status", "--porcelain", "-uall"], true)?.stdout;
    Ok(splitlines(&out).into_iter().filter(|l| !l.contains("__pycache__")).map(|l| l.chars().skip(3).collect()).collect())
}

// ---- the guardrail ----------------------------------------------------------------

/// A field value of a record, compared as Python compares the JSON `records parse` gave it
/// (an integer equals the float of the same value).
#[derive(Debug, Clone)]
struct Field(Value);

fn scalar_eq(a: &Scalar, b: &Scalar) -> bool {
    match (a, b) {
        (Scalar::Text(x), Scalar::Text(y)) => x == y,
        (Scalar::Int(x), Scalar::Int(y)) => x.parse::<i128>().ok().zip(y.parse::<i128>().ok()).map_or(x == y, |(p, q)| p == q),
        (Scalar::Float(x), Scalar::Float(y)) => x == y,
        (Scalar::Int(i), Scalar::Float(f)) | (Scalar::Float(f), Scalar::Int(i)) => i.parse::<f64>().is_ok_and(|v| v == *f),
        _ => false,
    }
}

impl PartialEq for Field {
    fn eq(&self, other: &Field) -> bool {
        match (&self.0, &other.0) {
            (Value::Scalar(a), Value::Scalar(b)) => scalar_eq(a, b),
            (Value::Map(a), Value::Map(b)) => {
                let (a, b): (BTreeMap<&str, &Scalar>, BTreeMap<&str, &Scalar>) = (a.iter().map(|(k, v)| (k.as_str(), v)).collect(), b.iter().map(|(k, v)| (k.as_str(), v)).collect());
                a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| scalar_eq(v, w)))
            }
            _ => false,
        }
    }
}

fn scalar_text(s: &Scalar) -> String {
    match s {
        Scalar::Text(t) | Scalar::Int(t) => t.clone(),
        Scalar::Float(f) => literarthur_core::pytext::float_repr(*f),
    }
}

/// {id: fields} of the records of a records.yaml text that carry a `verified` key (empty for a text
/// that does not parse).
fn verified_records(text: &str) -> BTreeMap<String, BTreeMap<String, Field>> {
    let (doc, errors) = records::parse(text);
    let mut found = BTreeMap::new();
    if !errors.is_empty() {
        return found;
    }
    for rec in doc.records() {
        let fields: BTreeMap<String, Field> = rec.fields().map(|(k, v)| (k.to_string(), Field(v.clone()))).collect();
        if fields.contains_key("verified") {
            let id = match fields.get("id").map(|f| &f.0) {
                Some(Value::Scalar(s)) => scalar_text(s),
                Some(Value::Map(_)) => "{...}".into(),
                None => "None".into(),
            };
            found.insert(id, fields);
        }
    }
    found
}

/// The verified records a candidate commit (HEAD of the worktree) adds or changes compared with its
/// parent: a record marked `verified` that was not, or a verified record whose content differs. An
/// unattended task never sets or changes `verified` (AGENTS.md, Records).
fn newly_verified(wt: &Path) -> Result<Vec<String>, Fault> {
    let mut found = Vec::new();
    for (status, path) in changed_status(wt, &["HEAD~1", "HEAD"])? {
        let parts: Vec<&str> = path.split('/').collect();
        if status == "D" || !(parts.len() == 3 && parts[0] == PAPERS_DIR && !parts[1].is_empty() && parts[2] == "records.yaml") {
            continue;
        }
        let before = git(wt, &["show", &format!("HEAD~1:{path}")], false)?;
        let known = if before.ok() { verified_records(&before.stdout) } else { BTreeMap::new() };
        let after = verified_records(&git(wt, &["show", &format!("HEAD:{path}")], true)?.stdout);
        let mut ids: Vec<String> = after.into_iter().filter(|(id, rec)| known.get(id) != Some(rec)).map(|(id, _)| id).collect();
        ids.sort();
        found.extend(ids);
    }
    Ok(found)
}

/// A reason when `literarthur check` finds errors in the worktree, else "". With a `baseline` (the
/// messages it reported before the agent ran), only the errors that are not in it count.
fn check_failure(hooks: &mut dyn Hooks, wt: &Path, baseline: Option<&[String]>) -> Result<String, Fault> {
    let errors: Vec<Failure> = hooks.check_errors(wt)?.into_iter().filter(|e| baseline.is_none_or(|b| !b.contains(&e.message))).collect();
    if errors.is_empty() {
        return Ok(String::new());
    }
    let (resolved, given) = (crate::check::resolved_root(wt).to_string_lossy().into_owned(), wt.to_string_lossy().into_owned());
    let first = errors.iter().take(3).map(|e| one_line(&e.message.replace(&resolved, ".").replace(&given, "."), 120)).collect::<Vec<_>>().join("; ");
    let new = if baseline.is_some() { "new errors" } else { "errors" };
    Ok(format!("literarthur check failed ({} {new}): {first}", errors.len()))
}

/// Run the guardrail on the commit just made at HEAD of the worktree: a reason, or "" if it holds.
fn guardrail_failure(hooks: &mut dyn Hooks, task: &Task, wt: &Path, baseline: Option<&[String]>) -> Result<String, Fault> {
    let strays = stray_paths(task, &changed_status(wt, &["HEAD~1", "HEAD"])?);
    if !strays.is_empty() {
        return Ok(format!("paths outside allowed: {}", first_five(&strays)));
    }
    let verified = newly_verified(wt)?;
    if !verified.is_empty() {
        return Ok(format!("verified records added or changed by the task (only an interactive PDF check sets verified): {}", first_five(&verified)));
    }
    for command in task.done() {
        let (rc, output) = hooks.run_shell(&command, wt, core::DONE_TIMEOUT)?;
        if rc != 0 {
            let chars: Vec<char> = output.chars().collect();
            let last: String = chars[chars.len().saturating_sub(300)..].iter().collect();
            return Ok(format!("done command failed (exit {rc}): {command}: {}", one_line(&last, 200)));
        }
    }
    // a `done` command must not write files: they would leak into the next commit
    let left = untracked_or_modified(wt)?;
    if !left.is_empty() {
        return Ok(format!("done commands left uncommitted changes: {}", first_five(&left)));
    }
    check_failure(hooks, wt, baseline)
}

/// Mark the task failed in a commit of its own, on a worktree already clean of its edits. With
/// `issue_title`, first file an issue that carries `note`. Returns (status, commit, note).
fn fail_task(hooks: &mut dyn Hooks, task: &Task, path: &Path, wt: &Path, note: String, date: Option<&str>, issue_title: Option<String>) -> Result<(String, String, String), Fault> {
    let mut note = note;
    if let Some(title) = issue_title {
        let body = format!("The launcher rejected the work of task `{}`: {note}.\n\nThe commit was reset.", task.name);
        let new = crate::issue::NewIssue { paper: task.paper(), task: Some(&task.name), title: &title, body: &body, severity: "error", today: date };
        if let Err(e) = crate::issue::file(wt, &new) {
            // e.g. a paper value the command refuses: the report still has the reason
            note = format!("{note}; issue not filed: {}", one_line(&e, 80));
        }
    }
    set_status(path, "failed")?;
    match hooks.commit_all(wt, &commit_message(task, "failed"), true) {
        Ok(commit) => Ok(("failed".into(), commit, note)),
        Err(Fault::Interrupted) => Err(Fault::Interrupted),
        Err(e) => {
            discard_changes(wt)?;
            Ok(("failed".into(), "-".into(), format!("{note}; failure not committed: {}", literarthur_core::pytext::head(&e.message(), 120))))
        }
    }
}

/// Run `f`, turning a panic in it into a runtime fault, as the old subprocess path saw a crashed
/// `literarthur` as a failed command. The panic message is still printed to stderr (the log).
fn unpanicked<T>(what: &str, f: impl FnOnce() -> Result<T, Fault>) -> Result<T, Fault> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|payload| {
        let message = payload
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "no message".into());
        Err(Fault::runtime(format!("{what} panicked: {message}")))
    })
}

/// What [`settle`] leaves behind when it does not end the task.
#[derive(Default)]
struct Settling {
    /// Why the guardrail rejected the work ("" when it did not, or did not run).
    reason: String,
    /// A candidate commit is left to reset.
    committed: bool,
}

/// The part of [`run_task`] after the agent: put back what the agent may not change, regenerate,
/// commit and judge. `Some` when the task ends here; `None` when the guardrail rejected it (the
/// reason in `reason`; `committed` when a candidate commit is left to reset).
fn settle(hooks: &mut dyn Hooks, task: &Task, path: &Path, wt: &Path, original: &[u8], baseline: Option<&[String]>, state: &mut Settling) -> Result<Option<(String, String, String)>, Fault> {
    let Settling { reason, committed } = state;
    std::fs::write(path, original).map_err(os_error)?; // the agent may not edit its own task: only the status changes
    restore_generated(wt)?; // regenerate keeps hand-added bib fields, and leaves the database alone when a records.yaml is invalid
    hooks.regenerate(wt)?;
    git(wt, &["add", "-A"], true)?;
    let issues = stopped_by_agent(task, &changed_status(wt, &["--cached"])?);
    if !issues.is_empty() {
        // it filed issues and did nothing else: keep them, record the stop
        set_status(path, "failed")?;
        *reason = check_failure(hooks, wt, baseline)?;
        if reason.is_empty() {
            let commit = hooks.commit_all(wt, &commit_message(task, "failed"), false)?;
            return Ok(Some(("failed".into(), commit, format!("stopped by agent: {}", issues.join(", ")))));
        }
    } else {
        set_status(path, "done")?;
        // The candidate commits skip the pre-commit hook (it would run `literarthur check` too, but a
        // rejection there would come before the guardrail could reset, mark and file): the guardrail's
        // check is the gate.
        let commit = hooks.commit_all(wt, &commit_message(task, "done"), false)?;
        *committed = true;
        *reason = guardrail_failure(hooks, task, wt, baseline)?;
        if reason.is_empty() {
            return Ok(Some(("done".into(), commit, String::new())));
        }
    }
    Ok(None)
}

/// Run one task in the worktree and commit it: (status, commit, note).
fn run_task(hooks: &mut dyn Hooks, task: &Task, path: &Path, wt: &Path, logs: &Path, o: &Options, date: &str) -> Result<(String, String, String), Fault> {
    let original = std::fs::read(path).map_err(os_error)?;
    // what is wrong before the agent starts is not its doing; a check that fails here fails the
    // guardrail too, which then fails the task cleanly
    let baseline: Option<Vec<String>> = match unpanicked("the baseline check", || hooks.check_errors(wt)) {
        Ok(errors) => Some(errors.into_iter().map(|e| e.message).collect()),
        Err(Fault::Interrupted) => return Err(Fault::Interrupted),
        Err(_) => None,
    };
    set_status(path, "running")?;
    // issues the agent files carry the batch date
    let (rc, output) = hooks.run_agent(task, wt, o.timeout, &logs.join(format!("{}.log", task.name)), o.budget, date)?;
    if rc != 0 {
        let out = strip(&output);
        let last = if out.is_empty() { "no output".to_string() } else { literarthur_core::pytext::head(splitlines(out).last().copied().unwrap_or(""), 120) };
        discard_changes(wt)?;
        return fail_task(hooks, task, path, wt, format!("agent exited {rc}: {last}"), None, None);
    }
    let mut state = Settling::default();
    let mut note = String::new();
    // check, regenerate and records parsing run in this process: a panic there must not leave a
    // candidate commit with no report behind (accept would merge it), so it fails the task instead
    let result = unpanicked("settling the task", || settle(hooks, task, path, wt, &original, baseline.as_deref(), &mut state));
    let Settling { reason, committed } = state;
    match result {
        Ok(Some(result)) => return Ok(result),
        Ok(None) => {}
        Err(Fault::Interrupted) => {
            // Ctrl-C: never leave a candidate commit nobody checked
            if committed {
                let _ = super::proc::without_interrupt(|| git(wt, &["reset", "-q", "--hard", "HEAD~1"], false));
            }
            return Err(Fault::Interrupted);
        }
        Err(e) => note = e.note(200), // regenerate, git or the guardrail itself failed
    }
    if committed {
        git(wt, &["reset", "-q", "--hard", "HEAD~1"], true)?;
    }
    discard_changes(wt)?;
    let title = (!reason.is_empty() || committed).then(|| format!("Task {} rejected by the guardrail", task.name));
    let why = if reason.is_empty() { note } else { reason };
    fail_task(hooks, task, path, wt, why, Some(date), title)
}

/// One progress line of `run`, flushed so a redirected or piped log shows it at once.
fn progress(out: &mut dyn Write, line: &str) {
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

/// `literarthur tasks run`: prints as tasks.py did and returns its exit code (0, 1 a refusal, 2 a
/// bad option value). Err: a Ctrl-C ([`Fault::Interrupted`]), or a step outside any task that failed.
pub fn run(root: &Path, o: &Options, hooks: &mut dyn Hooks, out: &mut dyn Write) -> Result<u8, Fault> {
    let date = o.date.clone().unwrap_or_else(today);
    if !valid_date(&date) {
        let _ = writeln!(out, "error: --date must be YYYY-MM-DD, got {}", repr_str(&date));
        return Ok(2);
    }
    if o.ocr_cap < 0 {
        let _ = writeln!(out, "error: --ocr-cap must be >= 0");
        return Ok(2);
    }
    if o.budget <= 0.0 {
        let _ = writeln!(out, "error: --max-budget-usd must be > 0");
        return Ok(2);
    }
    if !o.budget.is_finite() {
        // nan and inf pass `<= 0` (tasks.py handed them to claude); refused here instead
        let _ = writeln!(out, "error: --max-budget-usd must be a finite number");
        return Ok(2);
    }
    if Instant::now().checked_add(Duration::from_secs(o.timeout)).is_none() {
        let _ = writeln!(out, "error: --timeout is too large");
        return Ok(2);
    }
    let cap = o.ocr_cap as u64;
    if !committed_tasks(root)?.iter().any(|(_, s)| s == "queued") {
        let _ = writeln!(out, "no queued tasks (committed at HEAD)");
        return Ok(0);
    }
    let branch = format!("{BATCH_PREFIX}{date}");
    let rel = format!("{}/batch-{date}", core::WORKTREES_DIR);
    let wt = worktree(root, &date);
    if branch_exists(root, &branch)? || wt.exists() {
        let _ = writeln!(out, "error: {branch} or {rel} already exists; pick another --date or remove them");
        return Ok(1);
    }
    if !is_ignored(root, &rel)? {
        let _ = writeln!(out, "error: {rel} is not gitignored; add `.scratch/` to .gitignore first");
        return Ok(1);
    }
    // an absent command would fail every task after its agent ran
    if !hooks.exe().is_file() {
        let _ = writeln!(
            out,
            "error: the `literarthur` command cannot run the checks a batch needs: {} is not a program ({INSTALL_HINT})",
            hooks.exe().display()
        );
        return Ok(1);
    }
    if let Some(parent) = wt.parent() {
        std::fs::create_dir_all(parent).map_err(os_error)?;
    }
    git(root, &["worktree", "add", "-q", "-b", &branch, &wt.to_string_lossy(), "HEAD"], true)?;
    let logs = wt.with_file_name(format!("batch-{date}-logs"));
    std::fs::create_dir_all(&logs).map_err(os_error)?;

    let queued: Vec<(Task, PathBuf)> = load_tasks(&wt).into_iter().filter(|(t, _)| t.status() == "queued").collect();
    // (valid, why the launcher cannot set its status when that alone makes it invalid): the check
    // does not report the second, so the skip note names it rather than send the user there
    let validity: Vec<(bool, Option<String>)> = queued
        .iter()
        .map(|(_, p)| match std::fs::read(p).ok().and_then(|b| String::from_utf8(b).ok()) {
            Some(raw) => {
                let f = p.to_string_lossy();
                let errors = core::task_errors(&f, &raw);
                let status = core::status_rewrite_error(&raw).filter(|e| errors == [format!("{f}: {e}")]);
                (errors.is_empty(), status)
            }
            None => (false, None),
        })
        .collect();
    let decisions = plan(&queued.iter().zip(&validity).map(|((t, _), (valid, _))| (*valid, t.ocr_pages())).collect::<Vec<_>>(), cap);
    let started = Instant::now();
    let n = queued.len();
    progress(out, &format!("batch {branch}: {n} queued task(s), OCR cap {cap}; worktree {}; logs {}", wt.display(), logs.display()));
    let (mut rows, mut spent) = (Vec::new(), 0u64);
    for (i, (((task, path), skip), (_, status_error))) in queued.iter().zip(decisions).zip(&validity).enumerate() {
        if super::proc::interrupted() {
            return Err(Fault::Interrupted);
        }
        let i = i + 1;
        let paper = py_get(&task.fm, "paper");
        let mut row = Row { name: task.name.clone(), paper: paper.clone(), ocr_pages: task.ocr_pages(), ..Row::default() };
        let mut took = None;
        if let Some(skip) = skip {
            row.status = "queued".into();
            row.note = match (&skip, status_error) {
                (core::Skip::Invalid, Some(why)) => format!("skipped: invalid task file ({why})"),
                _ => skip.note(),
            };
        } else {
            spent += task.ocr_pages();
            progress(out, &format!("[{i}/{n}] {} start {} ({paper}); log {}", clock(), task.name, logs.join(format!("{}.log", task.name)).display()));
            let t0 = Instant::now();
            let (status, commit, note) = run_task(hooks, task, path, &wt, &logs, o, &date)?;
            (row.status, row.commit, row.note) = (status, commit, note);
            took = Some(core::duration(t0.elapsed().as_secs_f64()));
        }
        progress(out, &core::progress_line(i, n, &row, took.as_deref()));
        rows.push(row);
    }

    let report = wt.join(TASKS_DIR).join(REPORTS_DIR).join(format!("{date}.md"));
    if let Some(parent) = report.parent() {
        std::fs::create_dir_all(parent).map_err(os_error)?;
    }
    std::fs::write(&report, report_text(&date, cap, spent, &rows)).map_err(os_error)?;
    hooks.commit_all(&wt, &format!("report: batch {date}\n"), true)?;
    progress(out, &format!("{} batch finished in {}: {}", clock(), core::duration(started.elapsed().as_secs_f64()), core::summary(&rows)));
    let _ = writeln!(out, "batch {branch} in {}; report {TASKS_DIR}/{REPORTS_DIR}/{date}.md", wt.display());
    Ok(0)
}

/// The rows of the report `run` wrote for `date` (name, status, note): what the batch decided.
pub fn report_rows(root: &Path, date: &str) -> Option<Vec<(String, String, String)>> {
    let text = std::fs::read_to_string(worktree(root, date).join(TASKS_DIR).join(REPORTS_DIR).join(format!("{date}.md"))).ok()?;
    Some(
        text.lines()
            .skip_while(|l| !l.starts_with("|---"))
            .skip(1)
            .filter_map(|l| {
                let cells: Vec<&str> = l.trim_matches('|').split(" | ").map(str::trim).collect();
                (cells.len() == 6).then(|| (cells[0].to_string(), cells[2].to_string(), cells[5].to_string()))
            })
            .collect(),
    )
}
