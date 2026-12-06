//! `literarthur tasks accept|reject`: settle the tasks of a batch in the user's checkout.
//!
//! `accept DATE` merges branch `batch/<DATE>` and marks every task that is `done` there `accepted`;
//! `accept DATE TASK...` cherry-picks only those tasks' commits. `reject DATE [TASK...]` marks the
//! named tasks (default: every `done` one not yet settled) `rejected`. Each ends in one commit of the
//! status change; a refusal is `error: <why>` and exit code 1, with the checkout as it was.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;

use literarthur_core::frontmatter::{self, Frontmatter};
use literarthur_core::pytext::{repr_str, splitlines};
use literarthur_core::tasks::{one_line, report_names, subject_outcome, trailer_task, valid_date, BATCH_PREFIX, DB_FILES, GENERATED, REPORTS_DIR, SETTLED, TASKS_DIR};

use super::proc::git;
use super::run::branch_exists;
use super::{read_text, set_status, Fault, Hooks, Refusal};

type Result<T> = std::result::Result<T, Refusal>;

fn user(message: impl Into<String>) -> Refusal {
    Refusal::User(message.into())
}

/// One task of a batch: its outcome there (`done` or `failed`) and the commit that recorded it.
#[derive(Debug, Clone, PartialEq)]
pub struct BatchTask {
    pub name: String,
    pub status: String,
    pub commit: String,
}

/// The generated files of `root`: INDEX.md, library.bib and, once they exist, the records database.
fn generated_files(root: &Path) -> Vec<String> {
    GENERATED.iter().chain(DB_FILES.iter().filter(|n| root.join(n).is_file())).map(|s| s.to_string()).collect()
}

/// `", ".join(items[:5])` and ` (+N more)` past five.
fn five(items: &[String]) -> String {
    literarthur_core::tasks::first_five(items)
}

/// The task names listed in the report committed at `sha`, or None when it cannot be read.
fn listed_names(root: &Path, sha: &str, date: &str) -> std::result::Result<Option<BTreeSet<String>>, Fault> {
    let r = git(root, &["show", &format!("{sha}:{TASKS_DIR}/{REPORTS_DIR}/{date}.md")], false)?;
    Ok(r.ok().then(|| report_names(&r.stdout).into_iter().collect()))
}

/// (branch, the shas of the batch's commits oldest first, its tasks in first-seen order) of
/// `batch/<date>`, anchored on its report as tasks.py did: the task commits are the contiguous run
/// of `Task:`-trailer commits just below the newest `report: batch <date>` commit of the first-parent
/// history (from the tip when there is no report), whose tasks the report lists.
pub fn load_batch(root: &Path, date: &str) -> Result<(String, Vec<String>, Vec<BatchTask>)> {
    if !valid_date(date) {
        return Err(user(format!("date must be YYYY-MM-DD, got {}", repr_str(date))));
    }
    let branch = format!("{BATCH_PREFIX}{date}");
    if !branch_exists(root, &branch)? {
        return Err(user(format!("branch {branch} does not exist")));
    }
    let out = git(root, &["log", "--first-parent", "--format=%H%x1f%s", &branch], true)?.stdout;
    let log: Vec<(String, String)> = splitlines(&out)
        .into_iter()
        .map(|l| match l.split_once('\x1f') {
            Some((a, b)) => (a.to_string(), b.to_string()),
            None => (l.to_string(), String::new()),
        })
        .collect();
    let top = log.iter().position(|(_, s)| *s == format!("report: batch {date}"));
    let listed = match top {
        Some(t) => listed_names(root, &log[t].0, date)?,
        None => None,
    };
    let start = top.map_or(0, |t| t + 1);
    let mut run = Vec::new(); // newest first
    for (sha, subject) in &log[start..] {
        let body = git(root, &["show", "-s", "--format=%B", sha], true)?.stdout;
        let Some(name) = trailer_task(&body) else { break };
        if listed.as_ref().is_some_and(|l| !l.contains(&name)) {
            break;
        }
        run.push((sha.clone(), subject.clone(), name));
    }
    // oldest first, so a later commit of a task wins (its place stays where it was first seen)
    let mut found: Vec<BatchTask> = Vec::new();
    for (sha, subject, name) in run.iter().rev() {
        if let Some(kind) = subject_outcome(subject) {
            let t = BatchTask { name: name.clone(), status: kind.to_string(), commit: sha.clone() };
            match found.iter_mut().find(|f| f.name == *name) {
                Some(f) => *f = t,
                None => found.push(t),
            }
        }
    }
    if found.is_empty() {
        return Err(user(format!("no task commit found on {branch} (a `Task:` trailer is what marks one)")));
    }
    let shas = log[..start + run.len()].iter().rev().map(|(s, _)| s.clone()).collect();
    Ok((branch, shas, found))
}

/// Whether the first-parent history of `branch` holds the batch's report commit: the run finished.
fn has_report(root: &Path, branch: &str, date: &str) -> Result<bool> {
    let out = git(root, &["log", "--first-parent", "--format=%s", branch], true)?.stdout;
    Ok(splitlines(&out).into_iter().any(|s| s == format!("report: batch {date}")))
}

/// The paths one commit changes.
fn commit_paths(root: &Path, sha: &str) -> std::result::Result<Vec<String>, Fault> {
    let out = git(root, &["diff-tree", "--no-commit-id", "--name-only", "-r", "-z", "--root", sha], true)?.stdout;
    Ok(out.split('\0').filter(|p| !p.is_empty()).map(str::to_string).collect())
}

/// Every path `git status` lists as changed or untracked.
fn dirty_paths(root: &Path) -> std::result::Result<Vec<String>, Fault> {
    let out = git(root, &["status", "--porcelain", "-z", "-uall"], true)?.stdout;
    let entries: Vec<&str> = out.split('\0').collect();
    let (mut paths, mut i) = (Vec::new(), 0);
    while i < entries.len() {
        let entry = entries[i];
        i += 1;
        if entry.chars().count() > 3 {
            paths.push(entry.chars().skip(3).collect());
            if entry.starts_with('R') || entry.starts_with('C') {
                i += 1; // a rename lists the old path as a second field
            }
        }
    }
    Ok(paths)
}

/// A refusal when the index holds staged changes or a file of `affected` has uncommitted changes.
fn require_clean(root: &Path, affected: &BTreeSet<String>) -> Result<()> {
    if !git(root, &["diff", "--cached", "--quiet"], false)?.ok() {
        return Err(user("the index has staged changes; commit or unstage them first"));
    }
    let clash: Vec<String> = dirty_paths(root)?.into_iter().collect::<BTreeSet<_>>().intersection(affected).cloned().collect();
    if !clash.is_empty() {
        return Err(user(format!("uncommitted changes in files this would touch: {}", five(&clash))));
    }
    Ok(())
}

/// The status of tasks/<name>.md in the checkout (as Python's `str()` shows it), or None when the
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

fn args_of(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

/// Run a git command that may stop on conflicts. A conflict limited to the generated files is
/// resolved by taking our side and regenerating them; then `cont` carries on. Any other conflict or
/// failure, the regeneration's included, runs `abort` (which restores the checkout) and refuses.
fn git_operation(root: &Path, hooks: &mut dyn Hooks, args: &[String], cont: &[&str], abort: &[&str]) -> Result<()> {
    let mut r = git(root, &args_of(args), false)?;
    while !r.ok() {
        let out = git(root, &["diff", "--name-only", "-z", "--diff-filter=U"], false)?.stdout;
        let conflicted: Vec<String> = out.split('\0').filter(|p| !p.is_empty()).map(str::to_string).collect();
        let generated = generated_files(root);
        let other: Vec<String> = conflicted.iter().filter(|p| !generated.contains(p) && !DB_FILES.contains(&p.as_str())).cloned().collect();
        if conflicted.is_empty() || !other.is_empty() {
            git(root, abort, false)?;
            let why = if other.is_empty() {
                one_line(if r.stderr.is_empty() { &r.stdout } else { &r.stderr }, 200)
            } else {
                format!("conflicts in {}", other.iter().take(5).cloned().collect::<Vec<_>>().join(", "))
            };
            return Err(user(format!("git {} aborted, the checkout is as it was: {why}", args[0])));
        }
        let mut checkout = vec!["checkout", "--ours", "--"];
        checkout.extend(args_of(&conflicted));
        git(root, &checkout, true)?;
        match hooks.regenerate(root) {
            Ok(()) => {}
            Err(Fault::Interrupted) => return Err(Fault::Interrupted.into()),
            Err(e) => {
                git(root, abort, false)?;
                let names = conflicted.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
                return Err(user(format!("git {} aborted, the checkout is as it was: could not regenerate {names}: {}", args[0], one_line(&e.message(), 200))));
            }
        }
        let generated = generated_files(root);
        let mut add = vec!["add", "--"];
        add.extend(args_of(&generated));
        git(root, &add, true)?;
        let mut next = vec!["-c", "core.editor=true"];
        next.extend(cont);
        r = git(root, &next, false)?;
    }
    Ok(())
}

/// Set `status` in the task files of `names` (with `regen`, also regenerate the generated files)
/// and commit. When the regeneration or the commit fails (the pre-commit hook), the files go back
/// to HEAD and the step is refused.
fn commit_status(root: &Path, hooks: &mut dyn Hooks, names: &[String], status: &str, message: &str, regen: bool) -> Result<()> {
    for name in names {
        set_status(&root.join(TASKS_DIR).join(format!("{name}.md")), status)?;
    }
    let mut paths: Vec<String> = names.iter().map(|n| format!("{TASKS_DIR}/{n}.md")).collect();
    let attempt = (|| -> std::result::Result<(), Fault> {
        if regen {
            paths.extend(generated_files(root));
            hooks.regenerate(root)?;
            for n in generated_files(root) {
                if !paths.contains(&n) {
                    paths.push(n); // a database it created
                }
            }
        }
        let mut add = vec!["add", "--"];
        add.extend(args_of(&paths));
        git(root, &add, true)?;
        git(root, &["commit", "-q", "-m", message], true)?;
        Ok(())
    })();
    match attempt {
        Ok(()) => Ok(()),
        Err(Fault::Interrupted) => Err(Fault::Interrupted.into()),
        Err(e) => {
            let mut reset = vec!["reset", "-q", "HEAD", "--"];
            reset.extend(args_of(&paths));
            git(root, &reset, false)?;
            let mut checkout = vec!["checkout", "--"];
            checkout.extend(args_of(&paths));
            git(root, &checkout, false)?;
            Err(user(format!("could not commit the {status} status, files restored: {}", one_line(&e.message(), 200))))
        }
    }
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

/// Merge batch/<date> (no names) or cherry-pick the named tasks' commits, then mark them `accepted`.
pub fn accept(root: &Path, date: &str, names: &[String], hooks: &mut dyn Hooks, out: &mut dyn Write) -> Result<u8> {
    let names = unique(names);
    let (branch, shas, batch) = load_batch(root, date)?;
    if !has_report(root, &branch, date)? {
        // a run cut short (crashed, killed) may leave a candidate commit the guardrail never judged
        return Err(user(format!(
            "{branch} has no report (no `report: batch {date}` commit): its run did not finish, so its last commit may not have passed the guardrail; reject its tasks, or remove the branch and run the batch again"
        )));
    }
    let find = |n: &str| batch.iter().find(|t| t.name == n);
    for n in &names {
        let Some(t) = find(n) else {
            return Err(user(format!("{n} is not a task of {branch}")));
        };
        if t.status != "done" {
            return Err(user(format!("task {n} is {} in {branch}: only a done task can be accepted", t.status)));
        }
        let current = current_status(root, n);
        if current.as_deref() != Some("queued") {
            let shown = current.filter(|s| !s.is_empty()).unwrap_or_else(|| "missing".into());
            return Err(user(format!("task {n} is {shown} in this checkout: only a queued task can be cherry-picked")));
        }
    }
    let mut picked: Vec<String> = names.iter().filter_map(|n| find(n).map(|t| t.commit.clone())).collect();
    picked.sort_by_key(|c| shas.iter().position(|s| s == c));
    let mut touched = BTreeSet::new();
    for sha in if picked.is_empty() { &shas } else { &picked } {
        touched.extend(commit_paths(root, sha)?);
    }
    touched.extend(generated_files(root));
    require_clean(root, &touched)?;
    let cards: Vec<String> = dirty_paths(root)?.into_iter().filter(|p| p.starts_with("papers/")).collect();
    if !cards.is_empty() {
        // INDEX.md and library.bib are rebuilt from the working tree: a card in progress would leak in
        return Err(user(format!("uncommitted changes under papers/ would leak into INDEX.md and library.bib: {}", five(&cards))));
    }
    let (marked, how) = if !names.is_empty() {
        let mut args = vec!["cherry-pick".to_string()];
        args.extend(picked);
        git_operation(root, hooks, &args, &["cherry-pick", "--continue"], &["cherry-pick", "--abort"])?;
        (names, "cherry-picked")
    } else {
        let args: Vec<String> = ["merge", "--no-ff", "-m", &format!("accept: merge {branch}"), &branch].iter().map(|s| s.to_string()).collect();
        git_operation(root, hooks, &args, &["commit", "--no-edit"], &["merge", "--abort"])?;
        let marked = batch.iter().filter(|t| t.status == "done" && current_status(root, &t.name).as_deref() == Some("done")).map(|t| t.name.clone()).collect();
        (marked, "merged")
    };
    if !marked.is_empty() {
        commit_status(root, hooks, &marked, "accepted", &format!("accept: {} (batch {date})\n", marked.join(", ")), true)?;
    }
    let list = if marked.is_empty() { "none".to_string() } else { marked.join(", ") };
    let _ = writeln!(out, "{how} {branch}; accepted: {list}");
    Ok(0)
}

/// Mark the named tasks of batch/<date> (default: every `done` one not yet accepted or rejected)
/// `rejected`.
pub fn reject(root: &Path, date: &str, names: &[String], hooks: &mut dyn Hooks, out: &mut dyn Write) -> Result<u8> {
    let names = unique(names);
    let (branch, _shas, batch) = load_batch(root, date)?;
    let settled = |s: &Option<String>| s.as_deref().is_some_and(|s| SETTLED.contains(&s));
    for n in &names {
        let Some(t) = batch.iter().find(|t| t.name == *n) else {
            return Err(user(format!("{n} is not a task of {branch}")));
        };
        if t.status != "done" && t.status != "failed" {
            return Err(user(format!("task {n} is {} in {branch}", t.status)));
        }
        let current = current_status(root, n);
        if settled(&current) {
            return Err(user(format!("task {n} is already {}", current.unwrap_or_default())));
        }
    }
    let todo: Vec<String> = if names.is_empty() { batch.iter().filter(|t| t.status == "done").map(|t| t.name.clone()).collect() } else { names };
    let todo: Vec<String> = todo.into_iter().filter(|n| !settled(&current_status(root, n))).collect();
    let missing: Vec<String> = todo.iter().filter(|n| current_status(root, n).is_none()).cloned().collect();
    if !missing.is_empty() {
        return Err(user(format!("no task file in this checkout for: {}", missing.join(", "))));
    }
    if todo.is_empty() {
        let _ = writeln!(out, "nothing to reject in {branch}");
        return Ok(0);
    }
    require_clean(root, &todo.iter().map(|n| format!("{TASKS_DIR}/{n}.md")).collect())?;
    commit_status(root, hooks, &todo, "rejected", &format!("reject: {} (batch {date})\n", todo.join(", ")), false)?;
    let _ = writeln!(out, "rejected: {}", todo.join(", "));
    Ok(0)
}
