//! Authors of the base, from the cards and `library.bib`, by the same rule as the `authors`
//! table of records.sqlite (`tools/base/build.py`: `card_authors`, and `records.build_db`):
//!
//! - a name is the card's "Surname I." form, trimmed and with inner whitespace collapsed;
//!   variants are never merged;
//! - its full name is the bib author "Surname, Given" at the same position, when that author's
//!   surname equals the card's (diacritics, case and non-alphanumerics ignored);
//! - when papers give different full names for one name, the longest wins, then the
//!   alphabetically first.
//!
//! Read-only; the dashboard has no sqlite dependency, so the rule is mirrored here and a test
//! compares it with `records.sql`.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::cardmeta::{self, Builder};
use crate::frontmatter::{self, Value};
use crate::tags::CardRef;

/// A card author as the database stores it: trimmed, inner whitespace collapsed.
pub fn normalise(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Diacritics removed from the letters the base is likely to meet (what NFKD + dropping the
/// combining marks gives in Python).
const BASES: [(&str, &str); 22] = [
    ("àáâãäåāăąǎ", "a"),
    ("çćĉċč", "c"),
    ("ďđ", "d"),
    ("èéêëēĕėęě", "e"),
    ("ĝğġģ", "g"),
    ("ĥħ", "h"),
    ("ìíîïĩīĭįıǐ", "i"),
    ("ĵ", "j"),
    ("ķ", "k"),
    ("ĺļľŀł", "l"),
    ("ñńņňŉ", "n"),
    ("òóôõöøōŏőǒ", "o"),
    ("ŕŗř", "r"),
    ("śŝşš", "s"),
    ("ţťŧ", "t"),
    ("ùúûüũūŭůűųǔ", "u"),
    ("ŵ", "w"),
    ("ýÿŷ", "y"),
    ("źżž", "z"),
    ("ß", "ss"),
    ("æ", "ae"),
    ("œ", "oe"),
];

fn fold_char(c: char, out: &mut String) {
    for l in c.to_lowercase() {
        match BASES.iter().find(|(set, _)| set.contains(l)) {
            Some((_, base)) => out.push_str(base),
            None if l.is_alphanumeric() => out.push(l),
            None => {}
        }
    }
}

/// Surname for comparing: diacritics, case, braces, spaces and punctuation ignored.
fn fold(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        fold_char(c, &mut out);
    }
    out
}

/// `J.`, `J`, `J.-P.`, `J-P`, `JP.`-style tokens: one letter (with an optional dot and an
/// optional `-` second initial), or two or more `X.` pairs.
fn is_initials(token: &str) -> bool {
    let c: Vec<char> = token.chars().collect();
    let letter = |i: usize| c.get(i).is_some_and(|ch| ch.is_alphabetic());
    let dot = |i: usize| c.get(i) == Some(&'.');
    // one letter, optional dot, optional "-letter" with optional dot
    if letter(0) {
        let mut i = 1;
        if dot(i) {
            i += 1;
        }
        if c.get(i) == Some(&'-') && letter(i + 1) {
            i += 2;
            if dot(i) {
                i += 1;
            }
        }
        if i == c.len() {
            return true;
        }
    }
    // two or more "X." pairs
    c.len() >= 4 && c.len().is_multiple_of(2) && c.chunks(2).all(|p| p[0].is_alphabetic() && p[1] == '.')
}

/// 'da Silva G.' -> 'da Silva': the card name without its trailing initials.
fn card_surname(name: &str) -> String {
    let mut parts: Vec<&str> = name.split_whitespace().collect();
    while parts.len() > 1 && is_initials(parts[parts.len() - 1]) {
        parts.pop();
    }
    parts.join(" ")
}

/// [(surname, 'Surname, Given' as in the bib)] of a bib author value, delimiters and braces removed.
fn bib_authors(raw: &str) -> Vec<(String, String)> {
    let v = raw.trim();
    let v = v.strip_prefix(['{', '"']).unwrap_or(v);
    let v = v.strip_suffix(['}', '"']).unwrap_or(v);
    let mut parts: Vec<Vec<&str>> = vec![vec![]];
    for w in v.split_whitespace() {
        if w == "and" {
            parts.push(vec![]);
        } else {
            parts.last_mut().unwrap().push(w);
        }
    }
    let mut out = vec![];
    for words in parts {
        let part = words.join(" ").replace(['{', '}'], "");
        let part = normalise(&part);
        if part.is_empty() || part == "others" {
            continue;
        }
        let surname = match part.split_once(',') {
            Some((s, _)) => s.to_string(),
            None => part.split(' ').next_back().unwrap_or("").to_string(),
        };
        out.push((surname, part));
    }
    out
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `{ bib key -> raw author value }` of a BibTeX text (only the `author` field is kept).
fn bib_author_fields(text: &str) -> HashMap<String, String> {
    let s: Vec<char> = text.chars().collect();
    let skip_ws = |mut i: usize| {
        while i < s.len() && s[i].is_whitespace() {
            i += 1;
        }
        i
    };
    let mut entries = HashMap::new();
    let mut pos = 0;
    while let Some(off) = s[pos..].iter().position(|&c| c == '@') {
        let at = pos + off;
        // @type { key ,
        let mut i = at + 1;
        let t0 = i;
        while i < s.len() && is_word(s[i]) {
            i += 1;
        }
        if i == t0 {
            pos = at + 1;
            continue;
        }
        i = skip_ws(i);
        if s.get(i) != Some(&'{') {
            pos = at + 1;
            continue;
        }
        i = skip_ws(i + 1);
        let k0 = i;
        while i < s.len() && s[i] != ',' && !s[i].is_whitespace() {
            i += 1;
        }
        let key: String = s[k0..i].iter().collect();
        i = skip_ws(i);
        if key.is_empty() || s.get(i) != Some(&',') {
            pos = at + 1;
            continue;
        }
        i += 1;
        let mut author = None;
        loop {
            i = skip_ws(i);
            while s.get(i) == Some(&',') {
                i = skip_ws(i + 1);
            }
            if i >= s.len() || s[i] == '}' {
                i += 1;
                break;
            }
            // field name = value
            let n0 = i;
            let mut j = i;
            while j < s.len() && (is_word(s[j]) || s[j] == '-') {
                j += 1;
            }
            let after = skip_ws(j);
            if j == n0 || s.get(after) != Some(&'=') {
                i += 1;
                continue;
            }
            let name: String = s[n0..j].iter().collect::<String>().to_lowercase();
            i = skip_ws(after + 1);
            let raw: String;
            if s.get(i) == Some(&'{') {
                let (mut depth, mut j) = (0, i);
                loop {
                    if j >= s.len() {
                        break;
                    }
                    let esc = j > 0 && s[j - 1] == '\\';
                    if s[j] == '{' && !esc {
                        depth += 1;
                    } else if s[j] == '}' && !esc {
                        depth -= 1;
                        if depth == 0 {
                            j += 1;
                            break;
                        }
                    }
                    j += 1;
                }
                raw = s[i..j.min(s.len())].iter().collect();
                i = j;
            } else if s.get(i) == Some(&'"') {
                let mut j = i + 1;
                while j < s.len() && !(s[j] == '"' && s[j - 1] != '\\') {
                    j += 1;
                }
                raw = s[i..(j + 1).min(s.len())].iter().collect();
                i = j + 1;
            } else {
                let mut j = i;
                while j < s.len() && s[j] != ',' && s[j] != '}' {
                    j += 1;
                }
                raw = s[i..j].iter().collect::<String>().trim().to_string();
                i = j;
            }
            if name == "author" {
                author = Some(raw);
            }
        }
        if let Some(a) = author {
            entries.insert(key, a);
        }
        pos = i.max(at + 1);
    }
    entries
}

/// One card's authors, in card order: (name, full name or None).
type CardAuthors = (String, String, Vec<(String, Option<String>)>);

/// (card key, folder, authors) for every card whose `authors` is a list, sorted by key.
fn card_authors(root: &Path) -> Vec<CardAuthors> {
    let bib = fs::read(root.join("library.bib"))
        .map(|b| bib_author_fields(&String::from_utf8_lossy(&b)))
        .unwrap_or_default();
    let mut out = vec![];
    let Ok(entries) = fs::read_dir(root.join("papers")) else {
        return out;
    };
    for e in entries.flatten() {
        let folder = e.file_name().to_string_lossy().into_owned();
        let Ok(bytes) = fs::read(e.path().join("card.md")) else {
            continue;
        };
        let (fm, _) = frontmatter::parse(&String::from_utf8_lossy(&bytes));
        let Some(Value::Text(key)) = fm.get("key") else {
            continue;
        };
        let Some(Value::List(names)) = fm.get("authors") else {
            continue;
        };
        let from_bib = bib.get(key).map(|a| bib_authors(a)).unwrap_or_default();
        let row = names
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let name = normalise(n);
                let full = from_bib
                    .get(i)
                    .filter(|(sur, _)| fold(sur) == fold(&card_surname(&name)))
                    .map(|(_, full)| full.clone());
                (name, full)
            })
            .collect();
        out.push((key.clone(), folder, row));
    }
    out.sort();
    out
}

#[derive(Debug, Serialize, PartialEq)]
pub struct PaperRef {
    pub key: String,
    pub folder: String,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct AuthorInfo {
    /// As the card writes it, "Surname I.".
    pub name: String,
    /// "Surname, Given": the one of authors.toml when it has one, else the one of library.bib.
    pub full_name: Option<String>,
    pub orcid: Option<String>,
    /// `crossref`, `openalex` or `manual`.
    pub orcid_source: Option<String>,
    pub affiliation: Option<String>,
    pub affiliation_source: Option<String>,
    pub email: Option<String>,
    /// A card lists this name. An entry only in authors.toml has `used: false`, no papers.
    pub used: bool,
    pub count: usize,
    pub papers: Vec<PaperRef>,
}

impl AuthorInfo {
    fn new(name: &str, used: bool) -> AuthorInfo {
        AuthorInfo {
            name: name.to_string(),
            full_name: None,
            orcid: None,
            orcid_source: None,
            affiliation: None,
            affiliation_source: None,
            email: None,
            used,
            count: 0,
            papers: vec![],
        }
    }

    fn duplicate(&self) -> AuthorInfo {
        AuthorInfo {
            name: self.name.clone(),
            full_name: self.full_name.clone(),
            orcid: self.orcid.clone(),
            orcid_source: self.orcid_source.clone(),
            affiliation: self.affiliation.clone(),
            affiliation_source: self.affiliation_source.clone(),
            email: self.email.clone(),
            used: self.used,
            count: self.count,
            papers: self.papers.iter().map(|p| PaperRef { key: p.key.clone(), folder: p.folder.clone() }).collect(),
        }
    }
}

fn some(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_string())
}

/// Every author of the base, sorted by name: the names the cards list, with the details of
/// authors.toml, then the entries of authors.toml no card lists. A paper that lists a name twice
/// counts once. A missing or malformed authors.toml counts as empty (the writes refuse it).
pub fn list(root: &Path) -> Vec<AuthorInfo> {
    list_with(&card_authors(root), &load(root))
}

fn list_with(cards: &[CardAuthors], details: &BTreeMap<String, Entry>) -> Vec<AuthorInfo> {
    let mut by_name: BTreeMap<String, AuthorInfo> = BTreeMap::new();
    for (key, folder, names) in cards {
        for (name, full) in names {
            let a = by_name.entry(name.clone()).or_insert_with(|| AuthorInfo::new(name, true));
            if let Some(f) = full {
                let better = match &a.full_name {
                    None => true,
                    Some(c) => (std::cmp::Reverse(f.chars().count()), f) < (std::cmp::Reverse(c.chars().count()), c),
                };
                if better {
                    a.full_name = Some(f.clone());
                }
            }
            if !a.papers.iter().any(|p| &p.key == key) {
                a.papers.push(PaperRef { key: key.clone(), folder: folder.clone() });
            }
        }
    }
    for (name, e) in details {
        let a = by_name.entry(name.clone()).or_insert_with(|| AuthorInfo::new(name, false));
        if !e.full_name.is_empty() {
            a.full_name = Some(e.full_name.clone());
        }
        a.orcid = some(&e.orcid);
        a.orcid_source = some(&e.orcid_source);
        a.affiliation = some(&e.affiliation);
        a.affiliation_source = some(&e.affiliation_source);
        a.email = some(&e.email);
    }
    by_name
        .into_values()
        .map(|mut a| {
            a.count = a.papers.len();
            a
        })
        .collect()
}

// ---- authors.toml: the author details (ADR 0004; tools/base/authors.py is the reference) ----

pub const FILE: &str = "authors.toml";

/// authors.py `HEADER`, byte for byte.
const HEADER: &str = "# Author details: one [\"Surname I.\"] table per author, the name as the cards write it.\n\
# Fields (all optional): full_name, orcid, orcid_source, affiliation, affiliation_source, email.\n\
# *_source is crossref, openalex or manual. Edit here or in the Dashboard Authors view;\n\
# `python tools/base/build.py db` copies full_name, orcid, affiliation and email into records.sql.\n";

/// authors.py `FIELDS`: the order the file writes them in.
pub const FIELDS: [&str; 6] = ["full_name", "orcid", "orcid_source", "affiliation", "affiliation_source", "email"];
const SOURCES: [&str; 3] = ["crossref", "openalex", "manual"];
/// Longest value the editor accepts (characters).
const MAX_VALUE: usize = 300;

/// The details of one author; an empty string is an absent field.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entry {
    pub full_name: String,
    pub orcid: String,
    pub orcid_source: String,
    pub affiliation: String,
    pub affiliation_source: String,
    pub email: String,
}

impl Entry {
    pub fn get(&self, field: &str) -> &str {
        match field {
            "full_name" => &self.full_name,
            "orcid" => &self.orcid,
            "orcid_source" => &self.orcid_source,
            "affiliation" => &self.affiliation,
            "affiliation_source" => &self.affiliation_source,
            "email" => &self.email,
            _ => "",
        }
    }
    fn set(&mut self, field: &str, value: String) {
        match field {
            "full_name" => self.full_name = value,
            "orcid" => self.orcid = value,
            "orcid_source" => self.orcid_source = value,
            "affiliation" => self.affiliation = value,
            "affiliation_source" => self.affiliation_source = value,
            "email" => self.email = value,
            _ => {}
        }
    }
    fn is_empty(&self) -> bool {
        FIELDS.iter().all(|f| self.get(f).is_empty())
    }
}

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

/// authors.py `load`: `{name: entry}` of the text, empty fields dropped. Err (with the reason) on
/// malformed TOML, a value that is not a table, an unknown field or a field that is not a string.
fn parse(text: &str) -> Result<BTreeMap<String, Entry>, String> {
    let doc = text.parse::<toml::Table>().map_err(|e| format!("not valid TOML ({})", e.message()))?;
    let mut out = BTreeMap::new();
    for (name, value) in doc {
        let table = value.as_table().ok_or_else(|| format!("'{name}' must be a table (write [\"{name}\"])"))?;
        let mut entry = Entry::default();
        for (field, v) in table {
            if !FIELDS.contains(&field.as_str()) {
                return Err(format!("'{name}': unknown field {field} (allowed: {})", FIELDS.join(", ")));
            }
            let text = v.as_str().ok_or_else(|| format!("'{name}': {field} must be a string"))?;
            entry.set(field, text.to_string());
        }
        if !entry.is_empty() {
            out.insert(name, entry);
        }
    }
    Ok(out)
}

/// The entries of authors.toml; empty when the file is missing or malformed (check.py says why).
pub fn load(root: &Path) -> BTreeMap<String, Entry> {
    fs::read(root.join(FILE))
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .and_then(|t| parse(&t).ok())
        .unwrap_or_default()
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
#[derive(Debug, Serialize)]
pub struct Written {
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
/// line only with `new` in its place, each checked to read back as intended.
fn plan_cards(root: &Path, old: &str, new: &str) -> Result<Vec<CardEdit>, AuthorError> {
    let Ok(entries) = fs::read_dir(root.join("papers")) else { return Ok(vec![]) };
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.join("card.md").is_file()).collect();
    dirs.sort();
    let mut out = vec![];
    for dir in dirs {
        let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let path = dir.join("card.md");
        let before = fs::read(&path).map_err(|e| AuthorError::Failed(format!("cannot read {folder}/card.md: {e}")))?;
        let Ok(doc) = String::from_utf8(before.clone()) else { continue };
        let (fm, body) = frontmatter::parse(&doc);
        let Some(Value::List(names)) = fm.get("authors") else { continue };
        if !names.iter().any(|n| normalise(n) == old) {
            continue;
        }
        let new_names: Vec<String> =
            names.iter().map(|n| if normalise(n) == old { new.to_string() } else { n.clone() }).collect();
        let new_doc = cardmeta::rewrite_list(&doc, "authors", &new_names)
            .map_err(|e| AuthorError::Failed(format!("{folder}/card.md: {e}")))?;
        let (new_fm, new_body) = frontmatter::parse(&new_doc);
        let others_same = fm.iter().all(|(n, v)| n == "authors" || new_fm.get(n) == Some(v));
        if new_body != body || new_fm.get("authors") != Some(&Value::List(new_names)) || !others_same {
            return Err(AuthorError::Failed(format!(
                "internal: {folder}/card.md does not read back as intended; nothing saved"
            )));
        }
        let key = match fm.get("key") {
            Some(Value::Text(k)) => k.clone(),
            _ => String::new(),
        };
        out.push(CardEdit { path, bytes: new_doc.into_bytes(), who: CardRef { key, folder }, before });
    }
    Ok(out)
}

/// Write authors.toml (when its text changes) and the edited cards, then rebuild (`index`, `bib`
/// and `db` when cards changed, `db` alone otherwise); everything is put back on failure.
fn commit(
    root: &Path,
    builder: &Builder,
    details: &BTreeMap<String, Entry>,
    cards: Vec<CardEdit>,
    shown: Option<&str>,
) -> Result<Written, AuthorError> {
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
    let authors = list(root);
    let author = shown.and_then(|n| authors.iter().find(|a| a.name == n)).map(AuthorInfo::duplicate);
    Ok(Written { authors, author, changed })
}

/// Save the details of `name`, and rename it when the body carries another name (the `authors:` line
/// of every card using it is rewritten). A rename onto an existing author needs `merge: true`: the
/// target's non-empty fields win, its empty ones are filled; two different ORCIDs or e-mails refuse
/// the merge. A changed ORCID or affiliation gets the source `manual`.
pub fn update(root: &Path, builder: &Builder, live: bool, name: &str, body: &Update) -> Result<Written, AuthorError> {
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
    let cards = card_authors(root);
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
    let edits = plan_cards(root, &name, &new)?;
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
pub fn remove(root: &Path, builder: &Builder, live: bool, name: &str) -> Result<Written, AuthorError> {
    guard(live)?;
    let name = normalise(name);
    let mut details = load_strict(root)?;
    let papers = card_authors(root).iter().filter(|(_, _, names)| names.iter().any(|(n, _)| *n == name)).count();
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
pub fn accept(root: &Path, builder: &Builder, live: bool, rows: &[Accepted]) -> Result<Written, AuthorError> {
    guard(live)?;
    let mut details = load_strict(root)?;
    let listed = list_with(&card_authors(root), &details);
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

    #[test]
    fn surnames_and_initials() {
        assert_eq!(card_surname("da Silva G."), "da Silva");
        assert_eq!(card_surname("Jay-Gerin J.-P."), "Jay-Gerin");
        assert_eq!(card_surname("Cui J."), "Cui");
        assert_eq!(card_surname("Smith J.R."), "Smith");
        assert_eq!(card_surname("Madonna"), "Madonna");
        assert_eq!(normalise("  Cui   J. "), "Cui J.");
        assert_eq!(fold("Müller-Ñandú"), fold("muller nandu"));
        let b = bib_authors("{Cui, Junkui and {da Silva}, Gabriel and Jay-Gerin, Jean-Paul and others}");
        assert_eq!(b.len(), 3);
        assert_eq!(b[1], ("da Silva".to_string(), "da Silva, Gabriel".to_string()));
    }

    #[test]
    fn full_name_by_position_and_longest_wins() {
        let root = std::env::temp_dir().join(format!("literarthur-authors-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for (folder, key, authors) in [
            ("a", "A_2001", "[Cui J., Müller K., Solo S.]"),
            ("b", "B_2002", "[Cui J., Cui J.]"),
            ("c", "C_2003", "[Other O., Cui   J.]"),
        ] {
            fs::create_dir_all(root.join("papers").join(folder)).unwrap();
            fs::write(
                root.join("papers").join(folder).join("card.md"),
                format!("---\nkey: {key}\ntitle: T\nauthors: {authors}\n---\n"),
            )
            .unwrap();
        }
        fs::write(
            root.join("library.bib"),
            "@article{A_2001,\n  author = {Cui, J. and Mueller, Karl and Solo, Sam},\n}\n\
             @article{B_2002,\n  author = {Cui, Junkui and Cui, Jun},\n}\n\
             @article{C_2003,\n  author = \"Other, Olga and Zed, Zoe\",\n}\n",
        )
        .unwrap();
        let l = list(&root);
        let _ = fs::remove_dir_all(&root);
        let find = |n: &str| l.iter().find(|a| a.name == n).unwrap();
        // longest full name wins; same-position surname mismatch (Müller / Mueller) gives none
        assert_eq!(find("Cui J.").full_name.as_deref(), Some("Cui, Junkui"));
        assert_eq!(find("Cui J.").count, 3);
        assert_eq!(find("Müller K.").full_name, None);
        assert_eq!(find("Solo S.").full_name.as_deref(), Some("Solo, Sam"));
        assert_eq!(find("Other O.").full_name.as_deref(), Some("Other, Olga"));
        assert_eq!(l.len(), 4);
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

    /// The `authors` rows of records.sql (the Python rule's output) against this implementation:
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
        let got: Vec<Vec<Option<String>>> = list(&root)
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
