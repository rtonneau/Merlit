//! `merlit tasks run`: a batch of the queued tasks, in a Staging copy of the Data root.
//!
//! It reads the tasks of the Data root (none queued: it stops there; Start marks tasks `queued` in
//! the Data root itself), copies the Data root into a Staging copy in the state folder
//! ([`changes::make_staging`]) and runs the copy's `queued` tasks in file-name order, each as a
//! separate `claude -p` process whose prompt is the task body and whose working directory is the
//! copy (`MERLIT_DATA` is the copy, `MERLIT_SOURCE_DATA` the Data root). The Data root is
//! not written while the batch runs. Per task: status `running` (in the copy's task file, for the
//! Dashboard), INDEX.md, library.bib and the records database regenerated, the guardrail, then one
//! Change set ([`changes`]) of what the task changed. A task whose `ocr_pages` would take the running
//! total past `--ocr-cap` (default 0: no OCR credits) is skipped and stays `queued`; so is an
//! invalid task file, and a task whose Change set of an earlier batch still waits to be accepted or
//! rejected (it would be run, and paid for, twice). An agent that exits non-zero, times out or
//! cannot start leaves its edits out and the task `failed`.
//!
//! Guardrail, on the files a task changed: every changed path must match the task's `allowed` globs
//! (or be a generated file or a new issues/*.md); no record may become (or change while)
//! `verified`; then each `done` command must exit 0 and leave the copy as it found it, and
//! `merlit check` must find no error that was not there before the agent ran. Any failure puts
//! the copy back as it was, marks the task `failed` with the reason in the report, and files an
//! issue (the Change set of a failed task is that issue). An agent that files an issue and changes
//! no content is recorded `failed` (stopped by agent), its issue kept. The batch ends with its
//! report, `batches/<date>/report.md` of the state folder, written from the Change sets; the copy is
//! then removed and the Change sets wait for `accept` or `reject`.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use merlit_core::check::Failure;
use merlit_core::frontmatter::py_get;
use merlit_core::pytext::{repr_str, splitlines, strip};
use merlit_core::records::{self, Scalar, Value};
use merlit_core::tasks::{
    self as core, first_five, one_line, plan, report_text, stopped_by_agent, stray_paths, valid_date, Queued, Row,
    Task, DB_FILES, GENERATED, INSTALL_HINT, PAPERS_DIR, TASKS_DIR,
};

use super::changes::{self, ChangeSet, FileChange};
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

/// [`Hooks::regenerate`]'s default: INDEX.md and library.bib from the cards (`merlit build
/// index`, `bib`), and records.sql and records.sqlite from the records.yaml files (`merlit
/// build db`) once the base has any; a records.yaml that does not validate leaves the database
/// alone (`merlit check` reports it): the warning that says so is returned. RuntimeError when
/// index or bib fails.
pub fn default_regenerate(root: &Path) -> Result<Option<String>, Fault> {
    for kind in ["index", "bib"] {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let rc = if kind == "index" {
            crate::build::index::run(root, &mut out, &mut err)
        } else {
            crate::build::bib::run(root, None, &mut out, &mut err)
        };
        if rc != 0 {
            out.extend(err);
            return Err(Fault::runtime(format!(
                "merlit build {kind} failed (exit {rc}): {}",
                strip(&String::from_utf8_lossy(&out))
            )));
        }
    }
    let has_records = std::fs::read_dir(root.join(PAPERS_DIR))
        .map(|rd| rd.flatten().any(|e| e.path().join("records.yaml").is_file()))
        .unwrap_or(false);
    if has_records || DB_FILES.iter().any(|n| root.join(n).is_file()) {
        let mut out = Vec::new();
        let rc = crate::build::db::run(root, &mut out);
        let said = strip(&String::from_utf8_lossy(&out)).to_string();
        if rc != 0 && rc != 1 {
            return Err(Fault::runtime(format!("merlit build db failed (exit {rc}): {said}")));
        }
        if rc == 1 {
            return Ok(Some(format!("the records database was left as it was: {}", one_line(&said, 200))));
        }
    }
    Ok(None)
}

// ---- the guardrail ----------------------------------------------------------------

/// A field value of a record, compared as Python compares the JSON `records parse` gave it
/// (an integer equals the float of the same value).
#[derive(Debug, Clone)]
struct Field(Value);

fn scalar_eq(a: &Scalar, b: &Scalar) -> bool {
    match (a, b) {
        (Scalar::Text(x), Scalar::Text(y)) => x == y,
        (Scalar::Int(x), Scalar::Int(y)) => {
            x.parse::<i128>().ok().zip(y.parse::<i128>().ok()).map_or(x == y, |(p, q)| p == q)
        }
        (Scalar::Float(x), Scalar::Float(y)) => x == y,
        (Scalar::Int(i), Scalar::Float(f)) | (Scalar::Float(f), Scalar::Int(i)) => {
            i.parse::<f64>().is_ok_and(|v| v == *f)
        }
        _ => false,
    }
}

impl PartialEq for Field {
    fn eq(&self, other: &Field) -> bool {
        match (&self.0, &other.0) {
            (Value::Scalar(a), Value::Scalar(b)) => scalar_eq(a, b),
            (Value::Map(a), Value::Map(b)) => {
                let (a, b): (BTreeMap<&str, &Scalar>, BTreeMap<&str, &Scalar>) = (
                    a.iter().map(|(k, v)| (k.as_str(), v)).collect(),
                    b.iter().map(|(k, v)| (k.as_str(), v)).collect(),
                );
                a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| scalar_eq(v, w)))
            }
            _ => false,
        }
    }
}

fn scalar_text(s: &Scalar) -> String {
    match s {
        Scalar::Text(t) | Scalar::Int(t) => t.clone(),
        Scalar::Float(f) => merlit_core::pytext::float_repr(*f),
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

/// The verified records a task adds or changes: a record marked `verified` that was not, or a
/// verified record whose content differs, comparing each changed `papers/<folder>/records.yaml` of
/// the Staging copy with the mirror (the copy as the task found it). An unattended task never sets
/// or changes `verified` (AGENTS.md, Records).
fn newly_verified(b: &Batch, changes: &[FileChange]) -> Result<Vec<String>, Fault> {
    let mut found = Vec::new();
    for c in changes {
        let parts: Vec<&str> = c.path.split('/').collect();
        if c.kind == "removed"
            || !(parts.len() == 3 && parts[0] == PAPERS_DIR && !parts[1].is_empty() && parts[2] == "records.yaml")
        {
            continue;
        }
        let text = |dir: &Path| {
            std::fs::read(dir.join(&c.path))
                .ok()
                .map(|bytes| merlit_core::pytext::universal_newlines(&String::from_utf8_lossy(&bytes)))
        };
        let known = text(b.base).map(|t| verified_records(&t)).unwrap_or_default();
        let after = verified_records(&text(b.staging).unwrap_or_default());
        let mut ids: Vec<String> =
            after.into_iter().filter(|(id, rec)| known.get(id) != Some(rec)).map(|(id, _)| id).collect();
        ids.sort();
        found.extend(ids);
    }
    Ok(found)
}

/// A reason when `merlit check` finds errors in the Staging copy, else "". With a `baseline`
/// (the messages it reported before the agent ran), only the errors that are not in it count.
fn check_failure(hooks: &mut dyn Hooks, b: &Batch, baseline: Option<&[String]>) -> Result<String, Fault> {
    let errors: Vec<Failure> = hooks
        .check_errors(b.staging, Some(b.root))?
        .into_iter()
        .filter(|e| baseline.is_none_or(|m| !m.contains(&e.message)))
        .collect();
    if errors.is_empty() {
        return Ok(String::new());
    }
    let (resolved, given) = (
        crate::check::resolved_root(b.staging).to_string_lossy().into_owned(),
        b.staging.to_string_lossy().into_owned(),
    );
    let first = errors
        .iter()
        .take(3)
        .map(|e| one_line(&e.message.replace(&resolved, ".").replace(&given, "."), 120))
        .collect::<Vec<_>>()
        .join("; ");
    let new = if baseline.is_some() { "new errors" } else { "errors" };
    Ok(format!("merlit check failed ({} {new}): {first}", errors.len()))
}

/// Run the guardrail on what the task changed (`changes`; `now`: the Staging copy's snapshot with
/// them): a reason, or "" if it holds.
fn guardrail_failure(
    hooks: &mut dyn Hooks,
    task: &Task,
    b: &Batch,
    changes: &[FileChange],
    now: &BTreeMap<String, String>,
    baseline: Option<&[String]>,
) -> Result<String, Fault> {
    let entries: Vec<(String, String)> = changes.iter().map(|c| (c.letter().to_string(), c.path.clone())).collect();
    let strays = stray_paths(task, &entries);
    if !strays.is_empty() {
        return Ok(format!("paths outside allowed: {}", first_five(&strays)));
    }
    let verified = newly_verified(b, changes)?;
    if !verified.is_empty() {
        return Ok(format!(
            "verified records added or changed by the task (only an interactive PDF check sets verified): {}",
            first_five(&verified)
        ));
    }
    for command in task.done() {
        let (rc, output) = hooks.run_shell(&command, b.staging, b.root, core::DONE_TIMEOUT)?;
        if rc != 0 {
            let chars: Vec<char> = output.chars().collect();
            let last: String = chars[chars.len().saturating_sub(300)..].iter().collect();
            return Ok(format!("done command failed (exit {rc}): {command}: {}", one_line(&last, 200)));
        }
    }
    // a `done` command must not write files: they would be in the Change set without the guardrail having judged them
    let left: Vec<String> = changes::diff(now, &changes::snapshot(b.staging)?).into_iter().map(|c| c.path).collect();
    if !left.is_empty() {
        return Ok(format!("done commands changed files in the Staging copy: {}", first_five(&left)));
    }
    check_failure(hooks, b, baseline)
}

// ---- one task ---------------------------------------------------------------------

/// What a batch works on: the Data root, its Staging copy, the mirror of the copy as the running
/// task found it, and the batch's own paths and options.
struct Batch<'a> {
    root: &'a Path,
    staging: &'a Path,
    base: &'a Path,
    logs: &'a Path,
    date: &'a str,
    options: &'a Options,
}

/// Record the Change set of `task`: its files differ from `snap` (the copy as the task found it)
/// by what the copy `now` holds. The copy's mirror moves on to it. Returns how many files the Change set holds.
fn record(
    task: &Task,
    b: &Batch,
    snap: &mut BTreeMap<String, String>,
    seq: usize,
    status: &str,
    note: &str,
    now: BTreeMap<String, String>,
) -> Result<usize, Fault> {
    let files = changes::diff(snap, &now);
    let set = ChangeSet {
        task: task.name.clone(),
        batch: b.date.to_string(),
        seq,
        status: status.to_string(),
        note: note.to_string(),
        paper: py_get(&task.fm, "paper"),
        ocr_pages: task.ocr_pages(),
        files,
    };
    changes::write_change_set(b.root, &set, b.base, b.staging)?;
    // the mirror moves on to what the task left
    changes::sync_paths(b.staging, b.base, &set.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>())?;
    *snap = now;
    Ok(set.files.len())
}

/// Put the Staging copy back as the task found it (the mirror), whatever the task or a `done`
/// command wrote.
fn discard_changes(b: &Batch, snap: &BTreeMap<String, String>) -> Result<(), Fault> {
    let now = changes::snapshot(b.staging)?;
    let changed = changes::diff(snap, &now);
    changes::sync_paths(b.base, b.staging, &changed.iter().map(|f| f.path.as_str()).collect::<Vec<_>>())
}

/// Mark the task failed: its edits are already discarded. With `issue_title`, first file an issue
/// that carries `note`. The Change set holds what is left, the issue. Returns (status, files, note).
fn fail_task(
    task: &Task,
    b: &Batch,
    snap: &mut BTreeMap<String, String>,
    seq: usize,
    note: String,
    issue_title: Option<String>,
) -> Result<(String, usize, String), Fault> {
    let mut note = note;
    if let Some(title) = issue_title {
        let body =
            format!("The launcher rejected the work of task `{}`: {note}.\n\nIts changes were dropped.", task.name);
        let new = crate::issue::NewIssue {
            paper: task.paper(),
            task: Some(&task.name),
            title: &title,
            body: &body,
            severity: "error",
            today: Some(b.date),
        };
        if let Err(e) = crate::issue::file(b.staging, &new) {
            // e.g. a paper value the command refuses: the report still has the reason
            note = format!("{note}; issue not filed: {}", one_line(&e, 80));
        }
    }
    let now = changes::snapshot(b.staging)?;
    let files = record(task, b, snap, seq, "failed", &note, now)?;
    Ok(("failed".into(), files, note))
}

/// Run `f`, turning a panic in it into a runtime fault, as the old subprocess path saw a crashed
/// `merlit` as a failed command. The panic message is still printed to stderr (the log).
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
    /// The work reached the guardrail (a fault after that still files an issue).
    judged: bool,
}

/// How a task ended well enough to keep: its status, note and the Staging copy's snapshot.
type Kept = (String, String, BTreeMap<String, String>);

/// The part of [`run_task`] after the agent: put back what the agent may not change, regenerate,
/// and judge. `Some` when the task ends here; `None` when the guardrail rejected it (the reason in
/// `reason`; `judged` when it ran).
fn settle(
    hooks: &mut dyn Hooks,
    task: &Task,
    b: &Batch,
    snap: &BTreeMap<String, String>,
    baseline: Option<&[String]>,
    state: &mut Settling,
) -> Result<Option<Kept>, Fault> {
    let Settling { reason, judged } = state;
    // regenerate keeps hand-added bib fields, and leaves the database alone when a records.yaml is invalid
    // (the generated files go back as the task found them, so each is regenerated from the base or as it was, never what the agent wrote)
    let generated: Vec<&str> = GENERATED.iter().chain(DB_FILES.iter()).copied().collect();
    changes::sync_paths(b.base, b.staging, &generated)?;
    hooks.regenerate(b.staging)?;
    let now = changes::snapshot(b.staging)?;
    let changed = changes::diff(snap, &now);
    let entries: Vec<(String, String)> = changed.iter().map(|c| (c.letter().to_string(), c.path.clone())).collect();
    let issues = stopped_by_agent(task, &entries);
    if !issues.is_empty() {
        // it filed issues and did nothing else: keep them, record the stop
        *reason = check_failure(hooks, b, baseline)?;
        if reason.is_empty() {
            return Ok(Some(("failed".into(), format!("stopped by agent: {}", issues.join(", ")), now)));
        }
    } else {
        *judged = true;
        *reason = guardrail_failure(hooks, task, b, &changed, &now, baseline)?;
        if reason.is_empty() {
            return Ok(Some(("done".into(), String::new(), now)));
        }
    }
    Ok(None)
}

/// Run one task in the Staging copy and record its Change set: (status, files in it, note).
fn run_task(
    hooks: &mut dyn Hooks,
    task: &Task,
    b: &Batch,
    snap: &mut BTreeMap<String, String>,
    seq: usize,
) -> Result<(String, usize, String), Fault> {
    let path = b.staging.join(TASKS_DIR).join(format!("{}.md", task.name));
    let original = std::fs::read(&path).map_err(os_error)?;
    // what is wrong before the agent starts is not its doing; a check that fails here fails the
    // guardrail too, which then fails the task cleanly
    let baseline: Option<Vec<String>> =
        match unpanicked("the baseline check", || hooks.check_errors(b.staging, Some(b.root))) {
            Ok(errors) => Some(errors.into_iter().map(|e| e.message).collect()),
            Err(Fault::Interrupted) => return Err(Fault::Interrupted),
            Err(_) => None,
        };
    set_status(&path, "running")?;
    // issues the agent files carry the batch date
    let ran = hooks.run_agent(
        task,
        b.staging,
        b.root,
        b.options.timeout,
        &b.logs.join(format!("{}.log", task.name)),
        b.options.budget,
        b.date,
    );
    // the agent may not edit its own task: only the status changes, and only while it runs
    std::fs::write(&path, original).map_err(os_error)?;
    let (rc, output) = ran?;
    if rc != 0 {
        let out = strip(&output);
        let last = if out.is_empty() {
            "no output".to_string()
        } else {
            merlit_core::pytext::head(splitlines(out).last().copied().unwrap_or(""), 120)
        };
        discard_changes(b, snap)?;
        return fail_task(task, b, snap, seq, format!("agent exited {rc}: {last}"), None);
    }
    let mut state = Settling::default();
    let mut note = String::new();
    // check, regenerate and records parsing run in this process: a panic there must fail the task, not the batch
    let result = unpanicked("settling the task", || settle(hooks, task, b, snap, baseline.as_deref(), &mut state));
    let Settling { reason, judged } = state;
    match result {
        Ok(Some((status, note, now))) => {
            let files = record(task, b, snap, seq, &status, &note, now)?;
            return Ok((status, files, note));
        }
        Ok(None) => {}
        // Ctrl-C: no Change set is recorded for a task nobody checked
        Err(Fault::Interrupted) => return Err(Fault::Interrupted),
        Err(e) => note = e.note(200), // regenerate or the guardrail itself failed
    }
    discard_changes(b, snap)?;
    let title = (!reason.is_empty() || judged).then(|| format!("Task {} rejected by the guardrail", task.name));
    let why = if reason.is_empty() { note } else { reason };
    fail_task(task, b, snap, seq, why, title)
}

/// One progress line of `run`, flushed so a redirected or piped log shows it at once.
fn progress(out: &mut dyn Write, line: &str) {
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

// ---- the batch --------------------------------------------------------------------

/// `merlit tasks run`: prints as tasks.py did and returns its exit code (0, 1 a refusal, 2 a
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
    if !load_tasks(root).iter().any(|(t, _)| t.status() == "queued") {
        let _ = writeln!(out, "no queued tasks");
        return Ok(0);
    }
    if changes::batch_exists(root, &date) {
        let _ = writeln!(out, "error: batch {date} already exists ({}); accept or reject its Change sets, remove the folders, or pick another --date", changes::batch_folders(root, &date));
        return Ok(1);
    }
    // an absent command would fail every task after its agent ran
    if !hooks.exe().is_file() {
        let _ = writeln!(
            out,
            "error: the `merlit` command cannot run the checks a batch needs: {} is not a program ({INSTALL_HINT})",
            hooks.exe().display()
        );
        return Ok(1);
    }
    // the Data root's lock, never the Staging copy's: held until the batch ends, also on error or Ctrl-C
    let _lock = match crate::lock::take(root, "batch") {
        Ok(g) => g,
        Err(why) => {
            let _ = writeln!(out, "error: {why}");
            return Ok(1);
        }
    };
    progress(
        out,
        &format!(
            "batch {date}: copying the Data root into the Staging copy {}",
            changes::staging_dir(root, &date).display()
        ),
    );
    let result = changes::make_staging(root, &date)
        .and_then(|(staging, base)| run_batch(root, &staging, &base, &date, o, hooks, out));
    // the copy and its mirror are only the batch's working area: the Change sets hold its result
    changes::drop_staging(root, &date);
    result
}

fn run_batch(
    root: &Path,
    staging: &Path,
    base: &Path,
    date: &str,
    o: &Options,
    hooks: &mut dyn Hooks,
    out: &mut dyn Write,
) -> Result<u8, Fault> {
    let cap = o.ocr_cap as u64;
    let logs = changes::logs_dir(root, date);
    std::fs::create_dir_all(&logs).map_err(os_error)?;
    let b = Batch { root, staging, base, logs: &logs, date, options: o };

    let queued: Vec<(Task, PathBuf)> =
        load_tasks(staging).into_iter().filter(|(t, _)| t.status() == "queued").collect();
    // (valid, why the launcher cannot set its status when that alone makes it invalid): the check
    // does not report the second, so the skip note names it rather than send the user there
    let validity: Vec<(bool, Option<String>)> = queued
        .iter()
        .map(|(_, p)| match std::fs::read(p).ok().and_then(|bytes| String::from_utf8(bytes).ok()) {
            Some(raw) => {
                let f = p.to_string_lossy();
                let errors = core::task_errors(&f, &raw);
                let status = core::status_rewrite_error(&raw).filter(|e| errors == [format!("{f}: {e}")]);
                (errors.is_empty(), status)
            }
            None => (false, None),
        })
        .collect();
    let candidates: Vec<Queued> = queued
        .iter()
        .zip(&validity)
        .map(|((t, _), (valid, _))| Queued {
            valid: *valid,
            pages: t.ocr_pages(),
            pending: changes::pending_batch(root, &t.name),
        })
        .collect();
    let decisions = plan(&candidates, cap);
    let started = Instant::now();
    let n = queued.len();
    progress(
        out,
        &format!(
            "batch {date}: {n} queued task(s), OCR cap {cap}; Staging copy {}; logs {}",
            staging.display(),
            logs.display()
        ),
    );
    let mut snap = changes::snapshot(base)?;
    let (mut rows, mut spent) = (Vec::new(), 0u64);
    for (i, (((task, _), skip), (_, status_error))) in queued.iter().zip(decisions).zip(&validity).enumerate() {
        if super::proc::interrupted() {
            return Err(Fault::Interrupted);
        }
        let seq = i;
        let i = i + 1;
        let paper = py_get(&task.fm, "paper");
        let mut row =
            Row { name: task.name.clone(), paper: paper.clone(), ocr_pages: task.ocr_pages(), ..Row::default() };
        let mut took = None;
        if let Some(skip) = skip {
            row.status = "queued".into();
            row.note = match (&skip, status_error) {
                (core::Skip::Invalid, Some(why)) => format!("skipped: invalid task file ({why})"),
                _ => skip.note(),
            };
        } else {
            spent += task.ocr_pages();
            progress(
                out,
                &format!(
                    "[{i}/{n}] {} start {} ({paper}); log {}",
                    clock(),
                    task.name,
                    logs.join(format!("{}.log", task.name)).display()
                ),
            );
            let t0 = Instant::now();
            let (status, files, note) = run_task(hooks, task, &b, &mut snap, seq)?;
            (row.status, row.files, row.note) = (status, Some(files), note);
            took = Some(core::duration(t0.elapsed().as_secs_f64()));
        }
        progress(out, &core::progress_line(i, n, &row, took.as_deref()));
        rows.push(row);
    }

    let report = changes::report_path(root, date);
    if let Some(parent) = report.parent() {
        std::fs::create_dir_all(parent).map_err(os_error)?;
    }
    std::fs::write(&report, report_text(date, cap, spent, &rows)).map_err(os_error)?;
    progress(
        out,
        &format!(
            "{} batch finished in {}: {}",
            clock(),
            core::duration(started.elapsed().as_secs_f64()),
            core::summary(&rows)
        ),
    );
    let _ = writeln!(
        out,
        "batch {date}: Change sets in {}; report {}",
        changes::batch_dir(root, date).display(),
        report.display()
    );
    let _ = writeln!(out, "review them in the Dashboard's Tasks view, or run `merlit tasks accept {date} [TASK...]` / `merlit tasks reject {date} [TASK...]`");
    Ok(0)
}

/// The rows of the report `run` wrote for `date` (name, status, note): what the batch decided.
pub fn report_rows(root: &Path, date: &str) -> Option<Vec<(String, String, String)>> {
    let text = std::fs::read_to_string(changes::report_path(root, date)).ok()?;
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
