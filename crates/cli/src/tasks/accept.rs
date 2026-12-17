//! `merlit tasks accept|reject`: settle the Change sets of a batch (ADR 0017).
//!
//! `accept DATE` copies the Change sets of the batch into the Data root, in the batch's order, and
//! sets each task of them `accepted` (a task that failed keeps `failed`: its Change set is the issue
//! the launcher filed for it); `accept DATE TASK...` takes only those tasks, which must have
//! `done`. It refuses, changing nothing, when a file of a Change set is not in the Data root as the
//! Staging copy found it (another edit, or an earlier task of the batch not accepted): it names the
//! files. INDEX.md, library.bib and the records database are regenerated from the Data root rather
//! than copied. `reject DATE [TASK...]` drops the Change sets and sets the tasks `rejected`; the
//! Change set of a task that was settled elsewhere or whose task file is gone cannot be accepted, so
//! it is dropped too, the task file left as it is, and the output says so.
//! A Change set is deleted once it is accepted or rejected. Neither runs git; a refusal is
//! `error: <why>` and exit code 1.

use std::io::Write;
use std::path::Path;

use merlit_core::frontmatter::{self, Frontmatter};
use merlit_core::pytext::repr_str;
use merlit_core::tasks::{first_five, one_line, valid_date, SETTLED, TASKS_DIR};

use super::changes::{self, ChangeSet};
use super::{read_text, set_status, Fault, Hooks, Refusal};

type Result<T> = std::result::Result<T, Refusal>;

fn user(message: impl Into<String>) -> Refusal {
    Refusal::User(message.into())
}

/// The status of tasks/<name>.md in the Data root (as Python's `str()` shows it), or None when the
/// file is missing.
fn current_status(root: &Path, name: &str) -> Option<String> {
    let path = root.join(TASKS_DIR).join(format!("{name}.md"));
    if !path.is_file() {
        return None;
    }
    let text = read_text(&path).unwrap_or_default();
    let fm: Frontmatter = frontmatter::parse_check(&text).unwrap_or_default();
    Some(frontmatter::py_get(&fm, "status"))
}

/// The names without repeats, first occurrence kept.
fn unique(names: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in names {
        if !out.contains(n) {
            out.push(n.clone());
        }
    }
    out
}

/// The Change sets of the batch of `date` the user means: the named tasks', else all of them.
fn select(root: &Path, date: &str, names: &[String]) -> Result<Vec<ChangeSet>> {
    if !valid_date(date) {
        return Err(user(format!("date must be YYYY-MM-DD, got {}", repr_str(date))));
    }
    let sets = changes::batch_sets(root, date).map_err(user)?;
    if sets.is_empty() {
        return Err(user(format!(
            "batch {date} has no Change set left in {} (none was made, or all were accepted or rejected)",
            changes::batch_dir(root, date).display()
        )));
    }
    for n in names {
        if !sets.iter().any(|s| s.task == *n) {
            return Err(user(format!("{n} has no Change set in batch {date}")));
        }
    }
    Ok(sets.into_iter().filter(|s| names.is_empty() || names.contains(&s.task)).collect())
}

/// Copy the Change sets of batch `date` (every task's, or the named tasks') into the Data root and
/// mark the tasks `accepted`.
pub fn accept(root: &Path, date: &str, names: &[String], hooks: &mut dyn Hooks, out: &mut dyn Write) -> Result<u8> {
    let names = unique(names);
    let targets = select(root, date, &names)?;
    for s in &targets {
        if !names.is_empty() && s.status != "done" {
            return Err(user(format!(
                "task {} is {} in batch {date}: only a done task can be accepted (accept the whole batch to keep the issue it filed)",
                s.task, s.status
            )));
        }
        let current = current_status(root, &s.task);
        if current.as_deref() != Some("queued") {
            let shown = current.filter(|c| !c.is_empty()).unwrap_or_else(|| "missing".into());
            return Err(user(format!(
                "task {} is {shown} in the Data root: only a queued task can be accepted (reject drops its Change set)",
                s.task
            )));
        }
    }
    let refs: Vec<&ChangeSet> = targets.iter().collect();
    let clash = changes::conflicts(root, &refs).map_err(user)?;
    if !clash.is_empty() {
        return Err(user(format!(
            "the Data root changed since the Staging copy was made, nothing was accepted: {} (accept the earlier tasks of the batch first, or reject these)",
            first_five(&clash)
        )));
    }
    let (mut copied, mut accepted, mut kept_failed, mut regenerate) = (0, Vec::new(), Vec::new(), false);
    for s in &targets {
        copied += changes::apply(root, s)
            .map_err(|why| user(format!("{why}; accept again to finish: the Change sets are kept")))?;
        regenerate |= s.files.iter().any(|f| f.generated);
        // a failed task keeps `failed`: it is the user's to retry or reject, not accepted work
        let status = if s.status == "done" { "accepted" } else { "failed" };
        set_status(&root.join(TASKS_DIR).join(format!("{}.md", s.task)), status)?;
        // one task at a time, so an error part-way leaves the tasks before it settled and the rest to accept again
        changes::drop_change_set(root, date, &s.task).map_err(user)?;
        if status == "accepted" {
            accepted.push(s.task.clone())
        } else {
            kept_failed.push(s.task.clone())
        }
    }
    let mut warning = None;
    if regenerate {
        match hooks.regenerate(root) {
            Ok(None) => {}
            // a records.yaml that does not validate: the database stays as it was
            Ok(Some(why)) => warning = Some(format!("warning: {why}; `merlit check` names the file, then run `merlit build db`")),
            Err(Fault::Interrupted) => return Err(Fault::Interrupted.into()),
            Err(e) => {
                warning = Some(format!(
                    "warning: could not regenerate INDEX.md, library.bib and the records database ({}); run `merlit build index`, `build bib` and `build db`",
                    one_line(&e.message(), 200)
                ))
            }
        }
    }
    let list = if accepted.is_empty() { "none".to_string() } else { accepted.join(", ") };
    let failed = if kept_failed.is_empty() {
        String::new()
    } else {
        format!("; failed, kept as failed (their issues copied): {}", kept_failed.join(", "))
    };
    let _ = writeln!(out, "accepted: {list} (batch {date}); {copied} file(s) copied into the Data root{failed}");
    if let Some(line) = warning {
        let _ = writeln!(out, "{line}");
    }
    Ok(0)
}

/// Drop the Change sets of batch `date` (every task's, or the named tasks') and mark the tasks
/// `rejected`. The Change set of a task that was settled elsewhere (`accepted` or `rejected` in
/// its task file) or whose task file is gone cannot be accepted any more: it is dropped too, the
/// task file left as it is, and the output says so per task.
pub fn reject(root: &Path, date: &str, names: &[String], out: &mut dyn Write) -> Result<u8> {
    let names = unique(names);
    let targets = select(root, date, &names)?;
    let (mut rejected, mut dropped) = (Vec::new(), Vec::new());
    for s in &targets {
        match current_status(root, &s.task) {
            None => dropped.push(format!("{} (no task file)", s.task)),
            Some(c) if SETTLED.contains(&c.as_str()) => dropped.push(format!("{} (already {c})", s.task)),
            Some(_) => {
                set_status(&root.join(TASKS_DIR).join(format!("{}.md", s.task)), "rejected")?;
                rejected.push(s.task.as_str());
            }
        }
        changes::drop_change_set(root, date, &s.task).map_err(user)?;
    }
    let list = if rejected.is_empty() { "none".to_string() } else { rejected.join(", ") };
    let _ = writeln!(out, "rejected: {list} (batch {date})");
    if !dropped.is_empty() {
        let _ = writeln!(out, "dropped, task file left as it is: {}", dropped.join(", "));
    }
    Ok(0)
}
