//! Card metadata editor: read the editable frontmatter fields of a `card.md`,
//! validate a change the way `merlit check` does, rewrite only the lines
//! of the changed fields, then rebuild `INDEX.md` and `library.bib` with
//! `merlit build` (the changed bib fields win, `bib --card-wins`). On any failure
//! the card, INDEX.md and library.bib are put back. Nothing is committed.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value as Json;

use merlit_core::frontmatter::{self, Value};

use crate::collections;

/// check.py `REQUIRED`, without `key` (read-only here). A card has no `topic:`: its first tag is the
/// Primary tag (ADR 0007).
const REQUIRED: [&str; 7] = ["title", "authors", "year", "added", "doi", "tags", "type"];
/// Every field the editor shows, in card order. `key` is read-only and not listed.
pub const FIELDS: [&str; 13] = [
    "title",
    "authors",
    "year",
    "added",
    "journal",
    "doi",
    "tags",
    "type",
    "volume",
    "number",
    "pages",
    "publisher",
    "url",
];
const LISTS: [&str; 2] = ["authors", "tags"];
/// Card field -> library.bib field, for the fields `merlit build bib --card-wins` takes.
const BIB: [(&str, &str); 10] = [
    ("title", "title"),
    ("authors", "author"),
    ("journal", "journal"),
    ("year", "year"),
    ("doi", "doi"),
    ("volume", "volume"),
    ("number", "number"),
    ("pages", "pages"),
    ("publisher", "publisher"),
    ("url", "url"),
];

#[derive(Debug)]
pub enum MetaError {
    NotFound,
    /// Per-field problems; nothing was written.
    Invalid(Vec<(String, String)>),
    /// An Ingest run is live.
    Conflict(String),
    /// Reading, writing or the rebuild failed; the files were put back.
    Failed(String),
}

#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Serialize)]
pub struct CardMeta {
    pub folder: String,
    pub key: String,
    /// Field name -> string or list of strings ("" / [] when absent).
    #[cfg_attr(test, tsify(type = "Record<string, string | string[]>"))]
    pub fields: BTreeMap<String, Json>,
    /// The allowed tags (`tags.toml`).
    pub tags: Vec<String>,
}

#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Serialize)]
pub struct CardSaved {
    pub meta: CardMeta,
    pub changed: Vec<String>,
    /// Set when the year or first author no longer match the key.
    pub key_warning: Option<String>,
}

fn card_path(root: &Path, folder: &str) -> Option<PathBuf> {
    if !crate::issues::safe_name(folder) {
        return None;
    }
    let p = root.join("papers").join(folder).join("card.md");
    p.is_file().then_some(p)
}

/// Allowed tag names, in the order of `tags.toml`.
pub fn allowed_tags(root: &Path) -> Vec<String> {
    merlit_core::tags::load(&crate::source::DiskSource::new(root)).into_iter().map(|(name, _)| name).collect()
}

fn as_json(v: Option<&Value>, list: bool) -> Json {
    match (v, list) {
        (Some(Value::List(l)), _) => Json::from(l.clone()),
        (Some(Value::Text(t)), true) if !t.is_empty() => Json::from(vec![t.clone()]),
        (Some(Value::Text(t)), false) => Json::from(t.clone()),
        (_, true) => Json::from(Vec::<String>::new()),
        (_, false) => Json::from(""),
    }
}

fn meta_of(root: &Path, folder: &str, doc: &str) -> CardMeta {
    let (fm, _) = frontmatter::parse(doc);
    let key = match fm.get("key") {
        Some(Value::Text(k)) => k.clone(),
        _ => String::new(),
    };
    let fields = FIELDS.iter().map(|f| (f.to_string(), as_json(fm.get(*f), LISTS.contains(f)))).collect();
    CardMeta { folder: folder.to_string(), key, fields, tags: allowed_tags(root) }
}

/// The editable fields of a card; None when the folder has no card.
pub fn read(root: &Path, folder: &str) -> Option<CardMeta> {
    let path = card_path(root, folder)?;
    let doc = String::from_utf8_lossy(&fs::read(path).ok()?).into_owned();
    Some(meta_of(root, folder, &doc))
}

fn valid_date(s: &str) -> bool {
    s.len() == 10 && chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()
}

/// The new value of one field from the request body, or a problem.
fn incoming(name: &str, v: &Json) -> Result<Value, String> {
    if LISTS.contains(&name) {
        let items: Vec<String> = match v {
            Json::Array(a) => a
                .iter()
                .map(|x| x.as_str().map(|s| s.trim().to_string()).ok_or("want a list of strings".to_string()))
                .collect::<Result<_, _>>()?,
            _ => return Err("want a list of strings".into()),
        };
        let items: Vec<String> = items.into_iter().filter(|s| !s.is_empty()).collect();
        for i in &items {
            if i.contains([',', '[', ']', '"', '\'', '#', '\n', '\r']) {
                return Err(format!("'{i}': a list item may not hold , [ ] quotes or #"));
            }
        }
        Ok(Value::List(items))
    } else {
        let s = v.as_str().ok_or("want a string")?.trim().to_string();
        if s.contains(['\n', '\r']) {
            return Err("one line only".into());
        }
        if s.contains('"') && s.contains('\'') {
            return Err("may not hold both \" and '".into());
        }
        Ok(Value::Text(s))
    }
}

fn is_empty(v: &Value) -> bool {
    match v {
        Value::Text(t) => t.is_empty(),
        Value::List(l) => l.is_empty(),
    }
}

/// Problems with one field's new value, as `merlit check` would report them.
fn check_field(name: &str, v: &Value, tags_ok: &[String]) -> Option<String> {
    if is_empty(v) {
        return REQUIRED.contains(&name).then(|| "required".to_string());
    }
    match (name, v) {
        ("year", Value::Text(y)) if !(y.len() == 4 && y.chars().all(|c| c.is_ascii_digit())) => {
            Some(format!("bad year '{y}' (want 4 digits)"))
        }
        ("added", Value::Text(d)) if !valid_date(d) => Some(format!("bad date '{d}' (want YYYY-MM-DD)")),
        ("tags", Value::List(l)) => {
            let bad: Vec<&str> = l.iter().filter(|t| !tags_ok.contains(t)).map(String::as_str).collect();
            (!bad.is_empty()).then(|| format!("not in tags.toml: {}", bad.join(", ")))
        }
        _ => None,
    }
}

/// The frontmatter text of a value: lists as `[a, b]`, text quoted when a parser would misread it.
fn render(name: &str, v: &Value) -> String {
    match v {
        Value::List(l) => format!("[{}]", l.join(", ")),
        Value::Text(t) => {
            let quote = matches!(name, "title" | "journal" | "publisher")
                || t.contains(" #")
                || t.contains(": ")
                || t.starts_with(['"', '\'', '[', '#', '{', '&', '*', '!', '|', '>', '%', '@', '`'])
                || t.ends_with(':');
            if !quote {
                t.clone()
            } else if t.contains('"') {
                format!("'{t}'")
            } else {
                format!("\"{t}\"")
            }
        }
    }
}

/// A card split into frontmatter lines: BOM, line ending, the lines (each with its ending), and
/// the index of the closing `---`.
struct Lines {
    bom: &'static str,
    nl: &'static str,
    lines: Vec<String>,
    close: usize,
}

fn split_lines(doc: &str) -> Result<Lines, String> {
    let bom = if doc.starts_with('\u{feff}') { "\u{feff}" } else { "" };
    let text = &doc[bom.len()..];
    let nl = if text.starts_with("---\r\n") { "\r\n" } else { "\n" };
    if !text.starts_with("---\n") && !text.starts_with("---\r\n") {
        return Err("the card has no frontmatter".into());
    }
    let lines: Vec<String> = text.split_inclusive('\n').map(str::to_string).collect();
    let close = lines
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, l)| l.trim_end() == "---")
        .map(|(i, _)| i)
        .ok_or("the card's frontmatter is not closed")?;
    Ok(Lines { bom, nl, lines, close })
}

impl Lines {
    fn at(&self, name: &str) -> Option<usize> {
        let prefix = format!("{name}:");
        (1..self.close).find(|&i| self.lines[i].starts_with(&prefix))
    }
    fn join(&self) -> String {
        format!("{}{}", self.bom, self.lines.concat())
    }
}

/// Rewrite the frontmatter lines of `changes` in `doc`, keeping every other byte. A new field
/// goes before the closing `---`; an emptied optional field loses its line.
pub fn rewrite(doc: &str, changes: &[(String, Value)]) -> Result<String, String> {
    let mut f = split_lines(doc)?;
    for (name, value) in changes {
        let new_line = format!("{name}: {}{}", render(name, value), f.nl);
        match (f.at(name), is_empty(value)) {
            (Some(i), true) => {
                f.lines.remove(i);
                f.close -= 1;
            }
            (Some(i), false) => f.lines[i] = new_line,
            (None, true) => {}
            (None, false) => {
                f.lines.insert(f.close, new_line);
                f.close += 1;
            }
        }
    }
    Ok(f.join())
}

/// Rewrite only the `tags:` line of `doc` as the inline list `[a, b]` (`[]` when empty: the line
/// is never dropped), keeping a trailing `# comment` and every other byte. Err when the card has
/// no `tags:` line.
pub fn rewrite_tags(doc: &str, tags: &[String]) -> Result<String, String> {
    rewrite_list(doc, "tags", tags)
}

/// Rewrite only the `<field>:` line of `doc` as the inline list `[a, b]` (`[]` when empty: the
/// line is never dropped), keeping a trailing `# comment` and every other byte. Err when the card
/// has no such line.
pub fn rewrite_list(doc: &str, field: &str, items: &[String]) -> Result<String, String> {
    let mut f = split_lines(doc)?;
    let i = f.at(field).ok_or_else(|| format!("the card has no {field} line"))?;
    let old = f.lines[i].trim_end_matches(['\r', '\n']);
    let value = old[field.len() + 1..].trim_start();
    let tail = match value.strip_prefix('[').and_then(|v| v.find(']').map(|e| &v[e + 1..])) {
        Some(t) if t.trim_start().starts_with('#') => t,
        _ => "",
    };
    f.lines[i] = format!("{field}: [{}]{tail}{}", items.join(", "), f.nl);
    Ok(f.join())
}

fn same(a: Option<&Value>, b: &Value) -> bool {
    match a {
        None => is_empty(b),
        Some(v) => v == b || (is_empty(v) && is_empty(b)),
    }
}

/// The key's family name and year, compared with the first author and year.
fn key_warning(key: &str, fm: &frontmatter::Frontmatter) -> Option<String> {
    let (family, rest) = key.rsplit_once('_')?;
    let year: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    let mut problems = vec![];
    if let Some(Value::Text(y)) = fm.get("year") {
        if *y != year {
            problems.push(format!("year {y} differs from the key's {year}"));
        }
    }
    let first = match fm.get("authors") {
        Some(Value::List(l)) => l.first().cloned(),
        Some(Value::Text(t)) => Some(t.clone()),
        None => None,
    };
    if let Some(first) = first {
        let norm = |s: &str| s.chars().filter(|c| c.is_alphabetic()).flat_map(char::to_lowercase).collect::<String>();
        if !norm(&first).starts_with(&norm(family)) {
            problems.push(format!("first author '{first}' does not start with the key's '{family}'"));
        }
    }
    (!problems.is_empty())
        .then(|| format!("The key {key} no longer matches the card: {}. The key was not changed.", problems.join("; ")))
}

/// The `db` step: the code of `merlit build db` (`merlit_cli::build::db::run`), which
/// prints what it did to the writer and returns the command's exit code.
pub type DbStep = fn(&Path, &mut dyn std::io::Write) -> u8;

/// A `merlit build` step given its arguments after `build` (`index`, `bib [--card-wins KEY
/// FIELDS]`): `merlit_cli::build::run_step`, which prints what it did (its errors too) to the
/// writer and returns the command's exit code.
pub type StepFn = fn(&Path, &[String], &mut dyn std::io::Write) -> u8;

/// How the rebuild is run: every step is `merlit build <step>`, run in-process.
pub struct Builder {
    /// `merlit_cli::build::run_step`; a test may put a stand-in here.
    pub build: StepFn,
    /// `merlit_cli::build::db::run`; a test may put a stand-in here.
    pub db: DbStep,
}

impl Default for Builder {
    fn default() -> Self {
        Self::new()
    }
}

impl Builder {
    /// A builder running the steps of `merlit build` in-process.
    pub fn new() -> Self {
        Self { build: merlit_cli::build::run_step, db: merlit_cli::build::db::run }
    }

    fn run(&self, root: &Path, args: &[String]) -> Result<(), String> {
        if args == ["db"] {
            return in_process("merlit build db", root, |root, out| (self.db)(root, out));
        }
        in_process(&format!("merlit build {}", args.join(" ")), root, |root, out| (self.build)(root, args, out))
    }
}

/// Run one step on `root`: Ok, or what stopped it (`<what> failed: <what it printed>`). A panic in it
/// is an Err too, so the caller still puts the files back (as it did when the step was a Python
/// process that crashed).
fn in_process(what: &str, root: &Path, step: impl FnOnce(&Path, &mut Vec<u8>) -> u8) -> Result<(), String> {
    let mut out = Vec::new();
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| step(root, &mut out)));
    let printed = String::from_utf8_lossy(&out);
    match ran {
        Ok(0) => Ok(()),
        Ok(_) => Err(format!("{what} failed: {printed}")),
        Err(panic) => {
            let why = panic
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "no message".into());
            Err(format!("{what} failed: internal error ({why}). {printed}").trim_end().to_string())
        }
    }
}

/// Test stand-ins of the `build` step, per repository root (the server's tests run on temporary
/// roots in parallel): a step that fails, logs or blocks, as the build.py stand-ins of the tests did.
#[cfg(test)]
static STUBS: std::sync::Mutex<Vec<(PathBuf, StepFn)>> = std::sync::Mutex::new(Vec::new());

/// Make the server's builder for `root` run `step` instead of `merlit build` (tests only).
#[cfg(test)]
pub fn stub_build(root: &Path, step: StepFn) {
    let mut stubs = STUBS.lock().unwrap_or_else(|e| e.into_inner());
    stubs.retain(|(r, _)| r != root);
    stubs.push((root.to_path_buf(), step));
}

/// The builder of the server on `root`: [`Builder::new`], or in tests the stand-in [`stub_build`] set.
#[cfg_attr(not(test), allow(unused_variables))]
pub fn builder_for(root: &Path) -> Builder {
    #[allow(unused_mut)]
    let mut builder = Builder::new();
    #[cfg(test)]
    if let Some((_, step)) = STUBS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(r, _)| r == root) {
        builder.build = *step;
    }
    builder
}

/// Write `files`, then run `merlit build index` and `merlit build <bib_args>`, then `merlit build db`
/// when `with_db` (the authors tables of records.sql and records.sqlite read the cards and library.bib).
/// On any failure every file in `files`, INDEX.md, library.bib, records.sql and records.sqlite are
/// put back (a file that did not exist is removed).
/// Nothing is committed. The Err text says so.
pub fn write_and_rebuild(
    root: &Path,
    builder: &Builder,
    files: &[(PathBuf, Vec<u8>)],
    bib_args: &[String],
    with_db: bool,
) -> Result<(), String> {
    let mut steps: Vec<Vec<String>> = vec![vec!["index".into()], bib_args.to_vec()];
    if with_db {
        steps.push(vec!["db".into()]);
    }
    write_and_run(root, builder, files, &steps)
}

/// Write `files`, then run each of `steps` in order: `merlit build <step...>`, in-process.
/// On any failure every
/// file in `files`, INDEX.md, library.bib, records.sql and records.sqlite are put back (a file that
/// did not exist is removed). `collections.toml` is written and put back through a temporary file
/// ([`collections::write`]). Nothing is committed. The Err text says so.
pub fn write_and_run(
    root: &Path,
    builder: &Builder,
    files: &[(PathBuf, Vec<u8>)],
    steps: &[Vec<String>],
) -> Result<(), String> {
    let mut paths: Vec<PathBuf> = files.iter().map(|(p, _)| p.clone()).collect();
    paths.extend(["INDEX.md", "library.bib", "records.sql", "records.sqlite"].map(|n| root.join(n)));
    let before: Vec<Option<Vec<u8>>> = paths.iter().map(|p| fs::read(p).ok()).collect();
    let collections_file = root.join(merlit_core::collections::FILE);
    let put = |p: &PathBuf, bytes: &[u8]| {
        if *p == collections_file {
            collections::write(root, bytes)
        } else {
            fs::write(p, bytes)
        }
    };
    let restore = |why: String| {
        for (p, b) in paths.iter().zip(&before) {
            match b {
                Some(b) => {
                    let _ = put(p, b);
                }
                None => {
                    let _ = fs::remove_file(p);
                }
            }
        }
        format!("{why} The edited files, INDEX.md, library.bib, records.sql and records.sqlite were put back.")
    };
    for (p, bytes) in files {
        put(p, bytes).map_err(|e| restore(format!("cannot write {}: {e}.", p.display())))?;
    }
    for step in steps {
        builder.run(root, step).map_err(restore)?;
    }
    Ok(())
}

/// Validate and save the changed fields of a card, then rebuild INDEX.md and library.bib.
/// `body` maps field names to new values; fields equal to the card's are ignored.
/// `ingest_live` says an Ingest run is live (then nothing is done).
pub fn save(
    root: &Path,
    folder: &str,
    body: &serde_json::Map<String, Json>,
    builder: &Builder,
    ingest_live: bool,
) -> Result<CardSaved, MetaError> {
    let path = card_path(root, folder).ok_or(MetaError::NotFound)?;
    if ingest_live {
        return Err(MetaError::Conflict(
            "an Ingest run is live; it rebuilds INDEX.md and library.bib too. Save when it has ended.".into(),
        ));
    }
    let bytes = fs::read(&path).map_err(|e| MetaError::Failed(e.to_string()))?;
    let doc = String::from_utf8(bytes.clone()).map_err(|_| MetaError::Failed("the card is not UTF-8".into()))?;
    let (fm, _) = frontmatter::parse(&doc);
    let tags_ok = allowed_tags(root);
    let mut problems = vec![];
    let mut changes: Vec<(String, Value)> = vec![];
    for (name, v) in body {
        if name == "key" {
            problems.push((name.clone(), "the key cannot be edited".to_string()));
            continue;
        }
        if !FIELDS.contains(&name.as_str()) {
            problems.push((name.clone(), "not an editable field".to_string()));
            continue;
        }
        match incoming(name, v) {
            Err(p) => problems.push((name.clone(), p)),
            Ok(value) => {
                if same(fm.get(name), &value) {
                    continue;
                }
                if let Some(p) = check_field(name, &value, &tags_ok) {
                    problems.push((name.clone(), p));
                } else {
                    changes.push((name.clone(), value));
                }
            }
        }
    }
    if !problems.is_empty() {
        return Err(MetaError::Invalid(problems));
    }
    let changed: Vec<String> = changes.iter().map(|(n, _)| n.clone()).collect();
    if changes.is_empty() {
        return Ok(CardSaved { meta: meta_of(root, folder, &doc), changed, key_warning: None });
    }
    let new_doc = rewrite(&doc, &changes).map_err(MetaError::Failed)?;
    // The rewritten card must read back as intended, with every other field unchanged.
    let (new_fm, new_body) = frontmatter::parse(&new_doc);
    let (_, old_body) = frontmatter::parse(&doc);
    let ok = new_body == old_body
        && changes.iter().all(|(n, v)| same(new_fm.get(n), v))
        && fm.iter().all(|(n, v)| changed.contains(n) || new_fm.get(n) == Some(v));
    if !ok {
        return Err(MetaError::Failed(
            "internal: the rewritten card does not read back as intended; nothing saved".into(),
        ));
    }
    let wins: Vec<&str> = BIB.iter().filter(|(c, _)| changed.iter().any(|n| n == c)).map(|(_, b)| *b).collect();
    let key = match fm.get("key") {
        Some(Value::Text(k)) => k.clone(),
        _ => String::new(),
    };
    let mut bib_args = vec!["bib".to_string()];
    if !wins.is_empty() {
        bib_args.extend(["--card-wins".into(), key.clone(), wins.join(",")]);
    }
    write_and_rebuild(
        root,
        builder,
        &[(path.clone(), new_doc.clone().into_bytes())],
        &bib_args,
        changed.iter().any(|n| n == "authors"),
    )
    .map_err(MetaError::Failed)?;
    let warning = if changed.iter().any(|n| n == "year" || n == "authors") { key_warning(&key, &new_fm) } else { None };
    Ok(CardSaved { meta: meta_of(root, folder, &new_doc), changed, key_warning: warning })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARD: &str = "---\nkey: Cui_2020\ntitle: \"Destruction: a review\"\nauthors: [Cui J., Gao P.]\nyear: 2020\nadded: 2026-11-23\njournal: \"ES&T\"   # 54(7), 3752–3766\ndoi: 10.1021/x\ntags: [pfas, review]\ntype: review\n---\n\n## One-line summary\nBody: kept.\n";

    fn t(s: &str) -> Value {
        Value::Text(s.into())
    }

    /// A `db` step that writes half a records.sql, then panics.
    fn panicking_db(root: &Path, out: &mut dyn std::io::Write) -> u8 {
        let _ = writeln!(out, "half way");
        fs::write(root.join("records.sql"), "half-written").unwrap();
        panic!("boom");
    }

    // scenario: dashboard/Failed save puts the card back
    #[test]
    fn a_panicking_db_step_is_an_error_and_puts_the_files_back() {
        let root = std::env::temp_dir().join(format!("merlit-cardmeta-panic-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("records.sql"), "before").unwrap();
        fs::write(root.join("card.md"), "old").unwrap();
        let builder = Builder { db: panicking_db, ..Builder::new() };
        let files = [(root.join("card.md"), b"new".to_vec()), (root.join("added.md"), b"x".to_vec())];
        let err = write_and_run(&root, &builder, &files, &[vec!["db".into()]]).unwrap_err();
        assert!(err.contains("merlit build db failed: internal error (boom). half way"), "{err}");
        assert!(err.ends_with("were put back."), "{err}");
        assert_eq!(fs::read_to_string(root.join("records.sql")).unwrap(), "before");
        assert_eq!(fs::read_to_string(root.join("card.md")).unwrap(), "old");
        assert!(!root.join("added.md").exists() && !root.join("records.sqlite").exists());
        fs::remove_dir_all(&root).unwrap();
    }

    // scenario: dashboard/Save changes only the edited fields
    #[test]
    fn rewrite_touches_only_changed_lines() {
        let out = rewrite(CARD, &[("tags".into(), Value::List(vec!["pfas".into(), "kinetics".into()]))]).unwrap();
        assert_eq!(out, CARD.replace("tags: [pfas, review]", "tags: [pfas, kinetics]"));
        // the comment on the untouched journal line is kept
        assert!(out.contains("journal: \"ES&T\"   # 54(7), 3752–3766\n"));
    }

    // scenario: dashboard/Save changes only the edited fields
    #[test]
    fn rewrite_adds_and_removes_fields_and_keeps_crlf() {
        let crlf = CARD.replace('\n', "\r\n");
        let out = rewrite(&crlf, &[("volume".into(), t("54")), ("journal".into(), t(""))]).unwrap();
        assert!(out.contains("type: review\r\nvolume: 54\r\n---\r\n"));
        assert!(!out.contains("journal:"));
        assert!(!out.replace("\r\n", "").contains('\n'));
        assert!(out.ends_with("Body: kept.\r\n"));
    }

    #[test]
    fn rewrite_tags_keeps_the_comment_and_an_empty_list() {
        let c = CARD.replace("tags: [pfas, review]", "tags: [pfas, review]   # two tags");
        let out = rewrite_tags(&c, &["pfas".into(), "kinetics".into()]).unwrap();
        assert_eq!(out, c.replace("tags: [pfas, review]   # two tags", "tags: [pfas, kinetics]   # two tags"));
        let crlf = CARD.replace('\n', "\r\n");
        let out = rewrite_tags(&crlf, &[]).unwrap();
        assert_eq!(out, crlf.replace("tags: [pfas, review]", "tags: []"));
        assert!(rewrite_tags("---\ntitle: x\n---\n", &[]).is_err());
    }
    #[test]
    fn render_quotes_what_a_parser_would_misread() {
        assert_eq!(render("title", &t("A: b")), "\"A: b\"");
        assert_eq!(render("title", &t("Say \"hi\"")), "'Say \"hi\"'");
        assert_eq!(render("doi", &t("10.1/x")), "10.1/x");
        assert_eq!(render("url", &t("https://x.org/a#b")), "https://x.org/a#b");
        assert_eq!(render("pages", &t("1 #2")), "\"1 #2\"");
        for v in ["Destruction: a review", "Say \"hi\"", "1 #2", "ES&T"] {
            let doc = rewrite(CARD, &[("title".into(), t(v))]).unwrap();
            assert_eq!(frontmatter::parse(&doc).0["title"], t(v), "{v}");
        }
    }

    // scenario: dashboard/Bad values are refused by field
    #[test]
    fn checks_like_check_py() {
        let tags = vec!["pfas".to_string(), "review".to_string()];
        assert!(check_field("year", &t("20"), &tags).is_some());
        assert!(check_field("added", &t("2026-02-30"), &tags).is_some());
        assert!(check_field("added", &t("2026-02-28"), &tags).is_none());
        assert!(check_field("tags", &Value::List(vec![]), &tags).is_some());
        assert!(check_field("tags", &Value::List(vec!["nope".into()]), &tags).is_some());
        assert!(check_field("doi", &t(""), &tags).is_some());
        assert!(check_field("volume", &t(""), &tags).is_none());
    }

    // scenario: dashboard/Key that no longer fits is warned about
    #[test]
    fn key_warning_on_year_or_author_drift() {
        let fm = |a: &str, y: &str| frontmatter::parse(&format!("---\nauthors: [{a}]\nyear: {y}\n---\n")).0;
        assert!(key_warning("Cui_2020", &fm("Cui J.", "2020")).is_none());
        assert!(key_warning("Le-Tourneau_2020a", &fm("Le Tourneau C.", "2020")).is_none());
        assert!(key_warning("Cui_2020", &fm("Cui J.", "2021")).unwrap().contains("2021"));
        assert!(key_warning("Cui_2020", &fm("Gao P.", "2020")).unwrap().contains("Gao"));
    }

    #[test]
    fn reads_allowed_tags_from_tags_toml() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("tests/fixture");
        let tags = allowed_tags(&root);
        assert!(tags.contains(&"flash".to_string()) && tags.contains(&"thesis".to_string()));
        assert!(!tags.iter().any(|t| t.contains('.')));
    }
}
