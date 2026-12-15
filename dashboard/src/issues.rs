//! Issue queue, server side: the PDF path of a paper, and saving a ruling. The issues, the
//! passage an issue cites and the task made for it are read by the core
//! (`merlit_core::issues`) through a `DiskSource`. Format: issues/README.md. A ruling flips
//! `status: open` to `decided` and appends a `## Decision` section; Mark done flips `decided` to
//! `done`; nothing else in the file changes, and nothing is committed.

use std::fs;
use std::path::{Path, PathBuf};

use merlit_core::frontmatter::{self, Value};
use merlit_core::issues::{self as core_issues, split_decision, DECISION_HEADING};

use crate::source::DiskSource;

// The core's, re-exported for the server modules that check names and read issues.
pub use merlit_core::issues::{parse_issue, safe_name, Issue};

#[derive(Debug, PartialEq)]
pub enum RulingError {
    NotFound,
    /// The ruling cannot be saved (empty text, issue not open, bad file).
    Invalid(String),
    Io(String),
}

/// The file of the issue `id` (`issues/<id>.md`, as the core lists it), as `decide` and `mark_done`
/// find it.
pub fn issue_path(root: &Path, id: &str) -> Option<PathBuf> {
    let src = DiskSource::new(root);
    core_issues::issue_file(&src, id).map(|rel| src.path(&rel))
}

/// Path of a paper's PDF: `<root>/papers/<folder>/not_to_use/<stem>.pdf`. `folder` must be a
/// plain name of an existing `papers/` folder, so the path cannot leave
/// the Data root. Err is (HTTP status, message).
#[cfg(test)]
pub fn pdf_path(root: &Path, folder: &str) -> Result<PathBuf, (u16, String)> {
    pdf_path_of(root, folder, false)
}

/// The main PDF (as `pdf_path`), or with `si` the supplement `not_to_use/<folder>.si.pdf`.
pub fn pdf_path_of(root: &Path, folder: &str, si: bool) -> Result<PathBuf, (u16, String)> {
    if !safe_name(folder) {
        return Err((400, format!("bad paper folder name: {folder:?}")));
    }
    if !root.join("papers").join(folder).is_dir() {
        return Err((404, format!("no such paper folder: {folder}")));
    }
    let stem = merlit_core::papers::lite_path(&DiskSource::new(root), folder)
        .map(|p| p.rsplit('/').next().unwrap_or_default().trim_end_matches(".lite.md").to_string())
        .unwrap_or_else(|| folder.to_string());
    let stem = if si { format!("{folder}.si") } else { stem };
    let path = root
        .join("papers")
        .join(folder)
        .join("not_to_use")
        .join(format!("{stem}.pdf"));
    if !path.is_file() {
        return Err((
            404,
            format!(
                "PDF not found: papers/{folder}/not_to_use/{stem}.pdf"
            ),
        ));
    }
    // Belt and braces: a symlink must not lead outside the Data root.
    match (crate::canonicalize(&path), crate::canonicalize(root)) {
        (Ok(p), Ok(r)) if p.starts_with(&r) => Ok(path),
        _ => Err((403, "PDF path leaves the Data root".into())),
    }
}

/// Can `ruling` be the text of a ruling: not empty, and with no `## Decision` line?
pub fn check_ruling(ruling: &str) -> Result<(), String> {
    let ruling = ruling.trim();
    if ruling.is_empty() {
        return Err("the ruling is empty".into());
    }
    if ruling.lines().any(|l| l.trim_end() == DECISION_HEADING) {
        return Err(format!("the ruling must not contain a `{DECISION_HEADING}` line"));
    }
    Ok(())
}

/// The issue text after a ruling: `status: open` becomes `decided` and a
/// `## Decision` section is appended; every other byte is unchanged.
pub fn apply_ruling(doc: &str, ruling: &str, today: &str) -> Result<String, String> {
    check_ruling(ruling)?;
    let ruling = ruling.trim();
    let (fm, rest) = frontmatter::parse(doc);
    if fm.is_empty() {
        return Err("the issue has no frontmatter".into());
    }
    match fm.get("status") {
        Some(Value::Text(s)) if s == "open" => {}
        Some(Value::Text(s)) => return Err(format!("the issue is `{s}`, not `open`")),
        _ => return Err("the issue has no `status`".into()),
    }
    if split_decision(rest).1.is_some() {
        return Err(format!("the issue already has a `{DECISION_HEADING}` section"));
    }
    // Rewrite the status line inside the frontmatter block only.
    let crlf = doc.contains("\r\n");
    let nl = if crlf { "\r\n" } else { "\n" };
    let mut out = String::with_capacity(doc.len() + ruling.len() + 64);
    let mut in_fm = false;
    let mut done = false;
    let mut first = true;
    for line in doc.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\r', '\n']);
        let bare_nobom = bare.strip_prefix('\u{feff}').unwrap_or(bare);
        if first {
            first = false;
            in_fm = bare_nobom == "---";
        } else if in_fm && bare.trim_end() == "---" {
            in_fm = false;
        }
        if in_fm && !done {
            if let Some((k, v)) = bare.split_once(':') {
                if k.trim() == "status" && v.trim().starts_with("open") {
                    let idx = bare.find("open").expect("open is in the line");
                    out.push_str(&bare[..idx]);
                    out.push_str("decided");
                    out.push_str(&line[idx + 4..]);
                    done = true;
                    continue;
                }
            }
        }
        out.push_str(line);
    }
    if !done {
        return Err("could not find the `status: open` line".into());
    }
    if !out.ends_with('\n') {
        out.push_str(nl);
    }
    let text = ruling.replace("\r\n", "\n").replace('\n', nl);
    out.push_str(nl);
    out.push_str(DECISION_HEADING);
    out.push_str(nl);
    out.push_str(nl);
    out.push_str(&format!("**Ruling (user, {today}):** {text}"));
    out.push_str(nl);
    Ok(out)
}

/// Save a ruling on an `open` issue (temp file, then rename). Returns the
/// updated issue.
pub fn decide(root: &Path, id: &str, ruling: &str, today: &str) -> Result<Issue, RulingError> {
    let path = issue_path(root, id).ok_or(RulingError::NotFound)?;
    let bytes = fs::read(&path).map_err(|e| RulingError::Io(e.to_string()))?;
    let doc = String::from_utf8(bytes)
        .map_err(|_| RulingError::Invalid("the issue file is not UTF-8".into()))?;
    let new = apply_ruling(&doc, ruling, today).map_err(RulingError::Invalid)?;
    write_issue(&path, id, &new).map_err(RulingError::Io)?;
    core_issues::get(&DiskSource::new(root), id).ok_or_else(|| RulingError::Io("cannot re-read the issue".into()))
}

/// Temp file, then rename: a reader never sees half a file.
fn write_issue(path: &Path, id: &str, text: &str) -> Result<(), String> {
    let tmp = path.with_file_name(format!(".{id}.md.tmp"));
    fs::write(&tmp, text.as_bytes()).map_err(|e| e.to_string())?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    Ok(())
}

#[derive(Debug, PartialEq)]
pub enum DoneError {
    NotFound,
    /// The issue is not `decided` (it is open, done, ...): 409.
    Conflict(String),
    Io(String),
}

/// The issue text with its frontmatter `status: decided` line set to `done`; every other byte
/// (line endings, a trailing comment, the body) is unchanged. Err when the issue is not `decided`.
pub fn apply_done(doc: &str) -> Result<String, String> {
    let (fm, _) = frontmatter::parse(doc);
    if fm.is_empty() {
        return Err("the issue has no frontmatter".into());
    }
    match fm.get("status") {
        Some(Value::Text(s)) if s == "decided" => {}
        Some(Value::Text(s)) => return Err(format!("the issue is `{s}`, not `decided`")),
        _ => return Err("the issue has no `status`".into()),
    }
    let mut out = String::with_capacity(doc.len());
    let mut in_fm = false;
    let mut done = false;
    let mut first = true;
    for line in doc.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\r', '\n']);
        let bare_nobom = bare.strip_prefix('\u{feff}').unwrap_or(bare);
        if first {
            first = false;
            in_fm = bare_nobom == "---";
        } else if in_fm && bare.trim_end() == "---" {
            in_fm = false;
        }
        if in_fm && !done {
            if let Some((k, v)) = bare.split_once(':') {
                if k.trim() == "status" && v.trim().starts_with("decided") {
                    let idx = bare.find("decided").expect("decided is in the line");
                    out.push_str(&bare[..idx]);
                    out.push_str("done");
                    out.push_str(&line[idx + "decided".len()..]);
                    done = true;
                    continue;
                }
            }
        }
        out.push_str(line);
    }
    if done {
        Ok(out)
    } else {
        Err("could not find the `status: decided` line".into())
    }
}

/// Mark a `decided` issue `done` (temp file, then rename). Nothing is committed. Returns the
/// updated issue.
pub fn mark_done(root: &Path, id: &str) -> Result<Issue, DoneError> {
    let path = issue_path(root, id).ok_or(DoneError::NotFound)?;
    let bytes = fs::read(&path).map_err(|e| DoneError::Io(e.to_string()))?;
    let doc = String::from_utf8(bytes).map_err(|_| DoneError::Conflict("the issue file is not UTF-8".into()))?;
    let new = apply_done(&doc).map_err(DoneError::Conflict)?;
    write_issue(&path, id, &new).map_err(DoneError::Io)?;
    core_issues::get(&DiskSource::new(root), id).ok_or_else(|| DoneError::Io("cannot re-read the issue".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPEN: &str = "---\nstatus: open\npaper: 2099_T_p\ntask: t1\n---\n# Short title\n\nSee PDF p. 2, Table 3.\n";

    fn fixture_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("tests/fixture")
    }

    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    // scenario: issues-and-rulings/README and other files are not issues
    #[test]
    fn lists_fixture_issues_without_readme() {
        let root = fixture_root();
        let n = fs::read_dir(root.join("issues"))
            .unwrap()
            .flatten()
            .filter(|e| {
                let n = e.file_name().to_string_lossy().to_lowercase();
                n.ends_with(".md") && n != "readme.md"
            })
            .count();
        let l = core_issues::list(&DiskSource::new(&root));
        assert_eq!(l.issues.len() + l.errors.len(), n);
        assert!(l.errors.is_empty(), "{:?}", l.errors);
        assert!(l.issues.iter().all(|i| !i.title.is_empty() && !i.body.is_empty()));
    }

    fn base(name: &str) -> PathBuf {
        let root = tmp(name);
        let p = root.join("papers/2099_T_p");
        fs::create_dir_all(&p).unwrap();
        fs::write(p.join("card.md"), "---\nkey: T_2099\ntitle: T\ntags: [flash]\n---\n").unwrap();
        fs::write(
            p.join("2099_T_p.lite.md"),
            "<!-- page 1 -->\n\nFirst.\n\n<!-- page 2 -->\n\nSecond.\n",
        )
        .unwrap();
        fs::write(p.join("2099_T_p.si.lite.md"), "<!-- page 1 -->\n\nSI.\n").unwrap();
        root
    }

    #[test]
    fn pdf_path_is_safe_and_explicit() {
        let root = base("iss-pdf");
        let dir = root.join("papers/2099_T_p/not_to_use");
        fs::create_dir_all(&dir).unwrap();
        // missing file
        assert_eq!(pdf_path(&root, "2099_T_p").unwrap_err().0, 404);
        fs::write(dir.join("2099_T_p.pdf"), b"%PDF-1.4").unwrap();
        assert_eq!(pdf_path(&root, "2099_T_p").unwrap(), dir.join("2099_T_p.pdf"));
        // traversal and unknown folders
        for bad in ["..", "../x", "..\\x", "a/b", "C:evil"] {
            assert_eq!(pdf_path(&root, bad).unwrap_err().0, 400, "{bad}");
        }
        assert_eq!(pdf_path(&root, "other").unwrap_err().0, 404);
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: issues-and-rulings/Ruling changes only the status and appends
    // scenario: issues-and-rulings/Saved ruling reads back as decided
    #[test]
    fn ruling_changes_only_status_and_appends() {
        let out = apply_ruling(OPEN, "  Fixed in the card.\n", "2026-11-24").unwrap();
        let expected = OPEN.replacen("status: open", "status: decided", 1)
            + "\n## Decision\n\n**Ruling (user, 2026-11-24):** Fixed in the card.\n";
        assert_eq!(out, expected);
        // the saved file parses back
        let i = parse_issue("x", &out).unwrap();
        assert_eq!(i.status, "decided");
        assert_eq!(i.decision.as_deref(), Some("**Ruling (user, 2026-11-24):** Fixed in the card."));
    }

    // scenario: issues-and-rulings/Line endings and comments are kept
    #[test]
    fn ruling_keeps_crlf_missing_final_newline_and_comment() {
        let doc = "---\r\nstatus: open  # waiting\r\npaper: p\r\n---\r\n# T\r\n\r\nbody";
        let out = apply_ruling(doc, "line one\nline two", "2026-11-24").unwrap();
        assert!(out.starts_with("---\r\nstatus: decided  # waiting\r\npaper: p\r\n---\r\n# T\r\n\r\nbody\r\n\r\n## Decision\r\n\r\n"));
        assert!(out.ends_with("line one\r\nline two\r\n"));
        assert!(!out.replace("\r\n", "").contains('\n'));
    }

    // scenario: issues-and-rulings/Bad ruling is refused
    // scenario: issues-and-rulings/Issue that is not open is refused
    #[test]
    fn ruling_refused_when_not_open_or_bad() {
        let decided = OPEN.replace("open", "decided");
        assert!(apply_ruling(&decided, "x", "d").unwrap_err().contains("not `open`"));
        assert!(apply_ruling(OPEN, "  \n", "d").unwrap_err().contains("empty"));
        assert!(apply_ruling(OPEN, "a\n## Decision\nb", "d").is_err());
        assert!(apply_ruling("no frontmatter", "x", "d").is_err());
        let with = format!("{OPEN}\n## Decision\n\nx\n");
        assert!(apply_ruling(&with, "y", "d").unwrap_err().contains("already"));
    }

    // scenario: issues-and-rulings/Ruling is saved once without leftovers
    // scenario: issues-and-rulings/Unknown issue is not found
    #[test]
    fn decide_writes_file_atomically_and_only_once() {
        let root = tmp("iss-decide");
        let dir = root.join("issues");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("2026-01-01_x.md"), OPEN).unwrap();
        fs::write(dir.join("README.md"), "# Issues\n").unwrap();
        let i = decide(&root, "2026-01-01_x", "Done.", "2026-11-24").unwrap();
        assert_eq!(i.status, "decided");
        assert!(i.decision.unwrap().contains("Done."));
        let on_disk = fs::read_to_string(dir.join("2026-01-01_x.md")).unwrap();
        assert!(on_disk.starts_with(&OPEN.replacen("open", "decided", 1)));
        // no temp file left
        let names: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(names.len(), 2, "{names:?}");
        // second ruling refused, file unchanged
        assert!(matches!(
            decide(&root, "2026-01-01_x", "Again.", "2026-11-25"),
            Err(RulingError::Invalid(_))
        ));
        assert_eq!(fs::read_to_string(dir.join("2026-01-01_x.md")).unwrap(), on_disk);
        // unknown id, README, traversal
        for id in ["nope", "README", "../README", ""] {
            assert_eq!(decide(&root, id, "x", "d").unwrap_err(), RulingError::NotFound, "{id}");
        }
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: issues-and-rulings/Only the status line changes
    #[test]
    fn done_changes_only_the_status_line() {
        let doc = "---\r\nstatus: decided  # reviewed\r\npaper: p\r\n---\r\n# T\r\n\r\nstatus: decided\r\n\r\n## Decision\r\n\r\nok";
        assert_eq!(apply_done(doc).unwrap(), doc.replacen("status: decided", "status: done", 1));
        let bom = "\u{feff}---\npaper: p\nstatus: decided\n---\n# T\n";
        assert_eq!(apply_done(bom).unwrap(), bom.replace("decided", "done"));
        assert!(apply_done(OPEN).unwrap_err().contains("not `decided`"));
        assert!(apply_done(&OPEN.replace("open", "done")).unwrap_err().contains("not `decided`"));
        assert!(apply_done("no frontmatter").is_err());
    }

    // scenario: issues-and-rulings/Only a decided issue is marked
    #[test]
    fn mark_done_writes_only_a_decided_issue() {
        let root = tmp("iss-done");
        let dir = root.join("issues");
        fs::create_dir_all(&dir).unwrap();
        let decided = OPEN.replacen("open", "decided", 1) + "\n## Decision\n\nok\n";
        fs::write(dir.join("a.md"), &decided).unwrap();
        fs::write(dir.join("b.md"), OPEN).unwrap();
        let i = mark_done(&root, "a").unwrap();
        assert_eq!(i.status, "done");
        assert_eq!(fs::read_to_string(dir.join("a.md")).unwrap(), decided.replacen("decided", "done", 1));
        assert!(matches!(mark_done(&root, "a"), Err(DoneError::Conflict(_))));
        assert!(matches!(mark_done(&root, "b"), Err(DoneError::Conflict(_))));
        assert_eq!(fs::read_to_string(dir.join("b.md")).unwrap(), OPEN);
        for id in ["nope", "README", "../a", ""] {
            assert_eq!(mark_done(&root, id).unwrap_err(), DoneError::NotFound, "{id}");
        }
        let names: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(names.len(), 2, "{names:?}");
        let _ = fs::remove_dir_all(&root);
    }

}
