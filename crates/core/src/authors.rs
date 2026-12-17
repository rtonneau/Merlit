//! Authors of the base, from the cards and `library.bib`, by the rule of the `authors` table of
//! records.sqlite: [`card_authors`] feeds `merlit build db` (it ports build.py `card_authors`,
//! which `records.build_db` read, exactly):
//!
//! - a name is the card's "Surname I." form, trimmed and with inner whitespace collapsed;
//!   variants are never merged;
//! - its full name is the bib author "Surname, Given" at the same position, when that author's
//!   surname equals the card's (diacritics, case and non-alphanumerics ignored);
//! - when papers give different full names for one name, the longest wins, then the
//!   alphabetically first.
//!
//! Plus `authors.toml`, the author details (ADR 0004; ported from authors.py): its reader
//! ([`parse`], [`parse_all`]), its rules ([`validate`], [`check_orcid`], [`check_email`]) and its
//! canonical writer ([`dump`]). Nothing here writes a file: the server's writes (save, rename,
//! merge, delete, accept) and `merlit authors dump` build on [`card_authors`], [`list_with`],
//! [`parse`], [`dump`] and [`Entry`]. A server test compares [`list`] with `records.sql`.
//!
//! Entry points: [`list`] (every Author entry) and [`load`] (authors.toml).

use std::collections::BTreeMap;
use std::sync::OnceLock;

use regex::Regex;
use serde::Serialize;
use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

use crate::frontmatter::{self, Value};
use crate::pytext;
use crate::source::FileSource;

/// A card author as the database stores it: trimmed, inner whitespace collapsed (build.py
/// `normalise_author`: `" ".join(name.split())`).
pub fn normalise(name: &str) -> String {
    pytext::split(name).collect::<Vec<_>>().join(" ")
}

/// Python's `str.casefold()` of one character, where it differs from `to_lowercase` on
/// NFKD-normalised text.
fn casefold(c: char, out: &mut Vec<char>) {
    match c {
        '\u{df}' | '\u{1e9e}' => out.extend(['s', 's']),
        '\u{3c2}' => out.push('\u{3c3}'),
        '\u{345}' => out.push('\u{3b9}'),
        c => out.extend(c.to_lowercase()),
    }
}

/// Surname for comparing: diacritics, case, braces, spaces and punctuation ignored. build.py
/// `_fold`: NFKD, casefold, then the alphanumeric characters only (a combining mark is not one,
/// so `Müller` folds to `muller`, while `Ø` and `ł`, which NFKD does not split, stay letters).
pub fn fold(text: &str) -> String {
    let mut chars = Vec::new();
    for c in text.nfkd() {
        casefold(c, &mut chars);
    }
    chars.into_iter().filter(|c| c.is_alphanumeric() && !is_combining_mark(*c)).collect()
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
pub fn card_surname(name: &str) -> String {
    let mut parts: Vec<&str> = pytext::split(name).collect();
    while parts.len() > 1 && is_initials(parts[parts.len() - 1]) {
        parts.pop();
    }
    parts.join(" ")
}

/// [(surname, 'Surname, Given' as in the bib)] of a bib author value, delimiters and braces removed
/// (build.py `bib_authors`: one leading `{` or `"` and one trailing `}` or `"` dropped, split on
/// `\s+and\s+`, then braces removed and white space collapsed; `others` and empty names skipped).
fn bib_authors(raw: &str) -> Vec<(String, String)> {
    static AND: OnceLock<Regex> = OnceLock::new();
    let and = AND.get_or_init(|| Regex::new(r"\s+and\s+").expect("a valid regex"));
    let v = crate::bib::strip_delimiters(pytext::strip(raw));
    let mut out = vec![];
    for part in and.split(v) {
        let part = normalise(&part.replace(['{', '}'], ""));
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

/// One card's authors, in card order: (card key, folder, [(name, full name or None)]).
pub type CardAuthors = (String, String, Vec<(String, Option<String>)>);

/// (card key, folder, authors) for every card whose `authors` is a list, sorted by key.
pub fn card_authors(src: &dyn FileSource) -> Vec<CardAuthors> {
    let bib = src.read_text(crate::bib::NAME).map(|t| crate::bib::parse(&t)).unwrap_or_default();
    let mut out = vec![];
    let Ok(entries) = src.list_dir("papers") else {
        return out;
    };
    for folder in entries {
        let Ok(doc) = src.read_text(&format!("papers/{folder}/card.md")) else {
            continue;
        };
        // check.py's reading of a card (`Path.read_text` turns CR LF and a lone CR into LF)
        let Some(fm) = frontmatter::parse_check(&pytext::universal_newlines(&doc)) else {
            continue;
        };
        let Some(Value::Text(key)) = fm.get("key").filter(|k| !matches!(k, Value::Text(t) if t.is_empty())) else {
            continue;
        };
        let Some(Value::List(names)) = fm.get("authors") else {
            continue;
        };
        let from_bib = bib
            .get(key)
            .and_then(|(_, fields)| fields.iter().rev().find(|(n, _)| n == "author"))
            .map(|(_, raw)| bib_authors(raw))
            .unwrap_or_default();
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

#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PaperRef {
    pub key: String,
    pub folder: String,
}

#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[derive(Debug, Clone, Serialize, PartialEq)]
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
}

fn some(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_string())
}

/// Every author of the base, sorted by name: the names the cards list, with the details of
/// authors.toml, then the entries of authors.toml no card lists. A paper that lists a name twice
/// counts once. A missing or malformed authors.toml counts as empty (the writes refuse it).
pub fn list(src: &dyn FileSource) -> Vec<AuthorInfo> {
    list_with(&card_authors(src), &load(src))
}

/// [`list`] from the cards' authors and the details already read.
pub fn list_with(cards: &[CardAuthors], details: &BTreeMap<String, Entry>) -> Vec<AuthorInfo> {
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

// ---- authors.toml: the author details (ADR 0004) ----

pub const FILE: &str = "authors.toml";

/// authors.py `FIELDS`: the order the file writes them in.
pub const FIELDS: [&str; 6] = ["full_name", "orcid", "orcid_source", "affiliation", "affiliation_source", "email"];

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
    /// Set a field of `FIELDS` by name (any other name is ignored).
    pub fn set(&mut self, field: &str, value: String) {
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
    pub fn is_empty(&self) -> bool {
        FIELDS.iter().all(|f| self.get(f).is_empty())
    }
}

/// `{name: entry}` of an authors.toml text, empty fields and entries with no field dropped (what
/// [`dump`] writes back). Err as [`parse_all`].
pub fn parse(text: &str) -> Result<BTreeMap<String, Entry>, String> {
    read_entries(text, false)
}

/// authors.py `load`: as [`parse`], keeping the entries with no field (its `validate` checked
/// their names too). Err (with the reason) on malformed TOML, a value that is not a table, an
/// unknown field or a field that is not a string.
pub fn parse_all(text: &str) -> Result<BTreeMap<String, Entry>, String> {
    read_entries(text, true)
}

fn read_entries(text: &str, keep_empty: bool) -> Result<BTreeMap<String, Entry>, String> {
    let doc = text.parse::<toml::Table>().map_err(|e| format!("not valid TOML ({})", e.message()))?;
    let mut out = BTreeMap::new();
    for (name, value) in doc {
        let table = value.as_table().ok_or_else(|| format!("'{name}' must be a table (write [\"{name}\"])"))?;
        let mut unknown: Vec<&str> = table.keys().map(String::as_str).filter(|f| !FIELDS.contains(f)).collect();
        unknown.sort_unstable();
        if !unknown.is_empty() {
            return Err(format!("'{name}': unknown field(s) {} (allowed: {})", unknown.join(", "), FIELDS.join(", ")));
        }
        let mut entry = Entry::default();
        for (field, v) in table {
            let text = v.as_str().ok_or_else(|| format!("'{name}': {field} must be a string"))?;
            entry.set(field, text.to_string());
        }
        if keep_empty || !entry.is_empty() {
            out.insert(name, entry);
        }
    }
    Ok(out)
}

/// The entries of authors.toml; empty when the file is missing or malformed (`merlit check` says why).
pub fn load(src: &dyn FileSource) -> BTreeMap<String, Entry> {
    src.read_utf8(FILE).and_then(|t| parse(&t).ok()).unwrap_or_default()
}

/// The header of authors.toml, as authors.py wrote it but for the command it names.
pub const HEADER: &str = "# Author details: one [\"Surname I.\"] table per author, the name as the cards write it.\n\
# Fields (all optional): full_name, orcid, orcid_source, affiliation, affiliation_source, email.\n\
# *_source is crossref, openalex or manual. Edit here or in the Dashboard Authors view;\n\
# `merlit build db` copies full_name, orcid, affiliation and email into records.sql.\n";

/// `*_source`: where a value came from.
pub const SOURCES: [&str; 3] = ["crossref", "openalex", "manual"];

/// A TOML basic string, written as `json.dumps(text, ensure_ascii=False)` does, with U+007F as
/// `\u007f` (authors.py `_quote`).
fn quote(text: &str) -> String {
    pytext::json_str(text).replace('\u{7f}', "\\u007f")
}

/// authors.py `dump`: the text of authors.toml: the header, then the entries sorted by name,
/// fields in [`FIELDS`] order, empty fields and entries with no field left out. The same details
/// give the same bytes.
pub fn dump(details: &BTreeMap<String, Entry>) -> String {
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

/// ISO 7064 mod 11-2 check character of the first fifteen digits of an ORCID.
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

/// authors.py `bare_orcid`: `https://orcid.org/0000-0002-1825-0097` → `0000-0002-1825-0097` (the
/// last path part, upper case); None when that is not a valid ORCID.
pub fn bare_orcid(value: &str) -> Option<String> {
    let v = pytext::strip(value).trim_end_matches('/');
    let tail = v.rsplit('/').next().unwrap_or(v).to_uppercase();
    check_orcid(&tail).is_ok().then_some(tail)
}

/// `local@domain.tld` (authors.py `EMAIL_RE`, `[^@\s]+@[^@\s]+\.[^@\s]+`): no white space, one
/// `@`, and a dot in the domain with text on both sides.
pub fn check_email(v: &str) -> Result<(), String> {
    let ok = !v.contains(pytext::is_space)
        && v.split_once('@').is_some_and(|(local, domain)| {
            let d: Vec<char> = domain.chars().collect();
            !local.is_empty() && !domain.contains('@') && (1..d.len().saturating_sub(1)).any(|i| d[i] == '.')
        });
    if ok {
        Ok(())
    } else {
        Err(format!("email '{v}' is not of the form local@domain.tld"))
    }
}

/// authors.py `validate`: (errors, warnings) of the details as [`parse_all`] reads them; `used`
/// says whether a card lists a name. Errors: a name that is not normalised, an ORCID of the wrong
/// form or checksum, an unknown source, an e-mail of the wrong form; a warning for an entry no
/// card lists.
pub fn validate(details: &BTreeMap<String, Entry>, used: &dyn Fn(&str) -> bool) -> (Vec<String>, Vec<String>) {
    let (mut errors, mut warnings) = (vec![], vec![]);
    for (name, entry) in details {
        let at = format!("{FILE}: '{name}'");
        if name.is_empty() || normalise(name) != *name {
            errors.push(format!("{at}: name is not normalised (no leading, trailing or repeated whitespace)"));
        }
        if !entry.orcid.is_empty() {
            if let Err(e) = check_orcid(&entry.orcid) {
                errors.push(format!("{at}: {e}"));
            }
        }
        for field in ["orcid_source", "affiliation_source"] {
            let source = entry.get(field);
            if !source.is_empty() && !SOURCES.contains(&source) {
                errors.push(format!("{at}: {field} '{source}' is not one of {}", SOURCES.join(", ")));
            }
        }
        if !entry.email.is_empty() {
            if let Err(e) = check_email(&entry.email) {
                errors.push(format!("{at}: {e}"));
            }
        }
        if !used(name) {
            warnings.push(format!("{at}: no card lists this author"));
        }
    }
    (errors, warnings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemSource;

    /// The raw `author` value of entry `key` of a bib text, as [`card_authors`] reads it.
    fn bib_author(text: &str, key: &str) -> Option<String> {
        crate::bib::parse(text).get(key)?.1.iter().rev().find(|(n, _)| n == "author").map(|(_, v)| v.clone())
    }

    #[test]
    fn a_bib_text_that_ends_inside_an_entry_does_not_panic() {
        for bib in [
            "@article{x,",
            "@a{x, author = {Doe, J.}",
            "@a{x, title={",
            "@a{x, title=\"",
            "@a{x, author = \"Doe",
            "@a{x, author",
        ] {
            let _ = crate::bib::parse(bib);
        }
        // a complete entry before the truncated one is still read
        assert_eq!(
            bib_author(
                "@a{k1, author = {Doe, J.}}
@a{k2, title={",
                "k1"
            )
            .as_deref(),
            Some("{Doe, J.}")
        );
    }

    // scenario: authors/Surnames ignore initials and accents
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
    fn initials_folding_and_bib_names() {
        assert_eq!(normalise("  van der Berg \u{a0} J. "), "van der Berg J.");
        for ok in ["J.", "J", "J.-P.", "J-P", "A.B."] {
            assert!(is_initials(ok), "{ok}");
        }
        for bad in ["Jo", "AB.", "J.P", "JP.", ""] {
            assert!(!is_initials(bad), "{bad}");
        }
        assert_eq!(card_surname("J."), "J.");
        let got = bib_authors("{Smith, John and {de la Cruz}, Ana and Jane Doe and others}");
        let want = [("Smith", "Smith, John"), ("de la Cruz", "de la Cruz, Ana"), ("Doe", "Jane Doe")];
        assert_eq!(got, want.map(|(a, b)| (a.to_string(), b.to_string())));
    }

    /// The values build.py's `_fold` and `bib_authors` give (Python 3.14).
    #[test]
    fn folding_and_bib_names_are_build_pys() {
        for (text, want) in [
            ("Ünal-Øster {ß}", "unaløsterss"), // NFKD does not split Ø
            ("Müller-Ñandú", "mullernandu"),
            ("Łukasz", "łukasz"),
            ("ǅemal", "dzemal"),
            ("\u{1f60}\u{345}", "ωι"),
            ("ΣΑΣ ς", "σασσ"),
            ("Æsir", "æsir"),
            ("ﬁ", "fi"),
            ("Ⓐb²", "ab2"),
        ] {
            assert_eq!(fold(text), want, "{text}");
        }
        let pairs = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
        assert_eq!(bib_authors("{A and and B and}"), pairs(&[("A", "A"), ("and", "and B and")]));
        assert_eq!(bib_authors("and X"), pairs(&[("X", "and X")]));
        assert_eq!(bib_authors("\"Doe, J. and  Roe,   R.\""), pairs(&[("Doe", "Doe, J."), ("Roe", "Roe, R.")]));
        // a later entry with the key replaces an earlier one, also when it has no author
        assert_eq!(bib_author("@a{k, author = {Doe, J.}}\n@a{k, title = {T}}\n", "k"), None);
        // white space in a value is collapsed, as build.py's parse_bib did
        assert_eq!(bib_author("@a{k, author = {Doe,\n   J.}}", "k").as_deref(), Some("{Doe, J.}"));
    }

    // scenario: authors/Names are listed with their papers
    #[test]
    fn a_tie_in_full_name_length_takes_the_first_and_an_empty_entry_is_dropped() {
        let src: MemSource = [
            (
                "library.bib",
                "@article{K4, author={Tie, Bbb}}\n@article{K5, author={Tie, Aaa}}\n@article{K6, author={Tie, Ccccc}}\n",
            ),
            ("papers/a/card.md", "---\nkey: K4\ntitle: A\nauthors: [Tie T.]\n---\n"),
            ("papers/b/card.md", "---\nkey: K5\ntitle: B\nauthors: [Tie T., Tie T.]\n---\n"),
            ("papers/c/card.md", "---\nkey: K6\ntitle: C\nauthors: Tie T.\n---\n"), // not a list: ignored
            (FILE, "[\"Tie T.\"]\naffiliation = \"Lab\"\n[\"Zed Z.\"]\nfull_name = \"\"\n"),
        ]
        .into_iter()
        .collect();
        let l = list(&src);
        assert_eq!(l.len(), 1);
        let a = &l[0];
        assert_eq!(
            (a.name.as_str(), a.full_name.as_deref(), a.count, a.affiliation.as_deref(), a.used),
            ("Tie T.", Some("Tie, Aaa"), 2, Some("Lab"), true)
        );
        // a malformed authors.toml: no details
        let mut broken = src.clone();
        broken.insert(FILE, "not toml [");
        assert_eq!(list(&broken)[0].affiliation, None);
    }

    // scenario: authors/Full name follows the bibliography
    // scenario: authors/Longest full name wins
    #[test]
    fn full_name_by_position_and_longest_wins() {
        let mut src = MemSource::new();
        for (folder, key, authors) in [
            ("a", "A_2001", "[Cui J., Müller K., Solo S.]"),
            ("b", "B_2002", "[Cui J., Cui J.]"),
            ("c", "C_2003", "[Other O., Cui   J.]"),
        ] {
            src.insert(
                &format!("papers/{folder}/card.md"),
                format!("---\nkey: {key}\ntitle: T\nauthors: {authors}\n---\n"),
            );
        }
        src.insert(
            "library.bib",
            "@article{A_2001,\n  author = {Cui, J. and Mueller, Karl and Solo, Sam},\n}\n\
             @article{B_2002,\n  author = {Cui, Junkui and Cui, Jun},\n}\n\
             @article{C_2003,\n  author = \"Other, Olga and Zed, Zoe\",\n}\n",
        );
        let l = list(&src);
        let find = |n: &str| l.iter().find(|a| a.name == n).unwrap();
        // longest full name wins; same-position surname mismatch (Müller / Mueller) gives none
        assert_eq!(find("Cui J.").full_name.as_deref(), Some("Cui, Junkui"));
        assert_eq!(find("Cui J.").count, 3);
        assert_eq!(find("Müller K.").full_name, None);
        assert_eq!(find("Solo S.").full_name.as_deref(), Some("Solo, Sam"));
        assert_eq!(find("Other O.").full_name.as_deref(), Some("Other, Olga"));
        assert_eq!(l.len(), 4);
    }

    // scenario: authors/Details of the file win
    // scenario: authors/Unused entry is still listed
    #[test]
    fn details_of_authors_toml_win_and_unused_entries_are_listed() {
        let src: MemSource = [
            ("papers/a/card.md", "---\nkey: A_2001\ntitle: T\nauthors: [Cui J.]\n---\n"),
            ("library.bib", "@article{A_2001, author = {Cui, Junkui}}\n"),
            (
                FILE,
                "[\"Cui J.\"]\nfull_name = \"Cui, J. Override\"\norcid = \"0000-0002-1825-0097\"\norcid_source = \"manual\"\n\n[\"Gone G.\"]\nemail = \"g@x.org\"\n\n[\"Empty E.\"]\n",
            ),
        ]
        .into_iter()
        .collect();
        let l = list(&src);
        assert_eq!(
            l.iter().map(|a| (a.name.as_str(), a.used, a.count)).collect::<Vec<_>>(),
            [("Cui J.", true, 1), ("Gone G.", false, 0)]
        );
        assert_eq!(l[0].full_name.as_deref(), Some("Cui, J. Override"));
        assert_eq!(l[0].orcid_source.as_deref(), Some("manual"));
        assert_eq!(l[1].email.as_deref(), Some("g@x.org"));
        assert_eq!(l[0].papers, [PaperRef { key: "A_2001".into(), folder: "a".into() }]);
    }

    // scenario: authors/Unknown field or wrong type is refused
    #[test]
    fn a_malformed_authors_toml_reads_as_empty() {
        for bad in ["[\"A B.\"]\nshoe_size = \"42\"\n", "x = 1\n", "[\"A B.\"]\norcid = 1\n", "not toml ["] {
            let src: MemSource = [(FILE, bad)].into_iter().collect();
            assert!(load(&src).is_empty(), "{bad}");
            assert!(parse(bad).is_err(), "{bad}");
        }
        assert!(load(&MemSource::new()).is_empty());
    }

    // ---- authors.toml: the reader, the rules and the writer (authors.py load, validate, dump) ----

    const GOOD: &str = "0000-0002-1825-0097"; // the ORCID documentation's example
    const BAD: &str = "0000-0002-1825-0098";

    fn entry(fields: &[(&str, &str)]) -> Entry {
        let mut e = Entry::default();
        for (f, v) in fields {
            e.set(f, v.to_string());
        }
        e
    }

    fn details(items: &[(&str, &[(&str, &str)])]) -> BTreeMap<String, Entry> {
        items.iter().map(|(n, f)| (n.to_string(), entry(f))).collect()
    }

    // test_authors.py test_load_reads_entries_and_drops_empty_fields
    // scenario: authors/Entries are read with their fields
    #[test]
    fn load_reads_entries_and_drops_empty_fields() {
        let text = format!(
            "[\"Cui J.\"]\nfull_name = \"Cui, Junkui\"\norcid = \"{GOOD}\"\norcid_source = \"manual\"\naffiliation = \"\"\nemail = \"j@example.org\"\n\n[\"Roe R.\"]\n"
        );
        let cui = entry(&[
            ("full_name", "Cui, Junkui"),
            ("orcid", GOOD),
            ("orcid_source", "manual"),
            ("email", "j@example.org"),
        ]);
        let all = parse_all(&text).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all["Cui J."], cui);
        assert!(all["Roe R."].is_empty());
        // parse (what dump writes back) leaves the empty entry out
        assert_eq!(parse(&text).unwrap().keys().collect::<Vec<_>>(), ["Cui J."]);
    }

    // test_authors.py test_load_rejects_malformed_files
    // scenario: authors/Unknown field or wrong type is refused
    #[test]
    fn load_rejects_malformed_files() {
        for (text, message) in [
            ("[\"A B.\"\nx = 1", "not valid TOML"),
            ("[\"A B.\"]\nphone = \"1\"\n", "'A B.': unknown field(s) phone (allowed: full_name, orcid, orcid_source, affiliation, affiliation_source, email)"),
            ("[\"A B.\"]\norcid = 3\n", "'A B.': orcid must be a string"),
            ("\"A B.\" = \"x\"\n", "'A B.' must be a table (write [\"A B.\"])"),
        ] {
            let e = parse_all(text).unwrap_err();
            assert!(e.contains(message), "{e}");
        }
    }

    // test_authors.py test_orcid_checksum
    #[test]
    fn orcid_checksum_and_form() {
        assert!(check_orcid(GOOD).is_ok());
        assert!(check_orcid(BAD).unwrap_err().contains("wrong checksum"));
        assert!(check_orcid("0000-0002-9079-593X").is_ok()); // a check character X
        assert!(check_orcid("0000-0002-9079-5930").is_err());
        assert!(check_orcid("0000000218250097").unwrap_err().contains("dddd-dddd-dddd-dddX"));
        assert!(check_orcid("0000-0002-1825-009x").is_err());
        assert!(check_orcid("https://orcid.org/0000-0002-1825-0097").is_err());
        assert_eq!(bare_orcid(" https://orcid.org/0000-0002-9079-593x/ ").as_deref(), Some("0000-0002-9079-593X"));
        assert_eq!(bare_orcid(BAD), None);
    }

    // the Dashboard's cases (dashboard authors.rs orcid_and_email_rules_are_the_python_ones), plus
    // the regex's own: any dot of the domain with text on both sides
    #[test]
    fn email_rule_is_authors_pys_regex() {
        for ok in ["a.b@example.org", "j@x.org", "a@b.c.", "a@b..c"] {
            assert!(check_email(ok).is_ok(), "{ok}");
        }
        for bad in ["a@b", "a b@c.d", "@c.d", "a@@c.d", "a@c.", "a@.c", "plain", "a@b.c\u{1c}"] {
            assert!(check_email(bad).is_err(), "{bad}");
        }
    }

    // test_authors.py test_validate_accepts_a_good_entry
    #[test]
    fn validate_accepts_a_good_entry() {
        let d = details(&[(
            "Cui J.",
            &[
                ("full_name", "Cui, Junkui"),
                ("orcid", GOOD),
                ("orcid_source", "crossref"),
                ("affiliation_source", "openalex"),
                ("email", "j.cui@example.org"),
            ],
        )]);
        assert_eq!(validate(&d, &|n| n == "Cui J."), (vec![], vec![]));
    }

    // test_authors.py test_validate_reports_each_error
    #[test]
    fn validate_reports_each_error() {
        let d = details(&[
            (" Cui  J.", &[]),
            ("A B.", &[("orcid", BAD)]),
            ("C D.", &[("orcid", "12")]),
            ("E F.", &[("orcid_source", "wikipedia")]),
            ("G H.", &[("affiliation_source", "me")]),
            ("I J.", &[("email", "nobody")]),
            ("K L.", &[("email", "a@b")]),
        ]);
        let (errors, warnings) = validate(&d, &|n| d.contains_key(n));
        assert!(warnings.is_empty());
        let bad = format!("authors.toml: 'A B.': orcid '{BAD}' has a wrong checksum");
        assert_eq!(
            errors,
            [
                "authors.toml: ' Cui  J.': name is not normalised (no leading, trailing or repeated whitespace)",
                bad.as_str(),
                "authors.toml: 'C D.': orcid '12' is not of the form dddd-dddd-dddd-dddX",
                "authors.toml: 'E F.': orcid_source 'wikipedia' is not one of crossref, openalex, manual",
                "authors.toml: 'G H.': affiliation_source 'me' is not one of crossref, openalex, manual",
                "authors.toml: 'I J.': email 'nobody' is not of the form local@domain.tld",
                "authors.toml: 'K L.': email 'a@b' is not of the form local@domain.tld",
            ]
        );
    }

    // test_authors.py test_validate_warns_about_an_entry_no_card_uses
    #[test]
    fn validate_warns_about_an_entry_no_card_uses() {
        let d = details(&[("Cui J.", &[]), ("Roe R.", &[])]);
        let (errors, warnings) = validate(&d, &|n| n == "Cui J.");
        assert!(errors.is_empty());
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("Roe R."));
    }

    // test_authors.py test_dump_sorts_orders_and_omits_empty_fields
    #[test]
    fn dump_sorts_orders_and_omits_empty_fields() {
        let d = details(&[
            ("Roe R.", &[("email", "r@example.org"), ("orcid", GOOD), ("full_name", "Roe, Rob"), ("affiliation", "")]),
            ("Cui J.", &[("affiliation_source", "manual"), ("affiliation", "Univ. \"X\"\\y")]),
            ("Nobody N.", &[]),
        ]);
        let text = dump(&d);
        assert_eq!(
            text.strip_prefix(HEADER).unwrap(),
            format!(
                "\n[\"Cui J.\"]\naffiliation = \"Univ. \\\"X\\\"\\\\y\"\naffiliation_source = \"manual\"\n\n[\"Roe R.\"]\nfull_name = \"Roe, Rob\"\norcid = \"{GOOD}\"\nemail = \"r@example.org\"\n"
            )
        );
    }

    // test_authors.py test_dump_is_deterministic_and_round_trips; the Dashboard's
    // the_file_layout_is_sorted_ordered_and_quoted
    #[test]
    fn dump_round_trips() {
        let d = details(&[
            ("Müller K.", &[("full_name", "Müller, Karl"), ("affiliation", "Universität Zürich\tInst.")]),
            ("da Silva G.", &[("orcid", GOOD), ("email", "g@example.org")]),
            ("Doe J.", &[("orcid_source", "openalex")]),
        ]);
        let a = dump(&d);
        assert_eq!(parse(&a).unwrap(), d);
        assert_eq!(dump(&parse(&a).unwrap()), a);
    }

    /// The bytes authors.py `dump` wrote for these details (Python 3.13, before authors.py lost
    /// `dump`); was the Dashboard's the_file_bytes_equal_what_authors_py_dump_writes.
    #[test]
    fn dump_writes_the_bytes_authors_py_wrote() {
        let d = details(&[
            (
                "Müller K.",
                &[
                    ("full_name", "Müller, Karl-Ĥ."),
                    ("orcid", "0000-0002-1694-233X"),
                    ("orcid_source", "manual"),
                    ("affiliation", "Ünï, \\ \"q\" \u{8}\u{c}\r\n\u{1f}\u{7f}\u{2028}"),
                    ("affiliation_source", "openalex"),
                    ("email", "k.m@uni.example"),
                ],
            ),
            (
                "Cui J.",
                &[("full_name", "Cui, Junkui"), ("affiliation", "日本語 Univ."), ("affiliation_source", "openalex")],
            ),
            ("O'Brien P.", &[("orcid", GOOD), ("orcid_source", "openalex"), ("email", "p@o.ie")]),
            ("A. B.", &[("email", "a@b.co")]),
        ]);
        let want = "\n[\"A. B.\"]\nemail = \"a@b.co\"\n\n[\"Cui J.\"]\nfull_name = \"Cui, Junkui\"\naffiliation = \"日本語 Univ.\"\naffiliation_source = \"openalex\"\n\
\n[\"Müller K.\"]\nfull_name = \"Müller, Karl-Ĥ.\"\norcid = \"0000-0002-1694-233X\"\norcid_source = \"manual\"\n\
affiliation = \"Ünï, \\\\ \\\"q\\\" \\b\\f\\r\\n\\u001f\\u007f\u{2028}\"\naffiliation_source = \"openalex\"\nemail = \"k.m@uni.example\"\n\
\n[\"O'Brien P.\"]\norcid = \"0000-0002-1825-0097\"\norcid_source = \"openalex\"\nemail = \"p@o.ie\"\n";
        assert_eq!(dump(&d), format!("{HEADER}{want}"));
        assert_eq!(parse(&dump(&d)).unwrap(), d);
    }
}
