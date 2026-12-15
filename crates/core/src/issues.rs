//! Issue queue, read side: `issues/*.md` (not README.md), the `.lite.md` passage an issue
//! cites, and the task the generator made for each issue (`tasks/issue-<slug>-<hash>.md`).
//! Format: issues/README.md. Saving a ruling and Mark done are the server's (they call
//! [`parse_issue`] and [`split_decision`]).
//!
//! Entry points: [`list`], [`get`] and [`context`]; [`issue_file`] finds an issue's file.

use std::path::{Component, Path};

use serde::Serialize;

use crate::frontmatter::{self, Value};
use crate::papers;
use crate::source::{join, FileSource};

pub const DECISION_HEADING: &str = "## Decision";
/// Characters of text shown when a paper has no page markers.
const START_CHARS: usize = 3000;

#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[derive(Debug, Serialize, PartialEq)]
pub struct Issue {
    /// File name without `.md`.
    pub id: String,
    pub status: String,
    pub paper: String,
    /// The `task:` frontmatter line: the task that raised the issue.
    pub raised_by: Option<String>,
    /// The task `merlit tasks generate` made for this issue (by its name), when its file exists.
    /// Filled by `list` and `get`; `parse_issue` leaves it None.
    pub task: Option<IssueTask>,
    /// `error` (the default when the field is absent) or `warning`.
    pub severity: String,
    pub title: String,
    /// Body without the title line and without the `## Decision` section.
    pub body: String,
    /// Text of the `## Decision` section, when there is one.
    pub decision: Option<String>,
}

#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[derive(Debug, Serialize, PartialEq)]
pub struct IssueTask {
    pub name: String,
    /// `status` of the task file (empty when missing).
    pub status: String,
}

#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[derive(Debug, Serialize, PartialEq)]
pub struct IssueError {
    pub id: String,
    pub error: String,
}

#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[derive(Debug, Serialize, Default)]
pub struct IssueList {
    pub issues: Vec<Issue>,
    pub errors: Vec<IssueError>,
}

#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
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
pub fn split_decision(body: &str) -> (&str, Option<&str>) {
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
    let raised_by = field(&fm, "task");
    let severity = field(&fm, "severity").unwrap_or_else(|| "error".into());
    let (title, rest) = split_title(rest);
    let (body, decision) = split_decision(rest);
    Ok(Issue {
        id: id.to_string(),
        status,
        paper,
        raised_by,
        task: None,
        severity,
        title: title.unwrap_or_else(|| id.to_string()),
        body: body.trim().to_string(),
        decision: decision.map(|d| d.trim().to_string()),
    })
}

/// `(id, path)` of every issue file of `issues/` (not README.md), sorted.
fn issue_files(src: &dyn FileSource) -> Vec<(String, String)> {
    let Ok(entries) = src.list_dir("issues") else {
        return vec![];
    };
    let mut v: Vec<(String, String)> = entries
        .into_iter()
        .filter_map(|name| {
            let id = name.strip_suffix(".md")?.to_string();
            let path = join("issues", &name);
            (name.to_lowercase() != "readme.md" && src.is_file(&path)).then_some((id, path))
        })
        .collect();
    v.sort();
    v
}

/// Scan `issues/*.md`; a file that cannot be parsed goes to `errors`.
pub fn list(src: &dyn FileSource) -> IssueList {
    let mut out = IssueList::default();
    for (id, path) in issue_files(src) {
        match src.read_text(&path) {
            Err(e) => out.errors.push(IssueError {
                id,
                error: e.to_string(),
            }),
            Ok(doc) => match parse_issue(&id, &doc) {
                Ok(mut i) => {
                    i.task = generated_task(src, &i.id);
                    out.issues.push(i)
                }
                Err(error) => out.errors.push(IssueError { id, error }),
            },
        }
    }
    out
}

pub fn get(src: &dyn FileSource, id: &str) -> Option<Issue> {
    let path = issue_file(src, id)?;
    let doc = src.read_text(&path).ok()?;
    let mut issue = parse_issue(id, &doc).ok()?;
    issue.task = generated_task(src, id);
    Some(issue)
}

/// Is `id` an issue file of `issues/` (not README.md)?
pub fn exists(src: &dyn FileSource, id: &str) -> bool {
    issue_files(src).iter().any(|(i, _)| i == id)
}

/// The file of the issue `id` (`issues/<id>.md`, as listed), when it is one.
pub fn issue_file(src: &dyn FileSource, id: &str) -> Option<String> {
    issue_files(src).into_iter().find(|(i, _)| i == id).map(|(_, p)| p)
}

// ---- The task made for an issue ---------------------------------------------

/// The slug of an issue title (what `merlit issue file` names the file by, and the former Python `slugify`): lower case, runs of anything but `a-z0-9`
/// become one `-`, cut to 60 characters, no `-` at either end; `issue` when nothing is left.
pub fn slugify(title: &str) -> String {
    let mut slug = String::new();
    for c in title.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug: String = slug.trim_matches('-').chars().take(60).collect();
    let slug = slug.trim_matches('-');
    if slug.is_empty() { "issue".into() } else { slug.to_string() }
}

/// SHA-1 of `data` as 40 hex digits (the task name's hash is `hashlib.sha1`).
pub(crate) fn sha1_hex(data: &[u8]) -> String {
    let mut h: [u32; 5] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&(data.len() as u64 * 8).to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 80];
        for (i, word) in chunk.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

/// `short_hash(name)` of `merlit tasks` (formerly tools/base/tasks.py) for one part: the first 6 hex digits of its SHA-1.
pub(crate) fn short_hash(name: &str) -> String {
    sha1_hex(name.as_bytes())[..6].to_string()
}

/// The name `merlit tasks generate` gives the task of an issue (`issue_task_name`):
/// `issue-<slugify(stem)>-<short_hash(file name)>`; `id` is the file name without `.md`.
pub fn issue_task_name(id: &str) -> String {
    format!("issue-{}-{}", slugify(id), short_hash(&format!("{id}.md")))
}

/// The task generated for issue `id`, when its file exists; its status is the `status:` of the
/// task file's frontmatter (empty when it has none, as the server's `tasks::parse_task` reads it).
fn generated_task(src: &dyn FileSource, id: &str) -> Option<IssueTask> {
    let name = issue_task_name(id);
    let doc = src.read_text(&format!("tasks/{name}.md")).ok()?;
    let (fm, _) = frontmatter::parse(&doc);
    let status = match fm.get("status") {
        Some(Value::Text(t)) => t.clone(),
        _ => String::new(),
    };
    Some(IssueTask { name, status })
}

/// The paper folder an issue's `paper` field names (a folder name or a key).
pub(crate) fn resolve_folder(src: &dyn FileSource, paper: &str) -> Option<String> {
    if safe_name(paper) && src.is_dir(&join("papers", paper)) {
        return Some(paper.to_string());
    }
    papers::scan(src)
        .papers
        .into_iter()
        .find(|p| p.key == paper)
        .map(|p| p.folder)
}

/// The PDF page an issue cites: the first "PDF p. N" or "PDF pp. N, ...".
pub(crate) fn cited_page(text: &str) -> Option<u32> {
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
pub(crate) fn page_text(lite: &str, page: u32) -> Option<String> {
    sections(lite)
        .into_iter()
        .find(|(p, _)| *p == page)
        .map(|(_, t)| t.to_string())
}

/// The start of the text: the first page section, or the first characters
/// when the file has no markers.
pub(crate) fn start_text(lite: &str) -> String {
    match sections(lite).first() {
        Some((_, t)) => t.to_string(),
        None => lite.chars().take(START_CHARS).collect(),
    }
}

/// The paper folder an issue names, its main text and the passage the issue cites (or the
/// start of the text).
pub fn context(src: &dyn FileSource, issue: &Issue) -> Context {
    let page_cited = cited_page(&format!("{}\n{}", issue.title, issue.body));
    let folder = resolve_folder(src, &issue.paper);
    let lite_path = folder.as_deref().and_then(|f| papers::lite_path(src, f));
    let lite_file = lite_path.as_deref().map(|p| crate::source::file_name(p).to_string());
    let lite = lite_path
        .as_deref()
        .and_then(|p| src.read_text(p).ok())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemSource;

    const OPEN: &str = "---\nstatus: open\npaper: 2099_T_p\ntask: t1\n---\n# Short title\n\nSee PDF p. 2, Table 3.\n";

    // scenario: issues-and-rulings/Fields are read
    // scenario: issues-and-rulings/Unreadable issue is reported
    #[test]
    fn parses_issue() {
        let i = parse_issue("2026-01-01_x", OPEN).unwrap();
        assert_eq!(i.status, "open");
        assert_eq!(i.paper, "2099_T_p");
        assert_eq!(i.raised_by.as_deref(), Some("t1"));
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
        assert_eq!(i.raised_by, None);
        assert_eq!(i.body, "Body.");
        assert_eq!(i.decision.as_deref(), Some("**Ruling (user, 2026-01-02):** ok"));
    }

    // scenario: issues-and-rulings/Decision heading in a code fence is not a section
    #[test]
    fn decision_heading_in_code_fence_is_not_a_section() {
        let doc = "---\nstatus: open\npaper: p\n---\n# T\n\n```\n## Decision\n```\n";
        let i = parse_issue("x", doc).unwrap();
        assert_eq!(i.decision, None);
        assert!(i.body.contains("## Decision"));
    }

    // scenario: issues-and-rulings/Only PDF pages are cited
    #[test]
    fn cited_pages() {
        assert_eq!(cited_page("see PDF p. 7, Table 3"), Some(7));
        assert_eq!(cited_page("(PDF pp. 3, 71)"), Some(3));
        assert_eq!(cited_page("x PDF p.28 y"), Some(28));
        assert_eq!(cited_page("SI p. 5 only"), None);
        assert_eq!(cited_page("PDF p. none, later PDF p. 9"), Some(9));
        assert_eq!(cited_page("nothing"), None);
        assert_eq!(cited_page("PDF p. 0 then PDF p.2"), Some(2));
    }

    // scenario: issues-and-rulings/Page text lies between markers
    #[test]
    fn page_passages() {
        let lite = "<!-- page 1 -->\n\n# Title\n\n<!-- page 2 -->\n\nSecond.\nMore.\n\n<!-- page 4 -->\n\nFourth.\n";
        assert_eq!(page_text(lite, 2).as_deref(), Some("Second.\nMore."));
        assert_eq!(page_text(lite, 4).as_deref(), Some("Fourth."));
        assert_eq!(page_text(lite, 3), None);
        assert_eq!(start_text(lite), "# Title");
        assert_eq!(start_text("no markers here"), "no markers here");
    }

    fn base() -> MemSource {
        [
            ("papers/2099_T_p/card.md", "---\nkey: T_2099\ntitle: T\ntags: [flash]\n---\n"),
            ("papers/2099_T_p/2099_T_p.lite.md", "<!-- page 1 -->\n\nFirst.\n\n<!-- page 2 -->\n\nSecond.\n"),
            ("papers/2099_T_p/2099_T_p.si.lite.md", "<!-- page 1 -->\n\nSI.\n"),
        ]
        .into_iter()
        .collect()
    }

    // scenario: issues-and-rulings/Cited page is shown
    // scenario: issues-and-rulings/Paper may be named by its key
    // scenario: issues-and-rulings/Missing page falls back to the start
    // scenario: issues-and-rulings/Unknown paper has no passage
    #[test]
    fn context_finds_cited_page_or_falls_back() {
        let src = base();
        let mut i = parse_issue("x", OPEN).unwrap();
        let c = context(&src, &i);
        assert_eq!((c.page, c.passage.as_str(), c.passage_found), (2, "Second.", true));
        assert_eq!(c.folder.as_deref(), Some("2099_T_p"));
        assert_eq!(c.lite_file.as_deref(), Some("2099_T_p.lite.md"));
        // paper given as a key
        i.paper = "T_2099".into();
        assert_eq!(context(&src, &i).folder.as_deref(), Some("2099_T_p"));
        // cited page without a marker
        i.body = "PDF p. 9".into();
        let c = context(&src, &i);
        assert_eq!((c.page, c.passage.as_str(), c.passage_found), (1, "First.", false));
        assert_eq!(c.page_cited, Some(9));
        // no page cited
        i.body = "nothing".into();
        let c = context(&src, &i);
        assert_eq!((c.page, c.page_cited, c.passage_found), (1, None, false));
        // unknown paper
        i.paper = "nope".into();
        let c = context(&src, &i);
        assert_eq!((c.folder, c.page, c.passage.as_str()), (None, 1, ""));
    }

    #[test]
    fn safe_names() {
        assert!(safe_name("2020_Gao_Kinetic"));
        for bad in ["", "..", ".", "a/b", "a\\b", "../x", "C:x", ".hidden", "a\0b", "a\u{7}b"] {
            assert!(!safe_name(bad), "{bad:?}");
        }
    }

    // scenario: issues-and-rulings/Task name follows the file name
    #[test]
    fn task_names_match_the_generator() {
        // values computed with tools/base/tasks.py `issue_task_name(Path(<file name>))`
        assert_eq!(issue_task_name("2026-01-01_x"), "issue-2026-01-01-x-0207bf");
        assert_eq!(issue_task_name("2026-11-26_velten-2023-topic"), "issue-2026-11-26-velten-2023-topic-2ed145");
        assert_eq!(
            issue_task_name("2026-11-24_Velten_2023_it-is-even-not-UHDR"),
            "issue-2026-11-24-velten-2023-it-is-even-not-uhdr-e7e00a"
        );
        // a stem cut at 60 characters, then stripped of a trailing `-`
        let long = format!("2026-02-03_A very long title {}", "word ".repeat(30));
        assert_eq!(
            issue_task_name(&long),
            "issue-2026-02-03-a-very-long-title-word-word-word-word-word-word-w-ad1a7a"
        );
        // non-ASCII letters are separators; nothing left gives `issue`
        assert_eq!(issue_task_name("2026-01-01_\u{e9}_\u{fc}n\u{ef}"), "issue-2026-01-01-n-4e87b4");
        assert_eq!(issue_task_name("\u{e9}"), "issue-issue-6baf8b");
        assert_eq!(slugify("--A  b--"), "a-b");
        assert_eq!(slugify(""), "issue");
    }

    #[test]
    fn sha1_matches_the_standard_vectors() {
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(sha1_hex(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(
            sha1_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
    }

    // scenario: issues-and-rulings/Issue shows the task made for it
    #[test]
    fn an_issue_reports_its_generated_task() {
        let mut src: MemSource = [("issues/2026-01-01_x.md", OPEN)].into_iter().collect();
        assert_eq!(get(&src, "2026-01-01_x").unwrap().task, None);
        src.insert("tasks/issue-2026-01-01-x-0207bf.md", "---\nstatus: queued\npaper: P\n---\nbody\n");
        let want = Some(IssueTask { name: "issue-2026-01-01-x-0207bf".into(), status: "queued".into() });
        assert_eq!(get(&src, "2026-01-01_x").unwrap().task, want);
        assert_eq!(list(&src).issues[0].task, want);
        assert_eq!(list(&src).issues[0].raised_by.as_deref(), Some("t1"));
        // a task file without frontmatter or status: an empty status
        src.insert("tasks/issue-2026-01-01-x-0207bf.md", "no frontmatter");
        assert_eq!(get(&src, "2026-01-01_x").unwrap().task.unwrap().status, "");
    }

    // scenario: issues-and-rulings/README and other files are not issues
    // scenario: issues-and-rulings/Unreadable issue is reported
    #[test]
    fn readme_and_other_files_are_not_issues() {
        let src: MemSource = [
            ("issues/README.md", "# Issues\n"),
            ("issues/b.md", "garbage"),
            ("issues/a.md", OPEN),
            ("issues/notes.txt", OPEN),
            ("issues/sub.md/x.md", OPEN),
        ]
        .into_iter()
        .collect();
        let l = list(&src);
        assert_eq!(l.issues.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["a"]);
        assert_eq!(l.errors, vec![IssueError { id: "b".into(), error: "no frontmatter".into() }]);
        assert_eq!(issue_file(&src, "a").as_deref(), Some("issues/a.md"));
        for id in ["README", "notes", "sub", "nope", "../a", ""] {
            assert!(!exists(&src, id) && get(&src, id).is_none(), "{id}");
        }
    }
}
