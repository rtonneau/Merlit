//! The checks outside the paper folders: the flat layout, the task and issue files, and the OneDrive
//! conflict copies.

use super::paper::all_digits;
use super::{glob, read_py, Failure, Paths, ISSUES_DIR, PAPERS_DIR, TASKS_DIR};
use crate::frontmatter::{self, Frontmatter, Value};
use crate::issues::DECISION_HEADING;
use crate::pytext::{lstrip, rstrip, splitlines, strip};
use crate::source::{join, FileSource};

/// The pre-flatten topic folders, which must no longer exist.
pub const LEGACY_TOPIC_DIRS: [&str; 2] = ["UHDR", "PFAS"];
/// The statuses of a task (tasks/README.md).
pub const TASK_STATUSES: [&str; 6] = ["queued", "running", "done", "failed", "accepted", "rejected"];
/// The required, non-empty list fields of a task; `web` is an optional list.
pub const TASK_LISTS: [&str; 2] = ["allowed", "done"];
/// The statuses of an issue (issues/README.md).
pub const ISSUE_STATUSES: [&str; 3] = ["open", "decided", "done"];
/// The severities of an issue.
pub const ISSUE_SEVERITIES: [&str; 2] = ["error", "warning"];

/// check.py `layout_errors`: anything that breaks the flat `papers/<folder>/` layout.
pub fn layout_errors(src: &dyn FileSource, paths: &Paths) -> Vec<Failure> {
    let mut out = Vec::new();
    if !src.is_dir(PAPERS_DIR) {
        out.push(Failure::new(format!("{}: missing papers/ directory", paths.show(PAPERS_DIR)), None, "layout"));
    }
    let mut names = src.list_dir("").unwrap_or_default();
    paths.sort(&mut names);
    for d in names {
        if !src.is_dir(&d) || d.starts_with('.') || d == PAPERS_DIR {
            continue;
        }
        if LEGACY_TOPIC_DIRS.contains(&d.as_str()) {
            out.push(Failure::new(
                format!("{}: legacy topic folder; papers live flat in {PAPERS_DIR}/<folder>/", paths.show(&d)),
                None,
                "layout",
            ));
            continue;
        }
        // the first in listing order, as Path.iterdir() gave them
        let inner = src
            .list_dir(&d)
            .unwrap_or_default()
            .into_iter()
            .find(|c| src.is_dir(&format!("{d}/{c}")) && src.is_file(&format!("{d}/{c}/card.md")));
        if let Some(first) = inner {
            out.push(Failure::new(
                format!("{}: holds paper folders ({first}, ...) outside {PAPERS_DIR}/", paths.show(&d)),
                None,
                "layout",
            ));
        }
    }
    out
}

/// `fm.get(name)` truthy (a non-empty text or list).
fn truthy(fm: &Frontmatter, name: &str) -> bool {
    fm.get(name).is_some_and(Value::truthy)
}

/// The `*.md` files of a folder but its README (any case), each with its frontmatter and body;
/// a file that does not read or has no frontmatter is an error of its own.
fn documents(
    src: &dyn FileSource,
    paths: &Paths,
    dir: &str,
    errors: &mut Vec<String>,
) -> Vec<(String, Frontmatter, String)> {
    let mut out = Vec::new();
    for name in glob(src, paths, dir, ".md") {
        if name.to_lowercase() == "readme.md" {
            continue;
        }
        let f = paths.show(&format!("{dir}/{name}"));
        let text = match read_py(src, &format!("{dir}/{name}")) {
            Ok(t) => t,
            Err(e) => {
                errors.push(format!("{f}: {e}"));
                continue;
            }
        };
        let Some(fm) = frontmatter::parse_check(&text) else {
            errors.push(format!("{f}: no frontmatter"));
            continue;
        };
        let body = frontmatter::check_body(&text).to_string();
        out.push((f, fm, body));
    }
    out
}

/// The `status` errors of a task or issue.
fn status_errors(f: &str, fm: &Frontmatter, statuses: &[&str], errors: &mut Vec<String>) {
    match fm.get("status") {
        Some(v) if v.truthy() => {
            if !matches!(v, Value::Text(t) if statuses.contains(&t.as_str())) {
                errors.push(format!("{f}: bad status '{}' (want one of {})", v.py_str(), statuses.join(", ")));
            }
        }
        _ => errors.push(format!("{f}: missing field 'status'")),
    }
}

/// The `paper` errors of a task or issue: a single value is required.
fn paper_field_errors(f: &str, fm: &Frontmatter, errors: &mut Vec<String>) {
    if !truthy(fm, "paper") {
        errors.push(format!("{f}: missing field 'paper'"));
    } else if matches!(fm.get("paper"), Some(Value::List(_))) {
        errors.push(format!("{f}: 'paper' must be a single value"));
    }
}

/// check.py `task_errors`: the task files (tasks/*.md but README.md); no tasks/ folder is valid.
pub fn task_errors(src: &dyn FileSource, paths: &Paths) -> Vec<Failure> {
    if !src.is_dir(TASKS_DIR) {
        return Vec::new();
    }
    let mut errors = Vec::new();
    for (f, fm, body) in documents(src, paths, TASKS_DIR, &mut errors) {
        task_doc_errors(&f, &fm, &body, &mut errors);
    }
    errors.into_iter().map(|e| Failure::new(e, None, "task")).collect()
}

/// The errors of one task file whose text (universal newlines, as `read_text` gives it) is `text`,
/// each `<f>: <problem>`: the rules of [`task_errors`], which the batch launcher applies to skip an
/// invalid task (`merlit tasks run`) and the Dashboard to tell which task it would skip.
pub fn task_text_errors(f: &str, text: &str) -> Vec<String> {
    let mut errors = Vec::new();
    match frontmatter::parse_check(text) {
        None => errors.push(format!("{f}: no frontmatter")),
        Some(fm) => task_doc_errors(f, &fm, frontmatter::check_body(text), &mut errors),
    }
    errors
}

fn task_doc_errors(f: &str, fm: &Frontmatter, body: &str, errors: &mut Vec<String>) {
    status_errors(f, fm, &TASK_STATUSES, errors);
    paper_field_errors(f, fm, errors);
    for name in TASK_LISTS {
        match fm.get(name) {
            Some(v) if v.truthy() => {
                if !matches!(v, Value::List(_)) {
                    errors.push(format!("{f}: '{name}' must be a list like [a, b]"));
                }
            }
            _ => errors.push(format!("{f}: missing field '{name}'")),
        }
    }
    if matches!(fm.get("web"), Some(Value::Text(_))) {
        errors.push(format!("{f}: 'web' must be a list like [a, b]"));
    }
    match fm.get("ocr_pages") {
        None => errors.push(format!("{f}: missing field 'ocr_pages'")),
        Some(Value::Text(t)) if t.is_empty() => errors.push(format!("{f}: missing field 'ocr_pages'")),
        Some(Value::Text(t)) if all_digits(t, None) => {}
        Some(v) => errors.push(format!("{f}: bad ocr_pages '{}' (want an integer >= 0)", v.py_str())),
    }
    if strip(body).is_empty() {
        errors.push(format!("{f}: empty body (the body is the agent's prompt)"));
    }
}

/// check.py `decision_errors`: the optional `## Decision` section of an issue may appear once,
/// never on an `open` issue, and must hold text. Lines inside code fences are not headings.
fn decision_errors(f: &str, status: Option<&Value>, body: &str) -> Vec<String> {
    let lines = splitlines(body);
    let mut heads = Vec::new();
    let mut fenced = false;
    for (n, line) in lines.iter().enumerate() {
        let after = lstrip(line);
        if after.starts_with("```") || after.starts_with("~~~") {
            fenced = !fenced;
        } else if !fenced && rstrip(line) == DECISION_HEADING {
            heads.push(n);
        }
    }
    let mut errors = Vec::new();
    let Some(&last) = heads.last() else { return errors };
    if heads.len() > 1 {
        errors.push(format!("{f}: more than one '{DECISION_HEADING}' section"));
    }
    if matches!(status, Some(Value::Text(s)) if s == "open") {
        errors.push(format!(
            "{f}: '{DECISION_HEADING}' section on an open issue (the user's ruling sets status: decided)"
        ));
    }
    if strip(&lines[last + 1..].join("\n")).is_empty() {
        errors.push(format!("{f}: empty '{DECISION_HEADING}' section"));
    }
    errors
}

/// check.py `issue_errors`: the issue files (issues/*.md but README.md); no issues/ folder is valid.
pub fn issue_errors(src: &dyn FileSource, paths: &Paths) -> Vec<Failure> {
    if !src.is_dir(ISSUES_DIR) {
        return Vec::new();
    }
    let mut errors = Vec::new();
    for (f, fm, body) in documents(src, paths, ISSUES_DIR, &mut errors) {
        status_errors(&f, &fm, &ISSUE_STATUSES, &mut errors);
        paper_field_errors(&f, &fm, &mut errors);
        if let Some(task) = fm.get("task") {
            if !task.truthy() || matches!(task, Value::List(_)) {
                errors.push(format!("{f}: 'task' must be a single value (omit it when there is no source task)"));
            }
        }
        if let Some(severity) = fm.get("severity") {
            if !matches!(severity, Value::Text(s) if ISSUE_SEVERITIES.contains(&s.as_str())) {
                errors.push(format!(
                    "{f}: bad severity '{}' (want one of {}, or omit it for error)",
                    severity.py_str(),
                    ISSUE_SEVERITIES.join(", ")
                ));
            }
        }
        if strip(&body).is_empty() {
            errors.push(format!("{f}: empty body"));
        }
        errors.extend(decision_errors(&f, fm.get("status"), &body));
    }
    errors.into_iter().map(|e| Failure::new(e, None, "issue")).collect()
}

/// The folders `conflict_errors` does not walk.
const SKIPPED_DIRS: [&str; 2] = ["node_modules", "target"];

/// The OneDrive conflict copies under the root: a file `<stem>-<NAME>[-N].<ext>` next to
/// `<stem>.<ext>`, `NAME` being one of `machines` (this machine's name and the folders of `env/`).
pub fn conflict_errors(src: &dyn FileSource, paths: &Paths, machines: &[String]) -> Vec<Failure> {
    let mut out = Vec::new();
    let mut stack = vec![String::new()];
    while let Some(dir) = stack.pop() {
        let mut names = src.list_dir(&dir).unwrap_or_default();
        paths.sort(&mut names);
        for name in &names {
            let rel = join(&dir, name);
            if src.is_dir(&rel) {
                if !name.starts_with('.') && !SKIPPED_DIRS.contains(&name.as_str()) {
                    stack.push(rel);
                }
            } else if let Some(original) = conflict_original(name, machines).filter(|o| names.contains(o)) {
                out.push(Failure::new(
                    format!("{}: OneDrive conflict copy of {original}", paths.show(&rel)),
                    None,
                    "conflict",
                ));
            }
        }
    }
    out
}

/// The name of the file `name` is a conflict copy of (`a-PC-2.md` gives `a.md`), without checking that it exists.
fn conflict_original(name: &str, machines: &[String]) -> Option<String> {
    let (stem, ext) = name.rsplit_once('.').map_or((name, String::new()), |(s, e)| (s, format!(".{e}")));
    let lower = stem.to_lowercase();
    // the stem as is, and with one trailing `-N` removed (the machine name may itself end in `-<digits>`)
    let mut forms = vec![lower.as_str()];
    if let Some((head, n)) = lower.rsplit_once('-') {
        if all_digits(n, None) && !n.is_empty() {
            forms.push(head);
        }
    }
    machines.iter().find_map(|m| {
        let tail = format!("-{}", m.to_lowercase());
        forms.iter().find_map(|f| {
            // the stem is cut at the byte length of the lower-cased text: only when lower-casing kept the length
            let cut = f.strip_suffix(&tail)?.len();
            (lower.len() == stem.len() && cut > 0).then(|| format!("{}{ext}", &stem[..cut]))
        })
    })
}
