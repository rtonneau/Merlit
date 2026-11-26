//! Issue queue: `issues/*.md` (not README.md), the `.lite.md` passage an issue
//! cites, the PDF path in the PDF store, and saving a ruling. Format:
//! issues/README.md. A ruling flips `status: open` to `decided` and appends a
//! `## Decision` section; nothing else in the file changes, and nothing is
//! committed.

use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::Serialize;

use crate::frontmatter::{self, Value};
use crate::papers;

pub const DECISION_HEADING: &str = "## Decision";
/// Characters of text shown when a paper has no page markers.
const START_CHARS: usize = 3000;

#[derive(Debug, Serialize, PartialEq)]
pub struct Issue {
    /// File name without `.md`.
    pub id: String,
    pub status: String,
    pub paper: String,
    pub task: Option<String>,
    /// `error` (the default when the field is absent) or `warning`.
    pub severity: String,
    pub title: String,
    /// Body without the title line and without the `## Decision` section.
    pub body: String,
    /// Text of the `## Decision` section, when there is one.
    pub decision: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct IssueError {
    pub id: String,
    pub error: String,
}

#[derive(Debug, Serialize, Default)]
pub struct IssueList {
    pub issues: Vec<Issue>,
    pub errors: Vec<IssueError>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Context {
    /// Paper folder under `papers/`, when the issue's `paper` resolves.
    pub folder: Option<String>,
    pub lite_file: Option<String>,
    /// The "PDF p. N" the issue cites, if any.
    pub page_cited: Option<u32>,
    /// PDF page to show beside the passage.
    pub page: u32,
    pub passage: String,
    /// False when the issue cites no page or the text has no marker for it;
    /// the passage is then the start of the text and `page` is 1.
    pub passage_found: bool,
}

#[derive(Debug, PartialEq)]
pub enum RulingError {
    NotFound,
    /// The ruling cannot be saved (empty text, issue not open, bad file).
    Invalid(String),
    Io(String),
}

/// A name that is a single plain path component: no separators, no `..`,
/// no drive prefix.
pub fn safe_name(name: &str) -> bool {
    if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\', ':']) {
        return false;
    }
    if name.chars().any(|c| c.is_control()) {
        return false;
    }
    let mut comps = Path::new(name).components();
    matches!(
        (comps.next(), comps.next()),
        (Some(Component::Normal(_)), None)
    )
}

fn split_title(rest: &str) -> (Option<String>, &str) {
    let trimmed = rest.trim_start_matches(['\r', '\n']);
    let first_end = trimmed.find('\n').unwrap_or(trimmed.len());
    let first = trimmed[..first_end].trim_end_matches('\r');
    match first.strip_prefix("# ") {
        Some(t) => (
            Some(t.trim().to_string()),
            trimmed[first_end..].trim_start_matches(['\r', '\n']),
        ),
        None => (None, trimmed),
    }
}

/// Split the body into (text before, text after) the `## Decision` heading.
fn split_decision(body: &str) -> (&str, Option<&str>) {
    let mut offset = 0;
    let mut fenced = false; // a line inside a code fence is not a heading
    for line in body.split_inclusive('\n') {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            fenced = !fenced;
        } else if !fenced && line.trim_end() == DECISION_HEADING {
            return (&body[..offset], Some(&body[offset + line.len()..]));
        }
        offset += line.len();
    }
    (body, None)
}

fn field(fm: &frontmatter::Frontmatter, name: &str) -> Option<String> {
    match fm.get(name) {
        Some(Value::Text(t)) if !t.is_empty() => Some(t.clone()),
        _ => None,
    }
}

pub fn parse_issue(id: &str, doc: &str) -> Result<Issue, String> {
    let (fm, rest) = frontmatter::parse(doc);
    if fm.is_empty() {
        return Err("no frontmatter".into());
    }
    let status = field(&fm, "status").ok_or("missing `status`")?;
    let paper = field(&fm, "paper").ok_or("missing `paper`")?;
    let task = field(&fm, "task");
    let severity = field(&fm, "severity").unwrap_or_else(|| "error".into());
    let (title, rest) = split_title(rest);
    let (body, decision) = split_decision(rest);
    Ok(Issue {
        id: id.to_string(),
        status,
        paper,
        task,
        severity,
        title: title.unwrap_or_else(|| id.to_string()),
        body: body.trim().to_string(),
        decision: decision.map(|d| d.trim().to_string()),
    })
}

fn issue_files(root: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = fs::read_dir(root.join("issues")) else {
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

/// Scan `<root>/issues/*.md`; a file that cannot be parsed goes to `errors`.
pub fn list(root: &Path) -> IssueList {
    let mut out = IssueList::default();
    for (id, path) in issue_files(root) {
        match fs::read(&path) {
            Err(e) => out.errors.push(IssueError {
                id,
                error: e.to_string(),
            }),
            Ok(bytes) => match parse_issue(&id, &String::from_utf8_lossy(&bytes)) {
                Ok(i) => out.issues.push(i),
                Err(error) => out.errors.push(IssueError { id, error }),
            },
        }
    }
    out
}

pub fn get(root: &Path, id: &str) -> Option<Issue> {
    let (_, path) = issue_files(root).into_iter().find(|(i, _)| i == id)?;
    let bytes = fs::read(path).ok()?;
    parse_issue(id, &String::from_utf8_lossy(&bytes)).ok()
}

/// The paper folder an issue's `paper` field names (a folder name or a key).
pub fn resolve_folder(root: &Path, paper: &str) -> Option<String> {
    if safe_name(paper) && root.join("papers").join(paper).is_dir() {
        return Some(paper.to_string());
    }
    papers::scan(root)
        .papers
        .into_iter()
        .find(|p| p.key == paper)
        .map(|p| p.folder)
}

/// The PDF page an issue cites: the first "PDF p. N" or "PDF pp. N, ...".
pub fn cited_page(text: &str) -> Option<u32> {
    let mut from = 0;
    while let Some(i) = text[from..].find("PDF p") {
        let mut rest = &text[from + i + "PDF p".len()..];
        from += i + "PDF p".len();
        if let Some(r) = rest.strip_prefix('p') {
            rest = r;
        }
        let Some(rest) = rest.strip_prefix('.') else {
            continue;
        };
        let digits: String = rest
            .trim_start()
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if let Ok(n) = digits.parse::<u32>() {
            if n > 0 {
                return Some(n);
            }
        }
    }
    None
}

fn marker_page(line: &str) -> Option<u32> {
    line.trim()
        .strip_prefix("<!-- page ")?
        .strip_suffix(" -->")?
        .trim()
        .parse()
        .ok()
}

/// Text of every page section: (page, text from its marker to the next one).
fn sections(lite: &str) -> Vec<(u32, &str)> {
    let mut marks: Vec<(u32, usize, usize)> = vec![]; // page, marker start, text start
    let mut offset = 0;
    for line in lite.split_inclusive('\n') {
        if let Some(p) = marker_page(line) {
            marks.push((p, offset, offset + line.len()));
        }
        offset += line.len();
    }
    (0..marks.len())
        .map(|k| {
            let end = marks.get(k + 1).map_or(lite.len(), |m| m.1);
            (marks[k].0, lite[marks[k].2..end].trim())
        })
        .collect()
}

/// The text from `<!-- page N -->` to the next marker.
pub fn page_text(lite: &str, page: u32) -> Option<String> {
    sections(lite)
        .into_iter()
        .find(|(p, _)| *p == page)
        .map(|(_, t)| t.to_string())
}

/// The start of the text: the first page section, or the first characters
/// when the file has no markers.
pub fn start_text(lite: &str) -> String {
    match sections(lite).first() {
        Some((_, t)) => t.to_string(),
        None => lite.chars().take(START_CHARS).collect(),
    }
}

/// The main `.lite.md` of a paper folder (not the `.si.lite.md`).
pub fn lite_path(root: &Path, folder: &str) -> Option<PathBuf> {
    if !safe_name(folder) {
        return None;
    }
    let dir = root.join("papers").join(folder);
    let mut found: Vec<PathBuf> = fs::read_dir(&dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().map(|n| n.to_string_lossy().into_owned());
            n.is_some_and(|n| n.ends_with(".lite.md") && !n.ends_with(".si.lite.md"))
        })
        .collect();
    found.sort();
    found.into_iter().next()
}

pub fn context(root: &Path, issue: &Issue) -> Context {
    let page_cited = cited_page(&format!("{}\n{}", issue.title, issue.body));
    let folder = resolve_folder(root, &issue.paper);
    let lite_path = folder.as_deref().and_then(|f| lite_path(root, f));
    let lite_file = lite_path
        .as_ref()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned());
    let lite = lite_path
        .as_ref()
        .and_then(|p| fs::read(p).ok())
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    let cited = page_cited.and_then(|p| page_text(&lite, p).map(|t| (p, t)));
    let (page, passage, passage_found) = match cited {
        Some((p, t)) => (p, t, true),
        None => (1, start_text(&lite), false),
    };
    Context {
        folder,
        lite_file,
        page_cited,
        page,
        passage,
        passage_found,
    }
}

/// Path of a paper's PDF in the PDF store:
/// `<pdf_root>/papers/<folder>/not_to_use/<stem>.pdf`. `folder` must be a
/// plain name of an existing `papers/` folder, so the path cannot leave the
/// store. Err is (HTTP status, message).
#[cfg(test)]
pub fn pdf_path(root: &Path, pdf_root: &Path, folder: &str) -> Result<PathBuf, (u16, String)> {
    pdf_path_of(root, pdf_root, folder, false)
}

/// The main PDF (as `pdf_path`), or with `si` the supplement `not_to_use/<folder>.si.pdf`.
pub fn pdf_path_of(root: &Path, pdf_root: &Path, folder: &str, si: bool) -> Result<PathBuf, (u16, String)> {
    if !safe_name(folder) {
        return Err((400, format!("bad paper folder name: {folder:?}")));
    }
    if !root.join("papers").join(folder).is_dir() {
        return Err((404, format!("no such paper folder: {folder}")));
    }
    let stem = lite_path(root, folder)
        .and_then(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().trim_end_matches(".lite.md").to_string())
        })
        .unwrap_or_else(|| folder.to_string());
    let stem = if si { format!("{folder}.si") } else { stem };
    let path = pdf_root
        .join("papers")
        .join(folder)
        .join("not_to_use")
        .join(format!("{stem}.pdf"));
    if !path.is_file() {
        return Err((
            404,
            format!(
                "PDF not found in the PDF store: papers/{folder}/not_to_use/{stem}.pdf"
            ),
        ));
    }
    // Belt and braces: a symlink must not lead outside the store.
    match (crate::canonicalize(&path), crate::canonicalize(pdf_root)) {
        (Ok(p), Ok(r)) if p.starts_with(&r) => Ok(path),
        _ => Err((403, "PDF path leaves the PDF store".into())),
    }
}

/// The issue text after a ruling: `status: open` becomes `decided` and a
/// `## Decision` section is appended; every other byte is unchanged.
pub fn apply_ruling(doc: &str, ruling: &str, today: &str) -> Result<String, String> {
    let ruling = ruling.trim();
    if ruling.is_empty() {
        return Err("the ruling is empty".into());
    }
    if ruling.lines().any(|l| l.trim_end() == DECISION_HEADING) {
        return Err(format!("the ruling must not contain a `{DECISION_HEADING}` line"));
    }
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
    let (_, path) = issue_files(root)
        .into_iter()
        .find(|(i, _)| i == id)
        .ok_or(RulingError::NotFound)?;
    let bytes = fs::read(&path).map_err(|e| RulingError::Io(e.to_string()))?;
    let doc = String::from_utf8(bytes)
        .map_err(|_| RulingError::Invalid("the issue file is not UTF-8".into()))?;
    let new = apply_ruling(&doc, ruling, today).map_err(RulingError::Invalid)?;
    let tmp = path.with_file_name(format!(".{id}.md.tmp"));
    fs::write(&tmp, new.as_bytes()).map_err(|e| RulingError::Io(e.to_string()))?;
    if let Err(e) = fs::rename(&tmp, &path) {
        let _ = fs::remove_file(&tmp);
        return Err(RulingError::Io(e.to_string()));
    }
    get(root, id).ok_or_else(|| RulingError::Io("cannot re-read the issue".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPEN: &str = "---\nstatus: open\npaper: 2099_T_p\ntask: t1\n---\n# Short title\n\nSee PDF p. 2, Table 3.\n";

    fn repo_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
    }

    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn parses_issue() {
        let i = parse_issue("2026-01-01_x", OPEN).unwrap();
        assert_eq!(i.status, "open");
        assert_eq!(i.paper, "2099_T_p");
        assert_eq!(i.task.as_deref(), Some("t1"));
        assert_eq!(i.title, "Short title");
        assert_eq!(i.body, "See PDF p. 2, Table 3.");
        assert_eq!(i.decision, None);
        assert!(parse_issue("x", "no frontmatter").is_err());
        assert!(parse_issue("x", "---\npaper: a\n---\n# T\n").unwrap_err().contains("status"));
    }

    #[test]
    fn task_is_optional_and_decision_is_split() {
        let doc = "---\nstatus: decided\npaper: p\n---\n# T\n\nBody.\n\n## Decision\n\n**Ruling (user, 2026-01-02):** ok\n";
        let i = parse_issue("x", doc).unwrap();
        assert_eq!(i.task, None);
        assert_eq!(i.body, "Body.");
        assert_eq!(i.decision.as_deref(), Some("**Ruling (user, 2026-01-02):** ok"));
    }

    #[test]
    fn decision_heading_in_code_fence_is_not_a_section() {
        let doc = "---\nstatus: open\npaper: p\n---\n# T\n\n```\n## Decision\n```\n";
        let i = parse_issue("x", doc).unwrap();
        assert_eq!(i.decision, None);
        assert!(i.body.contains("## Decision"));
    }

    #[test]
    fn lists_real_issues_without_readme() {
        let root = repo_root();
        let n = fs::read_dir(root.join("issues"))
            .unwrap()
            .flatten()
            .filter(|e| {
                let n = e.file_name().to_string_lossy().to_lowercase();
                n.ends_with(".md") && n != "readme.md"
            })
            .count();
        let l = list(&root);
        assert_eq!(l.issues.len() + l.errors.len(), n);
        assert!(l.errors.is_empty(), "{:?}", l.errors);
        assert!(l.issues.iter().all(|i| !i.title.is_empty() && !i.body.is_empty()));
    }

    #[test]
    fn cited_pages() {
        assert_eq!(cited_page("see PDF p. 7, Table 3"), Some(7));
        assert_eq!(cited_page("(PDF pp. 3, 71)"), Some(3));
        assert_eq!(cited_page("x PDF p.28 y"), Some(28));
        assert_eq!(cited_page("SI p. 5 only"), None);
        assert_eq!(cited_page("PDF p. none, later PDF p. 9"), Some(9));
        assert_eq!(cited_page("nothing"), None);
    }

    #[test]
    fn page_passages() {
        let lite = "<!-- page 1 -->\n\n# Title\n\n<!-- page 2 -->\n\nSecond.\nMore.\n\n<!-- page 4 -->\n\nFourth.\n";
        assert_eq!(page_text(lite, 2).as_deref(), Some("Second.\nMore."));
        assert_eq!(page_text(lite, 4).as_deref(), Some("Fourth."));
        assert_eq!(page_text(lite, 3), None);
        assert_eq!(start_text(lite), "# Title");
        assert_eq!(start_text("no markers here"), "no markers here");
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
    fn context_finds_cited_page_or_falls_back() {
        let root = base("iss-ctx");
        let mut i = parse_issue("x", OPEN).unwrap();
        let c = context(&root, &i);
        assert_eq!((c.page, c.passage.as_str(), c.passage_found), (2, "Second.", true));
        assert_eq!(c.folder.as_deref(), Some("2099_T_p"));
        assert_eq!(c.lite_file.as_deref(), Some("2099_T_p.lite.md"));
        // paper given as a key
        i.paper = "T_2099".into();
        assert_eq!(context(&root, &i).folder.as_deref(), Some("2099_T_p"));
        // cited page without a marker
        i.body = "PDF p. 9".into();
        let c = context(&root, &i);
        assert_eq!((c.page, c.passage.as_str(), c.passage_found), (1, "First.", false));
        assert_eq!(c.page_cited, Some(9));
        // no page cited
        i.body = "nothing".into();
        let c = context(&root, &i);
        assert_eq!((c.page, c.page_cited, c.passage_found), (1, None, false));
        // unknown paper
        i.paper = "nope".into();
        let c = context(&root, &i);
        assert_eq!((c.folder, c.page, c.passage.as_str()), (None, 1, ""));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn safe_names() {
        assert!(safe_name("2020_Gao_Kinetic"));
        for bad in ["", "..", ".", "a/b", "a\\b", "../x", "C:x", ".hidden", "a\0b"] {
            assert!(!safe_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn pdf_path_is_safe_and_explicit() {
        let root = base("iss-pdf");
        let store = tmp("iss-store");
        let dir = store.join("papers/2099_T_p/not_to_use");
        fs::create_dir_all(&dir).unwrap();
        // missing file
        assert_eq!(pdf_path(&root, &store, "2099_T_p").unwrap_err().0, 404);
        fs::write(dir.join("2099_T_p.pdf"), b"%PDF-1.4").unwrap();
        assert_eq!(pdf_path(&root, &store, "2099_T_p").unwrap(), dir.join("2099_T_p.pdf"));
        // traversal and unknown folders
        for bad in ["..", "../x", "..\\x", "a/b", "C:evil"] {
            assert_eq!(pdf_path(&root, &store, bad).unwrap_err().0, 400, "{bad}");
        }
        assert_eq!(pdf_path(&root, &store, "other").unwrap_err().0, 404);
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&store);
    }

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

    #[test]
    fn ruling_keeps_crlf_missing_final_newline_and_comment() {
        let doc = "---\r\nstatus: open  # waiting\r\npaper: p\r\n---\r\n# T\r\n\r\nbody";
        let out = apply_ruling(doc, "line one\nline two", "2026-11-24").unwrap();
        assert!(out.starts_with("---\r\nstatus: decided  # waiting\r\npaper: p\r\n---\r\n# T\r\n\r\nbody\r\n\r\n## Decision\r\n\r\n"));
        assert!(out.ends_with("line one\r\nline two\r\n"));
        assert!(!out.replace("\r\n", "").contains('\n'));
    }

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
}
