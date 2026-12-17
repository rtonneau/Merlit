//! `merlit tasks generate|backfill`: queued tasks (and open issues) made from the base itself.
//!
//! `generate` makes one task per `decided` issue (a `primary: <tag>` or `rename: <folder>` line, or
//! free text in its `## Decision` section), one ingestion task per loose PDF of papers/, and, from
//! the `merlit check` failures, one fix task per paper whose failures are all mechanical (an
//! open issue for every other failure). `--issues` limits it to the decided issues, `--issue FILE`
//! to one. `backfill SOURCE [--paper KEY]...` makes one records task per paper a synthesis question
//! needs that has no records.yaml. Both skip what exists (a task of that name, whatever its status,
//! or an open or decided issue of that title), so they can run again and again.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use merlit_core::frontmatter::{self, py_get, Value};
use merlit_core::issues::issue_task_name;
use merlit_core::pytext::{repr_str, split};
use merlit_core::tasks::{
    self as core, check_paper_done, generated_text, Generated, ISSUES_DIR, MECHANICAL, PAPERS_DIR, SKIPPED_KINDS,
    SYNTHESIS_DIR, TASKS_DIR,
};

use super::{load_tasks, md_files, os_error, read_text, stem, Fault, Hooks, Refusal};

/// What generate keeps between steps: the task names that exist and the titles of the issues still
/// being handled.
struct Known {
    tasks: BTreeSet<String>,
    titles: BTreeSet<String>,
}

fn collapse(text: &str) -> String {
    split(text).collect::<Vec<_>>().join(" ")
}

/// The frontmatter of a text, as tasks.py's reader gave it (none: empty).
fn fm_of(text: &str) -> frontmatter::Frontmatter {
    frontmatter::parse_check(text).unwrap_or_default()
}

fn text_field<'a>(fm: &'a frontmatter::Frontmatter, key: &str) -> Option<&'a str> {
    match fm.get(key) {
        Some(Value::Text(t)) => Some(t),
        _ => None,
    }
}

/// The issue files of `root` (README.md excluded), sorted.
fn issue_files(root: &Path) -> Vec<PathBuf> {
    let dir = root.join(ISSUES_DIR);
    md_files(&dir).into_iter().map(|n| dir.join(n)).collect()
}

/// The titles (first heading, white space collapsed) of the issues still being handled (`open` or
/// `decided`). A `done` issue does not block: when its failure comes back, it is filed again.
fn issue_titles(root: &Path) -> Result<BTreeSet<String>, Fault> {
    let mut titles = BTreeSet::new();
    for f in issue_files(root) {
        let text = read_text(&f).map_err(os_error)?;
        if let Some(title) = core::issue_title(&text) {
            if matches!(text_field(&fm_of(&text), "status"), Some("open" | "decided")) {
                titles.insert(title);
            }
        }
    }
    Ok(titles)
}

/// The frontmatter values of a new task.
struct Fields<'a> {
    paper: &'a str,
    allowed: &'a [String],
    done: &'a [String],
    ocr_pages: u64,
    web: &'a [String],
}

/// Create tasks/<name>.md with status `queued` unless a task of that name exists (any status).
fn make_task(root: &Path, known: &mut Known, name: &str, f: &Fields, body: &str) -> Result<Generated, Fault> {
    if known.tasks.contains(name) {
        return Ok(Generated::new(name, "exists"));
    }
    let text = match core::task_file_text(f.paper, f.allowed, f.done, f.ocr_pages, body, f.web) {
        Ok(t) => t,
        Err(e) => return Ok(Generated::skipped(name, e)),
    };
    let folder = root.join(TASKS_DIR);
    std::fs::create_dir_all(&folder).map_err(os_error)?;
    // never overwrite
    let created = match std::fs::OpenOptions::new().write(true).create_new(true).open(folder.join(format!("{name}.md")))
    {
        Ok(mut f) => {
            f.write_all(text.as_bytes()).map_err(os_error)?;
            true
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
        Err(e) => return Err(os_error(e)),
    };
    known.tasks.insert(name.to_string());
    Ok(Generated::new(name, if created { "created" } else { "exists" }))
}

/// File an open issue unless one with this title is still open or decided.
fn file_issue(root: &Path, known: &mut Known, paper: &str, title: &str, body: &str) -> Generated {
    let key = collapse(title);
    if known.titles.contains(&key) {
        return Generated::new(title, "exists");
    }
    let new = crate::issue::NewIssue { paper, task: None, title, body, severity: "error", today: None };
    if let Err(e) = crate::issue::file(root, &new) {
        return Generated::skipped(title, e);
    }
    known.titles.insert(key);
    Generated::new(title, "issue filed")
}

fn unsafe_folder_issue(root: &Path, known: &mut Known, source: &str, reason: &str) -> Generated {
    let (title, body) = core::unsafe_folder_issue(source, reason);
    file_issue(root, known, "base", &title, &body)
}

/// The cards of `root` as (key, folder), sorted by year then key.
fn cards(root: &Path) -> Result<Vec<(String, String)>, Fault> {
    let cards = crate::build::load_cards(root).map_err(|e| Fault::error("UnicodeDecodeError", e))?;
    Ok(cards.into_iter().map(|c| (c.key(), c.folder)).collect())
}

/// The folder of papers/ a `paper:` value (folder or card key) designates.
fn paper_folder(root: &Path, paper: &str) -> Result<Option<String>, Fault> {
    if root.join(PAPERS_DIR).join(paper).is_dir() {
        return Ok(Some(paper.to_string()));
    }
    Ok(cards(root)?.into_iter().find(|(k, _)| k == paper).map(|(_, f)| f))
}

/// The task of one `decided` issue; None when the issue is not decided.
fn issue_task(root: &Path, known: &mut Known, path: &Path) -> Result<Option<Generated>, Fault> {
    let text = read_text(path).map_err(os_error)?;
    let fm = fm_of(&text);
    if text_field(&fm, "status") != Some("decided") {
        return Ok(None);
    }
    let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let name = issue_task_name(stem(&file_name));
    if known.tasks.contains(&name) {
        return Ok(Some(Generated::new(name, "exists")));
    }
    let (verb, target) = match core::ruling(&text) {
        Some(r) => r,
        // a free-text ruling: the agent reads the Decision section
        None if core::decision_text(&text).is_some_and(|d| !d.is_empty()) => ("ruling".to_string(), String::new()),
        None => {
            return Ok(Some(Generated::skipped(
                name,
                format!(
                "no `primary: <tag>` or `rename: <folder>` line and no `## Decision` text in {ISSUES_DIR}/{file_name}"
            ),
            )))
        }
    };
    let paper = fm.get("paper");
    let folder = match paper {
        Some(Value::Text(p)) if !p.is_empty() => paper_folder(root, p)?,
        _ => None,
    };
    let Some(folder) = folder else {
        let shown = match paper {
            None => "None".to_string(),
            Some(Value::Text(t)) => repr_str(t),
            Some(v) => v.py_str(),
        };
        return Ok(Some(Generated::skipped(name, format!("no paper {shown} in {PAPERS_DIR}/"))));
    };
    let base = format!("{PAPERS_DIR}/{folder}");
    let done_folder = if verb == "rename" { target.as_str() } else { folder.as_str() };
    let done = match check_paper_done(&folder).and_then(|_| check_paper_done(done_folder)) {
        Ok(d) => d,
        Err(e) => return Ok(Some(unsafe_folder_issue(root, known, &format!("{ISSUES_DIR}/{file_name}"), &e))),
    };
    if verb == "primary" {
        let known_tags = match merlit_core::check::load_tag_table(
            &crate::source::DiskSource::new(root),
            &crate::check::paths_of(root),
        ) {
            Ok(t) => t,
            Err(e) => return Ok(Some(Generated::skipped(name, e))),
        };
        if !known_tags.contains(&target) {
            return Ok(Some(Generated::skipped(name, format!("`primary: {target}` is not a tag of tags.toml"))));
        }
    } else if verb == "rename" && root.join(PAPERS_DIR).join(&target).exists() {
        return Ok(Some(Generated::skipped(name, format!("{PAPERS_DIR}/{target} exists already"))));
    }
    let (allowed, todo) = core::issue_todo(&verb, &target, &base, &folder);
    let paper_text = paper.map(Value::py_str).unwrap_or_default();
    let body = core::issue_body(&file_name, &paper_text, &todo, &done, &text);
    make_task(
        root,
        known,
        &name,
        &Fields { paper: &folder, allowed: &allowed, done: &[done], ocr_pages: 0, web: &[] },
        &body,
    )
    .map(Some)
}

/// `/Type\s*/Page(?!s)\b` over the bytes of a PDF: its page objects.
fn page_objects(bytes: &[u8]) -> usize {
    let re = regex::bytes::Regex::new(r"(?-u)/Type[ \t\n\r\x0b\x0c]*/Page\b").expect("page objects");
    re.find_iter(bytes).count()
}

/// The number of pages of a PDF: its page tree when it can be read, else a count of `/Type /Page`
/// objects in the file; 0 when neither tells.
fn pdf_page_count(pdf: &Path) -> Result<usize, Fault> {
    if let Ok(n) = crate::pdftext::page_count(pdf) {
        if n > 0 {
            return Ok(n);
        }
    }
    Ok(page_objects(&std::fs::read(pdf).map_err(os_error)?))
}

fn pdf_task(root: &Path, known: &mut Known, pdf: &Path) -> Result<Generated, Fault> {
    let file_name = pdf.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let pdf_stem = stem(&file_name);
    let name = core::ingest_task_name(pdf_stem, &file_name);
    if known.tasks.contains(&name) {
        return Ok(Generated::new(name, "exists"));
    }
    if core::unsafe_pdf_name(&file_name) {
        return Ok(Generated::skipped(
            name,
            format!("{file_name} has a quote, % or line break in its name; rename it"),
        ));
    }
    let pages = pdf_page_count(pdf)?;
    if pages < 1 {
        return Ok(Generated::skipped(name, format!("cannot count the pages of {file_name}")));
    }
    // a loose PDF is copied into the Staging copy like any file of the Data root: the agent reads it there
    let relpath = format!("{PAPERS_DIR}/{file_name}");
    let paper = core::ingest_paper(pdf_stem);
    // the new folder's name is known only after the OCR
    let allowed = [format!("{PAPERS_DIR}/**")];
    let web = ["api.crossref.org".to_string(), "doi.org".to_string()];
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let fields = Fields {
        paper: &paper,
        allowed: &allowed,
        done: &[core::new_done(&today)],
        ocr_pages: pages as u64,
        web: &web,
    };
    make_task(root, known, &name, &fields, &core::ingestion_body(&file_name, &relpath, &today))
}

/// The loose PDFs of papers/, sorted.
fn loose_pdfs(root: &Path) -> Vec<PathBuf> {
    let dir = root.join(PAPERS_DIR);
    let mut pdfs: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && p.extension().is_some_and(|x| x.to_string_lossy().to_lowercase() == "pdf"))
                .collect()
        })
        .unwrap_or_default();
    if cfg!(windows) {
        pdfs.sort_by_cached_key(|p| (p.to_string_lossy().to_lowercase(), p.clone()));
    } else {
        pdfs.sort();
    }
    pdfs
}

/// The failure messages of one paper by kind.
type Kinds = BTreeMap<String, Vec<String>>;

/// A paper whose failures are all mechanical gets one fix task. A paper with any other failure gets
/// issues instead, for all its failures: a fix task could not make its own `done` check pass.
fn from_check(
    root: &Path,
    known: &mut Known,
    hooks: &mut dyn Hooks,
    err: &mut dyn Write,
) -> Result<Vec<Generated>, Fault> {
    let errors = match hooks.check_errors(root, None) {
        Ok(e) => e,
        Err(Fault::Interrupted) => return Err(Fault::Interrupted),
        Err(e) => {
            // the command could not run: not the base's fault, so nothing is filed
            let _ = writeln!(err, "warning: no task or issue from the check: {}", e.message());
            Vec::new()
        }
    };
    let resolved = crate::check::resolved_root(root).to_string_lossy().into_owned();
    // papers in first-seen order, then sorted by name (None as "") as Python's stable sort did
    let mut papers: Vec<(Option<String>, Kinds)> = Vec::new();
    for e in errors {
        if SKIPPED_KINDS.contains(&e.kind) {
            continue;
        }
        let message = core::relative_message(&resolved, std::path::MAIN_SEPARATOR, &e.message);
        let i = match papers.iter().position(|(p, _)| *p == e.paper) {
            Some(i) => i,
            None => {
                papers.push((e.paper.clone(), BTreeMap::new()));
                papers.len() - 1
            }
        };
        papers[i].1.entry(e.kind.to_string()).or_default().push(message);
    }
    papers.sort_by(|a, b| a.0.as_deref().unwrap_or("").cmp(b.0.as_deref().unwrap_or("")));
    let mut tags: Option<Vec<(String, String)>> = None;
    let mut results = Vec::new();
    for (paper, kinds) in papers {
        let mut note = String::new();
        let mechanical = |k: &String| MECHANICAL.contains(&k.as_str());
        if let Some(p) = paper.as_deref().filter(|p| !p.is_empty()) {
            if kinds.keys().all(mechanical) {
                match check_paper_done(p) {
                    Err(e) => note = format!("No fix task was made: {e}."),
                    Ok(_) => {
                        let table = tags.get_or_insert_with(|| tag_table(root));
                        let (name, allowed, done, body) =
                            core::fix_task(p, &kinds, table).map_err(|e| Fault::error("ValueError", e))?;
                        let fields = Fields { paper: p, allowed: &allowed, done: &done, ocr_pages: 0, web: &[] };
                        results.push(make_task(root, known, &name, &fields, &body)?);
                        continue;
                    }
                }
            } else if kinds.keys().any(mechanical) {
                note = core::MIXED_NOTE.to_string();
            }
        }
        let shown = paper.as_deref().filter(|p| !p.is_empty());
        for (kind, messages) in &kinds {
            let (title, body) = core::check_issue(shown, kind, messages, &note);
            results.push(file_issue(root, known, shown.unwrap_or("base"), &title, &body));
        }
    }
    Ok(results)
}

/// The tag list sorted by name, with descriptions; empty when tags.toml does not load.
fn tag_table(root: &Path) -> Vec<(String, String)> {
    let src = crate::source::DiskSource::new(root);
    if merlit_core::check::load_tag_table(&src, &crate::check::paths_of(root)).is_err() {
        return Vec::new();
    }
    let mut tags = merlit_core::tags::load(&src);
    tags.sort();
    tags
}

/// The issue file a `--issue` value names: a path, or a file name (with or without .md) under
/// issues/.
fn issue_file(root: &Path, value: &str) -> Result<PathBuf, Refusal> {
    let folder = crate::check::resolved_root(&root.join(ISSUES_DIR));
    let candidates = [PathBuf::from(value), root.join(value), folder.join(value), folder.join(format!("{value}.md"))];
    for c in candidates {
        let name = c.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        if c.is_file() && c.extension().is_some_and(|x| x == "md") && name != "readme.md" {
            let resolved = crate::check::resolved_root(&c);
            if resolved.parent() == Some(folder.as_path()) {
                return Ok(resolved);
            }
        }
    }
    Err(Refusal::User(format!("no issue {} in {ISSUES_DIR}/", repr_str(value))))
}

/// `merlit tasks generate`: create the queued tasks (and open issues) the base calls for.
/// `issues_only`: from the decided issues alone; `issue`: from that one issue file.
pub fn generate(
    root: &Path,
    issues_only: bool,
    issue: Option<&str>,
    hooks: &mut dyn Hooks,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, Refusal> {
    let mut known =
        Known { tasks: load_tasks(root).into_iter().map(|(t, _)| t.name).collect(), titles: issue_titles(root)? };
    let mut results = Vec::new();
    if let Some(value) = issue {
        let path = issue_file(root, value)?;
        match issue_task(root, &mut known, &path)? {
            Some(r) => results.push(r),
            None => {
                let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                results.push(Generated::skipped(
                    issue_task_name(stem(&file_name)),
                    format!("{ISSUES_DIR}/{file_name} is not decided"),
                ));
            }
        }
    } else {
        for f in issue_files(root) {
            results.extend(issue_task(root, &mut known, &f)?);
        }
        if !issues_only {
            for pdf in loose_pdfs(root) {
                results.push(pdf_task(root, &mut known, &pdf)?);
            }
            results.extend(from_check(root, &mut known, hooks, err)?);
        }
    }
    let _ = out.write_all(generated_text(&results).as_bytes());
    Ok(0)
}

/// The synthesis page `source` designates (a path, or a name with or without `.md` under
/// synthesis/).
fn synthesis_page(root: &Path, source: &str) -> Option<PathBuf> {
    let candidates = [
        PathBuf::from(source),
        root.join(source),
        root.join(SYNTHESIS_DIR).join(source),
        root.join(SYNTHESIS_DIR).join(format!("{source}.md")),
    ];
    candidates.into_iter().find(|c| {
        let name = c.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        c.extension().is_some_and(|x| x == "md") && c.is_file() && name != "readme.md"
    })
}

fn records_task(
    root: &Path,
    known: &mut Known,
    folder: &str,
    key: &str,
    question: &str,
    page: &str,
) -> Result<Generated, Fault> {
    let name = core::records_task_name(folder);
    if known.tasks.contains(&name) {
        return Ok(Generated::new(name, "exists"));
    }
    if root.join(PAPERS_DIR).join(folder).join("records.yaml").is_file() {
        return Ok(Generated::skipped(name, format!("{PAPERS_DIR}/{folder}/records.yaml exists already")));
    }
    let done = match core::records_done(folder) {
        Ok(d) => d,
        Err(e) => return Ok(unsafe_folder_issue(root, known, &format!("{PAPERS_DIR}/{folder}"), &e)),
    };
    let body = core::records_body(folder, key, question, page, &done[1]);
    let allowed = [format!("{PAPERS_DIR}/{folder}/records.yaml")];
    make_task(
        root,
        known,
        &name,
        &Fields { paper: folder, allowed: &allowed, done: &done, ocr_pages: 0, web: &[] },
        &body,
    )
}

/// The cards `papers` names (card key or folder; all when empty) as (key, folder); a name with no
/// paper is reported on `out`.
fn wanted_cards(root: &Path, papers: &[String], out: &mut dyn Write) -> Result<Vec<(String, String)>, Fault> {
    let all = cards(root)?;
    if papers.is_empty() {
        return Ok(all);
    }
    let mut picked = Vec::new();
    for p in papers {
        match all.iter().find(|(key, folder)| key == p || folder == p) {
            Some(card) => picked.push(card.clone()),
            None => {
                let _ = writeln!(out, "skipped {p}: no paper {} in {PAPERS_DIR}/", repr_str(p));
            }
        }
    }
    Ok(picked)
}

/// `merlit figures tasks --tag`: one queued task per paper (`papers` names them, else all) whose
/// figures.yaml has no `screened` date. Never overwrites a task file.
pub fn figures_tag(root: &Path, papers: &[String], out: &mut dyn Write) -> Result<(), Fault> {
    let mut known =
        Known { tasks: load_tasks(root).into_iter().map(|(t, _)| t.name).collect(), titles: issue_titles(root)? };
    let wanted = wanted_cards(root, papers, out)?;
    let mut results = Vec::new();
    for (key, folder) in wanted {
        let name = core::figures_tag_task_name(&folder);
        let figures = root.join(PAPERS_DIR).join(&folder).join("figures.yaml");
        let screened = std::fs::read_to_string(&figures).is_ok_and(|t| t.lines().any(|l| l.starts_with("screened:")));
        if screened {
            continue;
        }
        if let Err(e) = check_paper_done(&folder) {
            results.push(unsafe_folder_issue(root, &mut known, &format!("{PAPERS_DIR}/{folder}"), &e));
            continue;
        }
        let allowed = core::figures_tag_allowed(&folder);
        let done = ["merlit check".to_string()];
        let body = core::figures_tag_body(&folder, &key);
        results.push(make_task(
            root,
            &mut known,
            &name,
            &Fields { paper: &folder, allowed: &allowed, done: &done, ocr_pages: 0, web: &[] },
            &body,
        )?);
    }
    let _ = out.write_all(generated_text(&results).as_bytes());
    Ok(())
}

/// `merlit figures tasks --digitise`: one queued task per paper (`papers` names them, else all)
/// whose figures.yaml has tagged figures or panels with no Digitisation. Never overwrites a task file.
pub fn figures_digitise(root: &Path, papers: &[String], out: &mut dyn Write) -> Result<(), Fault> {
    let mut known =
        Known { tasks: load_tasks(root).into_iter().map(|(t, _)| t.name).collect(), titles: issue_titles(root)? };
    let wanted = wanted_cards(root, papers, out)?;
    let mut results = Vec::new();
    for (key, folder) in wanted {
        let Ok(text) = std::fs::read_to_string(root.join(PAPERS_DIR).join(&folder).join("figures.yaml")) else {
            continue; // not tagged: nothing to digitise
        };
        let name = core::figures_digitise_task_name(&folder);
        let list = match merlit_core::figures::load(&text, Some(&key)) {
            Ok(list) => list,
            Err(errors) => {
                results.push(Generated::skipped(
                    name,
                    format!("{PAPERS_DIR}/{folder}/figures.yaml is invalid ({})", errors.join("; ")),
                ));
                continue;
            }
        };
        let todo: Vec<_> = merlit_core::figures::undigitised(&list)
            .into_iter()
            .map(|(f, panel)| {
                (f.id.clone(), panel.map(String::from), f.name.clone(), f.page, f.kind.clone(), f.hint.clone())
            })
            .collect();
        if todo.is_empty() {
            continue;
        }
        if let Err(e) = check_paper_done(&folder) {
            results.push(unsafe_folder_issue(root, &mut known, &format!("{PAPERS_DIR}/{folder}"), &e));
            continue;
        }
        let allowed = core::figures_digitise_allowed(&folder);
        let done = ["merlit check".to_string()];
        let body = core::figures_digitise_body(&folder, &key, &name, &todo);
        results.push(make_task(
            root,
            &mut known,
            &name,
            &Fields { paper: &folder, allowed: &allowed, done: &done, ocr_pages: 0, web: &[] },
            &body,
        )?);
    }
    let _ = out.write_all(generated_text(&results).as_bytes());
    Ok(())
}

/// `merlit tasks backfill`: one queued task per paper a synthesis question needs that has no
/// records.yaml. `source` is a synthesis page (its question, and the papers it cites plus `papers`)
/// or the question itself (then `papers` names the papers). Exit code 2 on a bad call.
pub fn backfill(root: &Path, source: &str, papers: &[String], out: &mut dyn Write) -> Result<u8, Fault> {
    let (question, wanted, label) = match synthesis_page(root, source) {
        Some(page) => {
            let text = read_text(&page).map_err(os_error)?;
            let q = py_get(&fm_of(&text), "question");
            let question = collapse(if q.is_empty() { source } else { &q });
            let mut wanted = core::cited_keys(&text);
            wanted.extend(papers.iter().cloned());
            let name = page.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            (question, wanted, format!("{SYNTHESIS_DIR}/{name}"))
        }
        None => {
            let question = collapse(source);
            if question.is_empty() || papers.is_empty() {
                let _ = writeln!(out, "error: give a synthesis page, or a question together with --paper KEY");
                return Ok(2);
            }
            (question, papers.to_vec(), String::new())
        }
    };
    let mut by_key: BTreeMap<String, String> = BTreeMap::new(); // card key -> folder
    let mut by_folder: BTreeMap<String, String> = BTreeMap::new(); // folder -> card key
    for (key, folder) in cards(root)? {
        by_key.insert(key.clone(), folder.clone());
        by_folder.insert(folder, key);
    }
    let mut known =
        Known { tasks: load_tasks(root).into_iter().map(|(t, _)| t.name).collect(), titles: issue_titles(root)? };
    let (mut results, mut seen, mut refs) = (Vec::new(), BTreeSet::new(), Vec::<&String>::new());
    for r in &wanted {
        if !refs.contains(&r) {
            refs.push(r);
        }
    }
    for r in refs {
        let folder = by_key.get(r).cloned().or_else(|| by_folder.contains_key(r).then(|| r.clone()));
        match folder {
            None => results.push(Generated::skipped(r.clone(), format!("no paper {} in {PAPERS_DIR}/", repr_str(r)))),
            Some(folder) => {
                if seen.insert(folder.clone()) {
                    let key = by_folder[&folder].clone();
                    results.push(records_task(root, &mut known, &folder, &key, &question, &label)?);
                }
            }
        }
    }
    if results.is_empty() {
        let _ = writeln!(out, "the page cites no paper");
    }
    let _ = out.write_all(generated_text(&results).as_bytes());
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::page_objects;

    #[test]
    fn page_objects_count_pages_not_the_page_tree() {
        assert_eq!(page_objects(b"<< /Type /Page >> << /Type/Pages >> <</Type\n/Page/Parent 1 0 R>> /Type /PageX"), 2);
    }
}
