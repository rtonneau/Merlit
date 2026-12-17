//! File an issue for the user in `ROOT/issues/` (format: issues/README.md).
//!
//! Writes `issues/YYYY-MM-DD_<slug>.md` (slug from the title; suffix `-2`, `-3` on a collision)
//! with `status: open`. Only the user sets `decided`. The file is byte-for-byte what the former
//! `tools/base/issues.py` wrote.

use std::io::Write;
use std::path::{Path, PathBuf};

use merlit_core::issues::slugify;

pub const ISSUES_DIR: &str = "issues";
pub const SEVERITIES: [&str; 2] = ["error", "warning"];

/// What `file` needs; `task` may be None or empty; `severity` is `error` (not written to the
/// file) or `warning`; `today` (`YYYY-MM-DD`) is the local date when None.
pub struct NewIssue<'a> {
    pub paper: &'a str,
    pub task: Option<&'a str>,
    pub title: &'a str,
    pub body: &'a str,
    pub severity: &'a str,
    pub today: Option<&'a str>,
}

/// The text of an issue file, without validation.
fn render(i: &NewIssue) -> String {
    let mut lines = vec!["---".to_string(), "status: open".to_string(), format!("paper: {}", i.paper)];
    if let Some(task) = i.task.filter(|t| !t.is_empty()) {
        lines.push(format!("task: {task}"));
    }
    if i.severity != "error" {
        lines.push(format!("severity: {}", i.severity));
    }
    let title = i.title.split_whitespace().collect::<Vec<_>>().join(" ");
    lines.extend(["---".to_string(), format!("# {title}"), String::new(), i.body.trim().to_string(), String::new()]);
    lines.join("\n")
}

fn validate(i: &NewIssue) -> Result<(), String> {
    if !SEVERITIES.contains(&i.severity) {
        return Err(format!("severity must be one of {}: {:?}", SEVERITIES.join(", "), i.severity));
    }
    if i.paper.is_empty() || i.title.is_empty() || i.body.trim().is_empty() {
        return Err("paper, title and body are required".into());
    }
    for (name, value) in [("paper", i.paper), ("task", i.task.unwrap_or(""))] {
        if value.contains(['\r', '\n', ',', '[', ']']) {
            return Err(format!("{name} must be a single plain value: {value:?}"));
        }
    }
    Ok(())
}

/// Write a new open issue and return its path; never overwrites a file.
pub fn file(root: &Path, i: &NewIssue) -> Result<PathBuf, String> {
    validate(i)?;
    let folder = root.join(ISSUES_DIR);
    std::fs::create_dir_all(&folder).map_err(|e| format!("cannot create {}: {e}", folder.display()))?;
    let today = match i.today {
        Some(d) => d.to_string(),
        None => chrono::Local::now().format("%Y-%m-%d").to_string(),
    };
    let stem = format!("{today}_{}", slugify(i.title));
    let text = render(i);
    for n in 1.. {
        let name = if n == 1 { format!("{stem}.md") } else { format!("{stem}-{n}.md") };
        let path = folder.join(name);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut fh) => {
                fh.write_all(text.as_bytes()).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("cannot write {}: {e}", path.display())),
        }
    }
    unreachable!("the loop only returns")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("merlit-cli-issue-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn issue<'a>(paper: &'a str, task: Option<&'a str>, title: &'a str, body: &'a str) -> NewIssue<'a> {
        NewIssue { paper, task, title, body, severity: "error", today: Some("2026-01-02") }
    }

    // test_file_issue_writes_open_issue (the check part is the integration test `issue_file_writes_an_issue_the_base_check_accepts`)
    // scenario: issues-and-rulings/Issue is written open
    #[test]
    fn file_issue_writes_open_issue() {
        let root = tmp("writes");
        let p = file(&root, &issue("2099_X_y", Some("t1"), "Wrong value, p. 3!", "G is 2.8, not 28.")).unwrap();
        assert_eq!(p, root.join("issues").join("2026-01-02_wrong-value-p-3.md"));
        let text = String::from_utf8(std::fs::read(&p).unwrap()).unwrap();
        assert_eq!(
            text,
            "---\nstatus: open\npaper: 2099_X_y\ntask: t1\n---\n# Wrong value, p. 3!\n\nG is 2.8, not 28.\n"
        );
        assert!(!text.contains('\r'));
        let _ = std::fs::remove_dir_all(&root);
    }

    // test_file_issue_without_task
    #[test]
    fn file_issue_without_task() {
        let root = tmp("notask");
        let no_date = NewIssue { today: None, ..issue("2099_X_y", None, "No task", "body") };
        let p = file(&root, &no_date).unwrap();
        assert!(!std::fs::read_to_string(&p).unwrap().contains("task:"));
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        assert!(p.file_name().unwrap().to_string_lossy().starts_with(&today));
        let empty_task = file(&root, &issue("p", Some(""), "Empty task", "b")).unwrap();
        assert!(!std::fs::read_to_string(&empty_task).unwrap().contains("task:"));
        let _ = std::fs::remove_dir_all(&root);
    }

    // test_file_issue_collisions_get_suffix
    // scenario: issues-and-rulings/Same title gets a numbered name
    #[test]
    fn file_issue_collisions_get_suffix() {
        let root = tmp("collide");
        let names: Vec<String> = (0..3)
            .map(|_| {
                file(&root, &issue("p", Some(""), "Same", "b")).unwrap().file_name().unwrap().to_string_lossy().into()
            })
            .collect();
        assert_eq!(names, ["2026-01-02_same.md", "2026-01-02_same-2.md", "2026-01-02_same-3.md"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    // test_file_issue_rejects_bad_input[-t-b], [p--b], [p-t-  ], [a, b-t-b]
    // scenario: issues-and-rulings/Missing or composite values are refused
    #[test]
    fn file_issue_rejects_bad_input() {
        for (paper, title, body) in [("", "t", "b"), ("p", "", "b"), ("p", "t", "  "), ("a, b", "t", "b")] {
            let root = tmp("bad");
            assert!(file(&root, &issue(paper, None, title, body)).is_err(), "{paper:?} {title:?} {body:?}");
            assert!(!root.join("issues").exists());
            let _ = std::fs::remove_dir_all(&root);
        }
        let root = tmp("badtask");
        assert!(file(&root, &issue("p", Some("a]"), "t", "b")).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    // test_severity_defaults_to_error_and_warning_is_written
    // scenario: issues-and-rulings/Warning is written, error is not
    // scenario: issues-and-rulings/Unknown severity is refused
    #[test]
    fn severity_defaults_to_error_and_warning_is_written() {
        let root = tmp("severity");
        let p = file(&root, &issue("p", None, "Err", "b")).unwrap();
        assert!(!std::fs::read_to_string(&p).unwrap().contains("severity"));
        let warn = NewIssue { severity: "warning", ..issue("p", None, "Warn", "b") };
        let p = file(&root, &warn).unwrap();
        assert!(std::fs::read_to_string(&p).unwrap().contains("severity: warning\n"));
        let bad = NewIssue { severity: "info", ..issue("p", None, "Bad", "b") };
        assert!(file(&root, &bad).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
