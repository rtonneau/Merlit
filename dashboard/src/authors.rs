//! Authors of the base, write side: `authors.toml` (the author details, ADR 0004) and the
//! `authors:` line of the cards. The read side is the core's (`literarthur_core::authors`, through a
//! `DiskSource`): the author list from the cards and `library.bib`, by the same rule as the
//! `authors` table of records.sqlite, and the parser of `authors.toml`. A write ends with the step
//! `db`, `literarthur build db` run in-process; a test here compares the list's rule with the
//! committed `records.sql`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use literarthur_core::authors::{card_authors, list_with, parse, CardAuthors};
pub use literarthur_core::authors::{normalise, AuthorInfo, Entry, FIELDS, FILE};
use literarthur_core::frontmatter::{self, Value};
use literarthur_core::pytext;
use literarthur_core::tags::CardRef;

use crate::cardmeta::{self, Builder};
use crate::source::DiskSource;

// ---- authors.toml: the author details (ADR 0004; tools/base/authors.py is the reference) ----

/// authors.py `HEADER`, byte for byte.
const HEADER: &str = "# Author details: one [\"Surname I.\"] table per author, the name as the cards write it.\n\
# Fields (all optional): full_name, orcid, orcid_source, affiliation, affiliation_source, email.\n\
# *_source is crossref, openalex or manual. Edit here or in the Dashboard Authors view;\n\
# `python tools/base/build.py db` copies full_name, orcid, affiliation and email into records.sql.\n";

const SOURCES: [&str; 3] = ["crossref", "openalex", "manual"];
/// Longest value the editor accepts (characters).
const MAX_VALUE: usize = 300;

/// authors.py `_quote`: a TOML basic string written as `json.dumps(text, ensure_ascii=False)`
/// does, with U+007F as `\u007f`.
fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// authors.py `dump`: the header, then the entries sorted by name, fields in `FIELDS` order, empty
/// fields and empty entries left out. The same details give the same bytes as Python writes.
pub fn render(details: &BTreeMap<String, Entry>) -> String {
    let mut out = String::from(HEADER);
    for (name, e) in details {
        let lines: Vec<String> =
            FIELDS.iter().filter(|f| !e.get(f).is_empty()).map(|f| format!("{f} = {}", quote(e.get(f)))).collect();
        if !lines.is_empty() {
            out.push_str(&format!("\n[{}]\n{}\n", quote(name), lines.join("\n")));
        }
    }
    out
}

#[derive(Debug)]
pub enum AuthorError {
    NotFound,
    /// Per-field problems; nothing was written.
    Invalid(Vec<(String, String)>),
    /// Refused (an Ingest run is live, the author is used by a card); nothing was written.
    Conflict(String),
    /// A rename onto an existing name: needs `merge: true`, or is refused when `can_merge` is false.
    Merge(Box<MergePreview>),
    /// authors.toml cannot be read; fix it by hand first. Nothing was written.
    Unreadable(String),
    /// Reading, writing or the rebuild failed; the files were put back.
    Failed(String),
}

/// What merging `from` into the existing author `into` would give.
#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Debug, Serialize, PartialEq)]
pub struct MergePreview {
    pub from: String,
    pub into: String,
    /// False when both have different ORCIDs or e-mails: no override.
    pub can_merge: bool,
    pub conflicts: Vec<MergeField>,
    /// One row per field: both values and what the merge keeps (the target's non-empty field wins).
    pub fields: Vec<MergeField>,
    /// Cards whose `authors:` line the merge rewrites.
    pub cards: Vec<CardRef>,
}

#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Debug, Serialize, PartialEq)]
pub struct MergeField {
    pub field: String,
    pub from: String,
    pub into: String,
    pub result: String,
}

fn load_strict(root: &Path) -> Result<BTreeMap<String, Entry>, AuthorError> {
    let bad = |why: String| AuthorError::Unreadable(format!("{FILE}: {why}; fix it by hand first, nothing was written"));
    match fs::read(root.join(FILE)) {
        Ok(b) => parse(&String::from_utf8(b).map_err(|_| bad("not UTF-8".into()))?).map_err(bad),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(AuthorError::Failed(format!("cannot read {FILE}: {e}"))),
    }
}

// ---- validation, as authors.py `validate` ----

/// ISO 7064 mod 11-2 check character of the first fifteen digits.
fn orcid_checksum(digits15: &[u32]) -> char {
    let total = digits15.iter().fold(0, |t, d| (t + d) * 2);
    match (12 - total % 11) % 11 {
        10 => 'X',
        r => char::from_digit(r, 10).unwrap_or('0'),
    }
}

/// `dddd-dddd-dddd-dddX` with a correct checksum; Err says which rule failed.
pub fn check_orcid(v: &str) -> Result<(), String> {
    let b: Vec<char> = v.chars().collect();
    let shape = b.len() == 19
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 9 | 14 => *c == '-',
            18 => c.is_ascii_digit() || *c == 'X',
            _ => c.is_ascii_digit(),
        });
    if !shape {
        return Err(format!("orcid '{v}' is not of the form dddd-dddd-dddd-dddX"));
    }
    let digits: Vec<u32> = b[..18].iter().filter_map(|c| c.to_digit(10)).collect();
    if orcid_checksum(&digits) == b[18] {
        Ok(())
    } else {
        Err(format!("orcid '{v}' has a wrong checksum"))
    }
}

/// `local@domain.tld`, no white space, as authors.py `EMAIL_RE`.
pub fn check_email(v: &str) -> Result<(), String> {
    let ok = !v.contains(char::is_whitespace)
        && v.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty() && !domain.contains('@') && domain.rfind('.').is_some_and(|d| d > 0 && d + 1 < domain.len())
        });
    if ok {
        Ok(())
    } else {
        Err(format!("email '{v}' is not of the form local@domain.tld"))
    }
}

fn check_text(v: &str) -> Result<(), String> {
    if v.chars().any(char::is_control) {
        Err("one line of plain text".into())
    } else if v.chars().count() > MAX_VALUE {
        Err(format!("at most {MAX_VALUE} characters"))
    } else {
        Ok(())
    }
}

/// Problem with a new value of `field`, if any (an empty value is always fine: it clears).
fn check_field(field: &str, v: &str) -> Option<String> {
    if v.is_empty() {
        return None;
    }
    check_text(v).err().or_else(|| match field {
        "orcid" => check_orcid(v).err(),
        "email" => check_email(v).err(),
        _ => None,
    })
}

/// A card author name that can be written into an `authors: [..]` line.
fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        Err("the name is empty".into())
    } else if name.contains([',', '[', ']', '"', '\'', '#', '\n', '\r']) {
        Err(format!("'{name}': a name may not hold , [ ] quotes or #"))
    } else if name.chars().count() > MAX_VALUE {
        Err(format!("at most {MAX_VALUE} characters"))
    } else {
        Ok(())
    }
}

// ---- writes ----

/// The outcome of a write.
#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Debug, Serialize)]
pub struct AuthorsWritten {
    /// Every author after the write (as `list`).
    pub authors: Vec<AuthorInfo>,
    /// The author written, under its final name; None after a delete or an accept.
    pub author: Option<AuthorInfo>,
    /// Cards whose `authors:` line was rewritten.
    pub changed: Vec<CardRef>,
}

/// The request body of a save.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Update {
    /// A new name: a rename (or a merge, when that name exists).
    pub name: Option<String>,
    /// A field that is absent stays as it is; "" clears it.
    pub full_name: Option<String>,
    pub orcid: Option<String>,
    pub affiliation: Option<String>,
    pub email: Option<String>,
    /// Confirm a merge into an existing author.
    #[serde(default)]
    pub merge: bool,
}

impl Update {
    /// The new name this save gives the author `name`: a rename, or a merge when it exists.
    pub fn new_name(&self, name: &str) -> Option<String> {
        let current = normalise(name);
        self.name.as_deref().map(normalise).filter(|n| *n != current)
    }
}

/// One accepted proposal of `authors.py fetch` (extra fields of the proposal are ignored).
#[derive(Debug, serde::Deserialize)]
pub struct Accepted {
    pub name: String,
    pub field: String,
    pub proposed: String,
    #[serde(default)]
    pub source: String,
}

fn guard(live: bool) -> Result<(), AuthorError> {
    if live {
        Err(AuthorError::Conflict(
            "an Ingest run is live; it rebuilds INDEX.md and library.bib too. Edit the authors when it has ended.".into(),
        ))
    } else {
        Ok(())
    }
}

/// `target` with its empty fields filled from `from` (a source field goes with its value), the
/// field rows of the preview, and the fields in conflict (both non-empty ORCIDs or e-mails that differ).
fn merge_entries(from: &Entry, target: &Entry) -> (Entry, Vec<MergeField>, Vec<MergeField>) {
    let mut merged = target.clone();
    for (value, source) in [("orcid", "orcid_source"), ("affiliation", "affiliation_source")] {
        if target.get(value).is_empty() {
            merged.set(value, from.get(value).to_string());
            merged.set(source, from.get(source).to_string());
        }
    }
    for f in ["full_name", "email"] {
        if target.get(f).is_empty() {
            merged.set(f, from.get(f).to_string());
        }
    }
    let row = |f: &str| MergeField {
        field: f.to_string(),
        from: from.get(f).to_string(),
        into: target.get(f).to_string(),
        result: merged.get(f).to_string(),
    };
    let fields = ["full_name", "orcid", "affiliation", "email"].into_iter().map(row).collect();
    let conflicts = ["orcid", "email"]
        .into_iter()
        .filter(|f| !from.get(f).is_empty() && !target.get(f).is_empty() && from.get(f) != target.get(f))
        .map(row)
        .collect();
    (merged, fields, conflicts)
}

/// One card whose `authors:` line changes, with its text before the change.
struct CardEdit {
    path: PathBuf,
    bytes: Vec<u8>,
    who: CardRef,
    before: Vec<u8>,
}

/// What an author rename or merge would write, without writing it (a Confirm request shows it and
/// checks it again before it runs): the cards whose `authors:` line changes, what a merge keeps,
/// and the current bytes of authors.toml and of those cards (None: the file is missing).
#[derive(Debug)]
pub struct Planned {
    pub cards: Vec<CardRef>,
    pub merge: Option<MergePreview>,
    pub files: Vec<(PathBuf, Option<Vec<u8>>)>,
}

/// What `update` writes: the details, the card edits, the name shown after, what a merge keeps.
struct UpdatePlan {
    details: BTreeMap<String, Entry>,
    edits: Vec<CardEdit>,
    shown: String,
    merge: Option<MergePreview>,
}

/// The cards listing `old` (names compared whitespace-collapsed), rewritten on their `authors:`
/// line only with `new` in its place, in folder order. The cards are those of the author list
/// (`cards`, from [`card_authors`]), read as it reads them (check.py's reader): a card the list
/// leaves out (a BOM, no key, an `authors:` that is not a list) is left out here too. A listed card
/// that cannot be rewritten, or does not read back with `new` in place and every other field
/// unchanged, refuses the whole change (nothing is saved).
fn plan_cards(root: &Path, cards: &[CardAuthors], old: &str, new: &str) -> Result<Vec<CardEdit>, AuthorError> {
    let mut listing: Vec<(&String, &String)> = cards
        .iter()
        .filter(|(_, _, names)| names.iter().any(|(n, _)| n == old))
        .map(|(key, folder, _)| (folder, key))
        .collect();
    listing.sort();
    let read = |text: &str| frontmatter::parse_check(&pytext::universal_newlines(text));
    let mut out = vec![];
    for (folder, key) in listing {
        let refuse = |why: String| AuthorError::Failed(format!("{folder}/card.md lists {old} but {why}; nothing saved"));
        let path = root.join("papers").join(folder).join("card.md");
        let before = fs::read(&path).map_err(|e| refuse(format!("cannot be read: {e}")))?;
        let doc = String::from_utf8(before.clone()).map_err(|_| refuse("is not UTF-8 text".into()))?;
        let fm = read(&doc).ok_or_else(|| refuse("its frontmatter no longer reads".into()))?;
        let Some(Value::List(names)) = fm.get("authors") else {
            return Err(refuse("its authors line is no longer a list".into()));
        };
        let new_names: Vec<String> =
            names.iter().map(|n| if normalise(n) == old { new.to_string() } else { n.clone() }).collect();
        let new_doc =
            cardmeta::rewrite_list(&doc, "authors", &new_names).map_err(|e| refuse(format!("cannot be rewritten: {e}")))?;
        let reads_back = read(&new_doc).is_some_and(|new_fm| {
            new_fm.len() == fm.len()
                && new_fm.get("authors") == Some(&Value::List(new_names))
                && fm.iter().all(|(n, v)| n == "authors" || new_fm.get(n) == Some(v))
        });
        if !reads_back {
            return Err(refuse("does not read back as intended once rewritten".into()));
        }
        let who = CardRef { key: key.clone(), folder: folder.clone() };
        out.push(CardEdit { path, bytes: new_doc.into_bytes(), who, before });
    }
    Ok(out)
}

/// Write authors.toml (when its text changes) and the edited cards, then rebuild (`index`, `bib`
/// and `db` when cards changed, `db` alone otherwise; `db` runs in-process, see
/// [`cardmeta::write_and_run`]); everything is put back on failure.
fn commit(
    root: &Path,
    builder: &Builder,
    details: &BTreeMap<String, Entry>,
    cards: Vec<CardEdit>,
    shown: Option<&str>,
) -> Result<AuthorsWritten, AuthorError> {
    let text = render(details);
    // The file must read back as the details we mean.
    if parse(&text).as_ref() != Ok(details) {
        return Err(AuthorError::Failed("internal: authors.toml does not read back as intended; nothing saved".into()));
    }
    let existing = fs::read_to_string(root.join(FILE)).ok();
    let toml_changes = match &existing {
        Some(old) => *old != text,
        None => !details.is_empty(),
    };
    let mut files = vec![];
    if toml_changes {
        files.push((root.join(FILE), text.into_bytes()));
    }
    let mut changed = vec![];
    let with_cards = !cards.is_empty();
    for c in cards {
        files.push((c.path, c.bytes));
        changed.push(c.who);
    }
    if !files.is_empty() {
        let mut steps: Vec<Vec<String>> = vec![];
        if with_cards {
            steps.push(vec!["index".into()]);
            steps.push(vec!["bib".into()]);
        }
        steps.push(vec!["db".into()]);
        cardmeta::write_and_run(root, builder, &files, &steps).map_err(AuthorError::Failed)?;
    }
    let authors = literarthur_core::authors::list(&DiskSource::new(root));
    let author = shown.and_then(|n| authors.iter().find(|a| a.name == n)).cloned();
    Ok(AuthorsWritten { authors, author, changed })
}

/// Save the details of `name`, and rename it when the body carries another name (the `authors:` line
/// of every card using it is rewritten). A rename onto an existing author needs `merge: true`: the
/// target's non-empty fields win, its empty ones are filled; two different ORCIDs or e-mails refuse
/// the merge. A changed ORCID or affiliation gets the source `manual`.
pub fn update(root: &Path, builder: &Builder, live: bool, name: &str, body: &Update) -> Result<AuthorsWritten, AuthorError> {
    guard(live)?;
    let plan = plan_update(root, name, body)?;
    commit(root, builder, &plan.details, plan.edits, Some(&plan.shown))
}

/// What renaming `name` to `new` (a merge with `merge` when `new` exists) would write, refused as
/// `update` would refuse it. A name that is the author's own already is refused: nothing to rename.
pub fn preview_rename(root: &Path, live: bool, name: &str, new: &str, merge: bool) -> Result<Planned, AuthorError> {
    guard(live)?;
    let body = Update { name: Some(new.to_string()), merge, ..Update::default() };
    if body.new_name(name).is_none() {
        let why = format!("'{}' is the name of the author already: nothing to rename", normalise(name));
        return Err(AuthorError::Invalid(vec![("name".into(), why)]));
    }
    let plan = plan_update(root, name, &body)?;
    let mut files = vec![(root.join(FILE), fs::read(root.join(FILE)).ok())];
    let mut cards = vec![];
    for c in plan.edits {
        files.push((c.path, Some(c.before)));
        cards.push(c.who);
    }
    Ok(Planned { cards, merge: plan.merge, files })
}

/// The details and card edits of `update`.
fn plan_update(root: &Path, name: &str, body: &Update) -> Result<UpdatePlan, AuthorError> {
    let name = normalise(name);
    let mut details = load_strict(root)?;
    let cards = card_authors(&DiskSource::new(root));
    let listed = list_with(&cards, &details);
    let known = |n: &str| listed.iter().any(|a| a.name == n);
    let Some(current) = listed.iter().find(|a| a.name == name) else {
        return Err(AuthorError::NotFound);
    };
    let mut entry = details.get(&name).cloned().unwrap_or_default();
    // the full name as shown: authors.toml's, else the one derived from library.bib
    let shown_full = current.full_name.clone().unwrap_or_default();
    let mut problems: Vec<(String, String)> = vec![];
    for (field, value) in [
        ("full_name", &body.full_name),
        ("orcid", &body.orcid),
        ("affiliation", &body.affiliation),
        ("email", &body.email),
    ] {
        let Some(v) = value else { continue };
        let v = v.trim();
        let v = field_case(field, v);
        if let Some(p) = check_field(field, &v) {
            problems.push((field.to_string(), p));
            continue;
        }
        let before = if field == "full_name" { shown_full.as_str() } else { entry.get(field) };
        if v == before {
            continue;
        }
        entry.set(field, v.clone());
        if field == "orcid" || field == "affiliation" {
            entry.set(&format!("{field}_source"), if v.is_empty() { String::new() } else { "manual".into() });
        }
    }
    let new_name = body.new_name(&name);
    if let Some(n) = &new_name {
        if let Err(p) = check_name(n) {
            problems.push(("name".into(), p));
        }
    }
    if !problems.is_empty() {
        return Err(AuthorError::Invalid(problems));
    }
    let Some(new) = new_name else {
        if entry.is_empty() {
            details.remove(&name);
        } else {
            details.insert(name.clone(), entry);
        }
        return Ok(UpdatePlan { details, edits: vec![], shown: name, merge: None });
    };
    let edits = plan_cards(root, &cards, &name, &new)?;
    let mut merge = None;
    if known(&new) {
        let target = details.get(&new).cloned().unwrap_or_default();
        let (merged, fields, conflicts) = merge_entries(&entry, &target);
        let preview = MergePreview {
            from: name.clone(),
            into: new.clone(),
            can_merge: conflicts.is_empty(),
            conflicts,
            fields,
            cards: edits.iter().map(|c| c.who.clone()).collect(),
        };
        if !preview.can_merge || !body.merge {
            return Err(AuthorError::Merge(Box::new(preview)));
        }
        merge = Some(preview);
        entry = merged;
    }
    details.remove(&name);
    if !entry.is_empty() {
        details.insert(new.clone(), entry);
    }
    Ok(UpdatePlan { details, edits, shown: new, merge })
}

/// Remove the details of `name` from authors.toml; refused while a card lists the name.
pub fn remove(root: &Path, builder: &Builder, live: bool, name: &str) -> Result<AuthorsWritten, AuthorError> {
    guard(live)?;
    let name = normalise(name);
    let mut details = load_strict(root)?;
    let papers = card_authors(&DiskSource::new(root)).iter().filter(|(_, _, names)| names.iter().any(|(n, _)| *n == name)).count();
    if papers > 0 {
        return Err(AuthorError::Conflict(format!(
            "'{name}' is used by {papers} paper(s); rename or merge the author, or clear its fields, instead"
        )));
    }
    if details.remove(&name).is_none() {
        return Err(AuthorError::NotFound);
    }
    commit(root, builder, &details, vec![], None)
}

/// Write accepted proposals of `authors.py fetch` (orcid, affiliation, full_name) with their source;
/// all or nothing.
pub fn accept(root: &Path, builder: &Builder, live: bool, rows: &[Accepted]) -> Result<AuthorsWritten, AuthorError> {
    guard(live)?;
    let mut details = load_strict(root)?;
    let listed = list_with(&card_authors(&DiskSource::new(root)), &details);
    let mut problems: Vec<(String, String)> = vec![];
    let mut seen: Vec<(String, String)> = vec![];
    if rows.is_empty() {
        problems.push(("proposals".into(), "nothing to accept".into()));
    }
    for (i, r) in rows.iter().enumerate() {
        let name = normalise(&r.name);
        let mut bad = |what: &str, why: String| problems.push((format!("proposals[{i}].{what}"), why));
        if !listed.iter().any(|a| a.name == name) {
            bad("name", format!("no such author '{name}'"));
        }
        if !["orcid", "affiliation", "full_name"].contains(&r.field.as_str()) {
            bad("field", format!("'{}' cannot be accepted (orcid, affiliation or full_name)", r.field));
        }
        let proposed = r.proposed.trim();
        if proposed.is_empty() {
            bad("proposed", "empty".into());
        } else if let Some(p) = check_field(&r.field, &field_case(&r.field, proposed)) {
            bad("proposed", p);
        }
        if r.field != "full_name" && !SOURCES.contains(&r.source.as_str()) {
            bad("source", format!("not one of {}", SOURCES.join(", ")));
        }
        let id = (name, r.field.clone());
        if seen.contains(&id) {
            bad("field", format!("'{}' of '{}' is accepted twice", id.1, id.0));
        }
        seen.push(id);
    }
    if !problems.is_empty() {
        return Err(AuthorError::Invalid(problems));
    }
    for r in rows {
        let entry = details.entry(normalise(&r.name)).or_default();
        entry.set(&r.field, field_case(&r.field, r.proposed.trim()));
        if r.field != "full_name" {
            entry.set(&format!("{}_source", r.field), r.source.clone());
        }
    }
    commit(root, builder, &details, vec![], None)
}

/// An ORCID's check character is `X`, never `x`; other fields are kept as typed.
fn field_case(field: &str, v: &str) -> String {
    if field == "orcid" {
        v.to_uppercase()
    } else {
        v.to_string()
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn repo_root() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
    }

    /// The SQL literals of `INSERT INTO authors (...) VALUES (a, b, ...);`: NULL or 'text' (`''` is a quote).
    fn sql_values(rest: &str) -> Vec<Option<String>> {
        let rest = rest.strip_suffix(");").unwrap();
        let c: Vec<char> = rest.chars().collect();
        let (mut out, mut i) = (vec![], 0);
        while i < c.len() {
            if c[i] == '\'' {
                let mut text = String::new();
                i += 1;
                loop {
                    if c[i] == '\'' {
                        if c.get(i + 1) == Some(&'\'') {
                            text.push('\'');
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    text.push(c[i]);
                    i += 1;
                }
                out.push(Some(text));
            } else {
                assert!(c[i..].iter().collect::<String>().starts_with("NULL"), "{rest}");
                out.push(None);
                i += 4;
            }
            assert!(i >= c.len() || (c[i] == ',' && c[i + 1] == ' '), "{rest}");
            i += 2;
        }
        out
    }

    /// The `authors` rows of the committed records.sql (as `build db` wrote them) against the list:
    /// name, full name, ORCID, affiliation and e-mail of every author a card lists.
    #[test]
    fn agrees_with_records_sql_on_the_real_repo() {
        let root = repo_root();
        let sql = fs::read_to_string(root.join("records.sql")).unwrap();
        let mut want: Vec<Vec<Option<String>>> = vec![];
        for line in sql.lines() {
            let Some(rest) = line.strip_prefix("INSERT INTO authors (name, full_name, orcid, affiliation, email) VALUES (") else {
                continue;
            };
            let row = sql_values(rest);
            assert_eq!(row.len(), 5, "{line}");
            want.push(row);
        }
        assert!(want.len() > 50, "only {} authors in records.sql", want.len());
        // records.sql has a row per name a card lists, none for an authors.toml entry no card lists
        let got: Vec<Vec<Option<String>>> = literarthur_core::authors::list(&DiskSource::new(&root))
            .into_iter()
            .filter(|a| a.used)
            .map(|a| vec![Some(a.name), a.full_name, a.orcid, a.affiliation, a.email])
            .collect();
        assert_eq!(got, want);
        let find = |n: &str| got.iter().find(|a| a[0].as_deref() == Some(n)).unwrap()[1].clone();
        assert_eq!(find("da Silva G."), Some("da Silva, Gabriel".to_string()));
        assert_eq!(find("Jay-Gerin J.-P."), Some("Jay-Gerin, Jean-Paul".to_string()));
    }

    fn entry(full_name: &str, orcid: &str, orcid_source: &str, affiliation: &str, email: &str) -> Entry {
        Entry {
            full_name: full_name.into(),
            orcid: orcid.into(),
            orcid_source: orcid_source.into(),
            affiliation: affiliation.into(),
            affiliation_source: if affiliation.is_empty() { "" } else { "openalex" }.into(),
            email: email.into(),
        }
    }

    #[test]
    fn orcid_and_email_rules_are_the_python_ones() {
        assert!(check_orcid("0000-0002-1825-0097").is_ok());
        assert!(check_orcid("0000-0002-1694-233X").is_ok());
        assert!(check_orcid("0000-0002-1825-0098").unwrap_err().contains("checksum"));
        assert!(check_orcid("0000-0002-1825-009").unwrap_err().contains("form"));
        assert!(check_orcid("0000-0002-1694-233x").is_err());
        assert!(check_orcid("https://orcid.org/0000-0002-1825-0097").is_err());
        assert!(check_email("a.b@example.org").is_ok());
        for bad in ["a@b", "a b@c.d", "@c.d", "a@@c.d", "a@c.", "a@.c", "plain"] {
            assert!(check_email(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_file_layout_is_sorted_ordered_and_quoted() {
        let mut d = BTreeMap::new();
        d.insert("Zed Z.".to_string(), entry("Zed, Zoe", "", "", "", ""));
        d.insert(
            "Cui J.".to_string(),
            entry("Cui, Junkui", "0000-0002-1825-0097", "crossref", "Univ. \"X\", C:\\lab\tó\u{7f}\u{1}", "j@x.org"),
        );
        d.insert("Empty E.".to_string(), Entry::default());
        let text = render(&d);
        assert!(text.starts_with("# Author details: one [\"Surname I.\"] table per author"));
        let want_tail = "\n[\"Cui J.\"]\nfull_name = \"Cui, Junkui\"\norcid = \"0000-0002-1825-0097\"\norcid_source = \"crossref\"\n\
affiliation = \"Univ. \\\"X\\\", C:\\\\lab\\tó\\u007f\\u0001\"\naffiliation_source = \"openalex\"\nemail = \"j@x.org\"\n\
\n[\"Zed Z.\"]\nfull_name = \"Zed, Zoe\"\n";
        assert!(text.ends_with(want_tail), "{text}");
        // it reads back, and the empty entry is gone
        let mut want = d.clone();
        want.remove("Empty E.");
        assert_eq!(parse(&text).unwrap(), want);
        assert_eq!(render(&parse(&text).unwrap()), text);
    }

    /// Rust and `authors.py dump` write the same bytes for the same details.
    #[test]
    fn the_file_bytes_equal_what_authors_py_dump_writes() {
        let mut d = BTreeMap::new();
        d.insert(
            "Müller K.".to_string(),
            entry("Müller, Karl-Ĥ.", "0000-0002-1694-233X", "manual", "Ünï, \\ \"q\" \u{8}\u{c}\r\n\u{1f}\u{7f}\u{2028}", "k.m@uni.example"),
        );
        d.insert("Cui J.".to_string(), entry("Cui, Junkui", "", "", "日本語 Univ.", ""));
        d.insert("O'Brien P.".to_string(), entry("", "0000-0002-1825-0097", "openalex", "", "p@o.ie"));
        d.insert("A. B.".to_string(), entry("", "", "", "", "a@b.co"));
        let json = serde_json::to_string(
            &d.iter()
                .map(|(n, e)| {
                    (n.clone(), FIELDS.iter().map(|f| (f.to_string(), e.get(f).to_string())).collect::<BTreeMap<_, _>>())
                })
                .collect::<BTreeMap<_, _>>(),
        )
        .unwrap();
        let script = "import sys, json\nsys.path.insert(0, sys.argv[1])\nimport authors\nsys.stdout.buffer.write(authors.dump(json.loads(sys.stdin.buffer.read().decode('utf-8'))).encode('utf-8'))\n";
        let mut child = std::process::Command::new("python")
            .args(["-c", script])
            .arg(repo_root().join("tools/base"))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("python");
        std::io::Write::write_all(child.stdin.as_mut().unwrap(), json.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        assert_eq!(String::from_utf8(out.stdout).unwrap(), render(&d));
    }
}
