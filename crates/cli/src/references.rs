//! `references.bib` on disk (the Listed references, ADR 0024): read, and changed under a short OS
//! file lock, shared by the Dashboard server and the Word service. The model and its rules are in
//! `merlit_core::references`; Crossref gives the details of a work ([`lookup`], [`search`]).
//!
//! A change ([`update`]) takes an exclusive lock on `references.lock` in the state folder of the Data
//! root (not the `.lock` of the Data root, which belongs to Batches and Ingest runs), reads the file,
//! compares its [`Doc::version`] (the SHA-256 of its bytes) with the one the caller read, applies the
//! change, checks that the new text reads back as intended, and replaces the file through a temporary
//! file and a rename. A caller that read an older version is refused with the current content, so a
//! change made elsewhere (by hand, by OneDrive, by another process) is never overwritten; a caller that
//! gives no version changes whatever is there, and two such writers at once lose no entry.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use merlit_core::index::Card;
use merlit_core::pytext::collapse_space;
use merlit_core::references::{self, Found, Known, Reference, References};
use merlit_core::{index, papers};
use sha2::{Digest, Sha256};

use crate::crossref::{self, ErrorKind};
use crate::pyjson::Value;
use crate::source::DiskSource;

pub use merlit_core::references::FILE;

/// `references.bib` as it was read: its version and its references.
#[derive(Debug, Clone, PartialEq)]
pub struct Doc {
    pub version: String,
    pub refs: References,
}

/// The version of a file with these bytes.
pub fn version_of(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The bytes of `references.bib`; none without a file.
fn bytes(root: &Path) -> io::Result<Vec<u8>> {
    match fs::read(root.join(FILE)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        other => other,
    }
}

fn doc_of(bytes: &[u8]) -> Result<Doc, Vec<String>> {
    let text = std::str::from_utf8(bytes).map_err(|_| vec!["not UTF-8 text".to_string()])?;
    Ok(Doc { version: version_of(bytes), refs: references::parse(text)? })
}

/// The Listed references and the version of the file; Err: why it cannot be used.
pub fn read(root: &Path) -> Result<Doc, Vec<String>> {
    doc_of(&bytes(root).map_err(|e| vec![format!("cannot read {FILE} ({e})")])?)
}

/// The cards of the base that read, for the match of a new reference with the papers. A card that cannot be read
/// is left out, not the others.
pub fn cards(root: &Path) -> Vec<Card> {
    cards_and_problems(root).0
}

/// [`cards`], and a line for each card that cannot be read.
pub fn cards_and_problems(root: &Path) -> (Vec<Card>, Vec<String>) {
    let src = DiskSource::new(root);
    let scanned = papers::scan(&src);
    let problems = scanned
        .errors
        .iter()
        .map(|e| format!("papers/{}/card.md cannot be read ({}): the paper is left out", e.folder, e.error))
        .collect();
    let folders: Vec<String> = scanned.papers.into_iter().map(|p| p.folder).collect();
    (index::load_cards(&src, &folders).unwrap_or_default(), problems)
}

/// Why a change was not made.
#[derive(Debug, PartialEq)]
pub enum Refused<E> {
    /// The file changed since the caller read it: what it holds now.
    Stale(Doc),
    /// The file cannot be used as it is: the reasons.
    Unreadable(Vec<String>),
    /// The change itself was refused.
    Change(E),
    /// The file could not be written; it stays as it was.
    Failed(String),
}

/// Change the Listed references with `change`, as the module says. `base` is the version the caller read, if
/// it cares. Gives what `change` gave and the file as it is now.
pub fn update<T, E>(
    root: &Path,
    base: Option<&str>,
    change: impl FnOnce(&mut References) -> Result<T, E>,
) -> Result<(T, Doc), Refused<E>> {
    let failed = |what: &str, e: io::Error| Refused::Failed(format!("cannot {what} ({e}); {FILE} stays as it was"));
    let lock_path = crate::dataroot::state_path(root, "references.lock");
    if let Some(dir) = lock_path.parent() {
        fs::create_dir_all(dir).map_err(|e| failed("create the state folder", e))?;
    }
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .map_err(|e| failed("open the lock", e))?;
    lock.lock().map_err(|e| failed("take the lock", e))?;
    // the lock is released when `lock` is dropped, also on an early return
    let before = bytes(root).map_err(|e| failed(&format!("read {FILE}"), e))?;
    let doc = doc_of(&before).map_err(Refused::Unreadable)?;
    if base.is_some_and(|v| v != doc.version) {
        return Err(Refused::Stale(doc));
    }
    let mut refs = doc.refs;
    let done = change(&mut refs).map_err(Refused::Change)?;
    let text = refs.dump();
    if references::parse(&text).as_ref() != Ok(&refs) {
        return Err(Refused::Failed(format!("internal: {FILE} does not read back as intended; nothing was saved")));
    }
    if text.as_bytes() != before {
        let tmp = root.join(format!(".{FILE}.tmp"));
        let put = |mut file: File| file.write_all(text.as_bytes()).and_then(|()| file.sync_all());
        let written = File::create(&tmp).and_then(put).and_then(|()| fs::rename(&tmp, root.join(FILE)));
        if let Err(e) = written {
            let _ = fs::remove_file(&tmp);
            return Err(failed(&format!("save {FILE}"), e));
        }
    }
    Ok((done, Doc { version: version_of(text.as_bytes()), refs }))
}

// ---- What may be added ----

/// The work of the base that another one is.
#[derive(Debug, Clone, PartialEq)]
pub struct Duplicate {
    pub key: String,
    /// The folder of the paper; None for a Listed reference.
    pub paper: Option<String>,
    /// The same DOI; else the same title and year.
    pub same_doi: bool,
}

impl Duplicate {
    pub fn of(cards: &[Card], found: Found) -> Duplicate {
        let (same_doi, k) = match found {
            Found::Doi(k) => (true, k),
            Found::Likely(k) => (false, k),
        };
        let paper = k.paper.then(|| cards.iter().find(|c| c.key() == k.key).map(|c| c.folder.clone())).flatten();
        Duplicate { key: k.key.clone(), paper, same_doi }
    }
}

/// The papers, then the Listed references.
pub fn known_works(cards: &[Card], refs: &References) -> Vec<Known> {
    let mut known = references::known_papers(cards);
    known.extend(refs.known());
    known
}

/// The one of `known` that this work is, if any.
pub fn find<'a>(known: &'a [Known], r: &Reference) -> Option<Found<'a>> {
    references::find(known, r.doi().as_deref(), r.field("title").unwrap_or_default(), r.field("year"))
}

/// The work of the papers and the Listed references that this one is, if any.
pub fn duplicate_of(cards: &[Card], refs: &References, r: &Reference) -> Option<Duplicate> {
    let known = known_works(cards, refs);
    Some(Duplicate::of(cards, find(&known, r)?))
}

/// Why a work that the base already has is not added: one with the same DOI never, one with the same title and
/// year not before the user accepts it.
pub fn refused_duplicate(
    cards: &[Card],
    refs: &References,
    r: &Reference,
    accept_likely: bool,
) -> Option<(Duplicate, String)> {
    let found = duplicate_of(cards, refs, r).filter(|d| d.same_doi || !accept_likely)?;
    let owner = match &found.paper {
        Some(folder) => format!("the paper {folder}"),
        None => format!("the Listed reference {}", found.key),
    };
    let why = if found.same_doi {
        format!("nothing was added: it has the DOI of {owner}")
    } else {
        format!("it has the title and year of {owner}: add it anyway to keep both")
    };
    Some((found, why))
}

pub fn used_by_card(cards: &[Card], key: &str) -> bool {
    cards.iter().any(|c| c.key() == key)
}

pub fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || "_-:.+".contains(c))
}

/// These `(name, value)` as they are written in the file: white space collapsed, the empty ones left out. Err: why
/// one cannot be written.
pub fn fields_of<'a>(given: impl IntoIterator<Item = (&'a str, &'a str)>) -> Result<Vec<(String, String)>, String> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (given, value) in given {
        let name = given.trim().to_lowercase();
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            return Err(format!("'{given}' is no field name"));
        }
        let value = collapse_space(value.trim());
        if value.is_empty() {
            continue;
        }
        if !references::valid_value(&value) {
            return Err(format!("the braces of '{name}' do not match, or a backslash ends it"));
        }
        if out.iter().any(|(n, _)| *n == name) {
            return Err(format!("the field '{name}' is given twice"));
        }
        out.push((name, format!("{{{value}}}")));
    }
    Ok(out)
}

// ---- Crossref ----

/// Why Crossref gave no details.
#[derive(Debug, Clone, PartialEq)]
pub enum LookupError {
    /// The DOI is not on Crossref.
    NotFound(String),
    /// Crossref cannot be reached, or answered in error.
    Unreachable(String),
}

fn lookup_error(client: &crossref::Client, e: crossref::Error) -> LookupError {
    let message = client.redact(&e.message);
    if e.kind == ErrorKind::NotFound {
        LookupError::NotFound(message)
    } else {
        LookupError::Unreachable(message)
    }
}

fn text(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::Str(s) => Some(s.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|s| !s.is_empty()),
        Value::Int(i) => Some(i.to_string()),
        _ => None,
    }
}

/// `Family, Given and Family, Given`: Crossref's authors with the given names in full.
fn authors(trimmed: &Value) -> Option<String> {
    let names: Vec<String> = trimmed
        .get("authors")?
        .as_arr()?
        .iter()
        .filter_map(|a| match (text(a.get("family")), text(a.get("given")), text(a.get("name"))) {
            (Some(family), Some(given), _) => Some(format!("{family}, {given}")),
            (Some(family), None, _) => Some(family),
            (None, _, Some(name)) => Some(format!("{{{name}}}")),
            (None, Some(given), None) => Some(given),
            (None, None, None) => None,
        })
        .collect();
    Some(names.join(" and ")).filter(|a| !a.is_empty())
}

/// The reference a Crossref work record stands for, with no key. The type is the nearest of
/// [`references::TYPES`]; a detail Crossref does not give is left out, for the user to fill.
pub fn from_crossref(message: &Value) -> Reference {
    let w = crossref::trim_work(message);
    let kind = match text(w.get("type")).as_deref() {
        Some("journal-article") => "article",
        Some("book" | "monograph" | "edited-book" | "reference-book") => "book",
        Some("book-chapter" | "proceedings-article" | "reference-entry") => "incollection",
        Some("dissertation") => "phdthesis",
        Some("report") => "techreport",
        _ => "misc",
    };
    let container = match kind {
        "article" => "journal",
        "incollection" => "booktitle",
        _ => "",
    };
    let publisher = match kind {
        "phdthesis" => "school",
        "techreport" => "institution",
        _ => "publisher",
    };
    let mut fields: Vec<(&str, String)> = Vec::new();
    let mut put = |name: &'static str, value: Option<String>| {
        if let Some(v) = value {
            fields.push((name, v));
        }
    };
    put("title", text(w.get("title")));
    put("author", authors(&w));
    put("year", text(w.get("year")));
    put(container, text(w.get("container")));
    put("volume", text(w.get("volume")));
    put("number", text(w.get("issue")));
    put("pages", text(w.get("page")));
    put(publisher, text(w.get("publisher")));
    put("doi", text(w.get("DOI")));
    put("url", text(w.get("URL")));
    let pairs: Vec<(&str, &str)> = fields.iter().map(|(n, v)| (*n, v.as_str())).collect();
    Reference::new("", kind, &pairs)
}

/// The details Crossref has of a DOI, as a reference with no key.
pub fn lookup(ctx: &crossref::Context, doi: &str) -> Result<Reference, LookupError> {
    let mut client = ctx.client(Box::new(|_| {}));
    client.work(doi, ctx.cache).map(|message| from_crossref(&message)).map_err(|e| lookup_error(&client, e))
}

/// A work Crossref found for a title or an author.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub doi: String,
    pub title: Option<String>,
    pub year: Option<String>,
    pub first_author: Option<String>,
    pub container: Option<String>,
}

/// At most `rows` works Crossref finds for `query`, best first; those without a DOI are left out.
pub fn search(ctx: &crossref::Context, query: &str, rows: u32) -> Result<Vec<Candidate>, LookupError> {
    let mut client = ctx.client(Box::new(|_| {}));
    let items =
        client.search(query, rows, Some(crossref::SEARCH_SELECT), ctx.cache).map_err(|e| lookup_error(&client, e))?;
    Ok(items
        .iter()
        .map(crossref::trim_candidate)
        .filter_map(|c| {
            Some(Candidate {
                doi: text(c.get("DOI"))?,
                title: text(c.get("title")),
                year: text(c.get("year")),
                first_author: text(c.get("first_author")),
                container: text(c.get("container")),
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::Arc;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("merlit-references-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn add(root: &Path, base: Option<&str>, key: &str) -> Result<Doc, Refused<String>> {
        update(root, base, |refs| refs.add(Reference::new(key, "misc", &[("title", key)]))).map(|(_, doc)| doc)
    }

    #[test]
    fn a_change_is_saved_and_an_old_version_is_refused_with_the_new_content() {
        let root = tmp("stale");
        let first = read(&root).unwrap();
        assert!(first.refs.list().is_empty());
        let one = add(&root, Some(&first.version), "a_1").unwrap();
        assert_eq!(read(&root).unwrap(), one);
        // the file changes by hand: a save from the version read before is refused and changes nothing
        let by_hand = format!("{}% typed by hand\n", fs::read_to_string(root.join(FILE)).unwrap());
        fs::write(root.join(FILE), &by_hand).unwrap();
        match add(&root, Some(&one.version), "b_2") {
            Err(Refused::Stale(now)) => {
                assert_eq!((now.version, now.refs.list().len()), (version_of(by_hand.as_bytes()), 1))
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(fs::read_to_string(root.join(FILE)).unwrap(), by_hand);
        // a refused change and an unusable file change nothing either
        assert!(matches!(add(&root, None, "a_1"), Err(Refused::Change(_))));
        fs::write(root.join(FILE), "@article{k, title={x}").unwrap();
        assert!(matches!(add(&root, None, "c_3"), Err(Refused::Unreadable(_))));
        assert_eq!(fs::read_to_string(root.join(FILE)).unwrap(), "@article{k, title={x}");
        assert!(!root.join(format!(".{FILE}.tmp")).exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn writers_at_once_lose_no_entry() {
        let root = Arc::new(tmp("race"));
        let threads: Vec<_> = (0..4)
            .map(|t| {
                let root = root.clone();
                std::thread::spawn(move || (0..10).for_each(|n| drop(add(&root, None, &format!("k_{t}_{n}")).unwrap())))
            })
            .collect();
        threads.into_iter().for_each(|t| t.join().unwrap());
        assert_eq!(read(&root).unwrap().refs.list().len(), 40);
        let _ = fs::remove_dir_all(&*root);
    }

    #[test]
    fn a_crossref_record_becomes_a_reference_with_full_given_names() {
        let record = Value::parse(
            r#"{"DOI": "10.1/x", "type": "journal-article", "title": ["A  title"], "container-title": ["J. Test"],
                "author": [{"family": "Doe", "given": "Jane Q."}, {"name": "The Consortium"}],
                "issued": {"date-parts": [[2020, 5]]}, "volume": "3", "issue": "2", "page": "1-9", "publisher": "P"}"#,
        )
        .unwrap();
        let r = from_crossref(&record);
        assert_eq!(r.kind, "article");
        let field = |n: &str| r.field(n).map(str::to_string);
        assert_eq!(field("author").as_deref(), Some("Doe, Jane Q. and {The Consortium}"));
        assert_eq!(
            (field("title").as_deref(), field("journal").as_deref(), field("year").as_deref()),
            (Some("A title"), Some("J. Test"), Some("2020"))
        );
        assert_eq!(
            (field("number").as_deref(), field("pages").as_deref(), field("doi").as_deref()),
            (Some("2"), Some("1-9"), Some("10.1/x"))
        );
        assert!(r.missing().is_empty());
        let thesis =
            from_crossref(&Value::parse(r#"{"type": "dissertation", "title": ["T"], "publisher": "U"}"#).unwrap());
        assert_eq!((thesis.kind.as_str(), thesis.field("school")), ("phdthesis", Some("U")));
        assert_eq!(thesis.missing(), ["author", "year"]);
    }
}
