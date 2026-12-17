//! Listed references: the works the user cites that have no paper in the base, kept in
//! `references.bib` of the Data root (ADR 0024), never in the generated `library.bib`. The file is
//! hand-editable BibTeX; a rewrite keeps every entry that was not edited, and the text between the
//! entries (comments, blank lines), as it is.
//!
//! Entry points: [`load`] and [`parse`] (strict: a text that cannot be read whole is refused, so a
//! rewrite never drops what it could not read), [`References::dump`], [`References::add`],
//! [`References::replace`] and [`References::remove`], the key a new entry gets ([`new_key`],
//! [`Reference::suggest_key`]), the details each type needs ([`TYPES`], [`Reference::missing`]) and the
//! match with the papers and the other Listed references ([`find`]). [`import`] reads BibTeX and RIS files.

use std::io;

use unicode_normalization::UnicodeNormalization;

use crate::bib;
use crate::dedup;
use crate::frontmatter::py_get;
use crate::index::Card;
use crate::pytext::collapse_space;
use crate::source::FileSource;

pub mod import;

pub const FILE: &str = "references.bib";

const HEADER: &str = "% Listed references: the works cited that have no paper in the base.\n\
% Edit by hand or from the References view; `merlit build bib` never touches this file.\n";

/// One Listed reference: its key, its BibTeX type (lower case) and its fields `(name, raw value)`,
/// the raw value with its delimiters.
#[derive(Debug, Clone, PartialEq)]
pub struct Reference {
    pub key: String,
    pub kind: String,
    pub fields: Vec<(String, String)>,
}

impl Reference {
    /// A reference whose values are plain text: each is written in braces.
    pub fn new(key: &str, kind: &str, fields: &[(&str, &str)]) -> Reference {
        let fields = fields.iter().map(|(n, v)| (n.to_string(), format!("{{{v}}}"))).collect();
        Reference { key: key.to_string(), kind: kind.to_lowercase(), fields }
    }

    /// The value of a field without its delimiters.
    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields.iter().rev().find(|(n, _)| n == name).map(|(_, v)| bib::strip_delimiters(v))
    }

    /// The entry as BibTeX, from `@` to its closing brace.
    fn text(&self) -> String {
        let mut out = format!("@{}{{{},\n", self.kind, self.key);
        for (name, value) in &self.fields {
            out.push_str(&format!("  {name} = {value},\n"));
        }
        out.push('}');
        out
    }

    /// The names of the details its type needs and it lacks, in the order of [`TYPES`]; none for a type
    /// that is not one of them.
    pub fn missing(&self) -> Vec<&'static str> {
        let Some(t) = type_of(&self.kind) else { return Vec::new() };
        t.required.iter().copied().filter(|f| self.field(f).is_none_or(|v| v.trim().is_empty())).collect()
    }

    /// The key `Surname_Year` of its first author and year (`nd` without a year), with the first free
    /// suffix, see [`new_key`].
    pub fn suggest_key(&self, used: impl Fn(&str) -> bool) -> Option<String> {
        let first = self.field("author").and_then(|a| a.split(" and ").next()).unwrap_or_default();
        let surname = match first.split_once(',') {
            Some((family, _)) => family,
            None => first.split_whitespace().last().unwrap_or_default(),
        };
        let year = self
            .field("year")
            .and_then(|y| y.split(|c: char| !c.is_ascii_digit()).find(|d| d.len() == 4))
            .unwrap_or("nd");
        new_key(surname, year, used)
    }

    /// [`Reference::suggest_key`], with a number when the suffixes run out: an import may hold more works
    /// of one name and year than there are letters.
    pub fn free_key(&self, used: impl Fn(&str) -> bool) -> String {
        self.suggest_key(&used).unwrap_or_else(|| {
            let base = self.suggest_key(|_| false).unwrap_or_default();
            (1..).map(|n| format!("{base}_{n}")).find(|k| !used(k)).expect("a free number")
        })
    }

    /// Its DOI, cleaned as [`dedup::clean_doi`] cleans one (a `https://doi.org/` prefix is dropped).
    pub fn doi(&self) -> Option<String> {
        self.field("doi").and_then(doi_of)
    }
}

/// Whether this text, put in braces, is one value of the file: its braces match and no backslash at its
/// end escapes the closing one.
pub fn valid_value(value: &str) -> bool {
    let mut depth = 0i64;
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => drop(chars.next()),
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return false;
        }
    }
    // the reader of the file takes every brace after a backslash as escaped
    let read = bib::scan(&format!("@x{{k, v = {{{value}}}}}"));
    let field = ("v".to_string(), collapse_space(&format!("{{{value}}}")));
    depth == 0
        && read.unreadable.is_empty()
        && matches!(&read.entries[..], [(_, _, (_, fields))] if fields[..] == [field])
}

/// The text around one reference in the file: what stands before it, and its own text for as long as
/// it is not edited.
#[derive(Debug, Clone, Default)]
struct Piece {
    before: String,
    raw: Option<String>,
}

/// A type of work the form offers: the BibTeX types it stands for (the first is the one a new
/// reference gets) and the details it needs before it is saved. One list for the form and for the
/// notice of a Listed reference that lacks details.
#[derive(Debug, PartialEq)]
pub struct Type {
    pub name: &'static str,
    pub kinds: &'static [&'static str],
    pub required: &'static [&'static str],
}

pub const TYPES: [Type; 6] = [
    Type { name: "article", kinds: &["article"], required: &["author", "title", "journal", "year"] },
    Type { name: "book", kinds: &["book"], required: &["author", "title", "publisher", "year"] },
    Type {
        name: "chapter",
        kinds: &["incollection", "inbook"],
        required: &["author", "title", "booktitle", "publisher", "year"],
    },
    Type { name: "thesis", kinds: &["phdthesis", "mastersthesis"], required: &["author", "title", "school", "year"] },
    Type { name: "report", kinds: &["techreport"], required: &["author", "title", "institution", "year"] },
    Type { name: "web page", kinds: &["misc"], required: &["title", "url", "year"] },
];

/// The type that stands for this BibTeX type (lower case).
pub fn type_of(kind: &str) -> Option<&'static Type> {
    TYPES.iter().find(|t| t.kinds.contains(&kind))
}

/// The Listed references of a valid `references.bib`, in file order, with the text between them.
#[derive(Debug, Clone)]
pub struct References {
    list: Vec<Reference>,
    /// One per reference.
    pieces: Vec<Piece>,
    /// What follows the last reference.
    tail: String,
}

impl Default for References {
    fn default() -> Self {
        References { list: Vec::new(), pieces: Vec::new(), tail: HEADER.to_string() }
    }
}

/// Equal when they list the same references: the text between them is not compared.
impl PartialEq for References {
    fn eq(&self, other: &References) -> bool {
        self.list == other.list
    }
}

/// The Listed references of the Data root; none when it has no `references.bib`. Err as [`parse`],
/// also when the file cannot be read.
pub fn load(src: &dyn FileSource) -> Result<References, Vec<String>> {
    match src.read(FILE) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(References::default()),
        Err(e) => Err(vec![format!("cannot read it ({e})")]),
        Ok(bytes) => parse(&String::from_utf8(bytes).map_err(|_| vec!["not UTF-8 text".to_string()])?),
    }
}

/// The Listed references of a `references.bib` text, or every reason it is invalid, each with its
/// line: a text that is no entry, an entry not closed, a key used twice.
pub fn parse(text: &str) -> Result<References, Vec<String>> {
    let scan = bib::scan(text);
    let mut errors: Vec<(usize, String)> = scan.unreadable;
    let mut list: Vec<Reference> = Vec::new();
    let mut pieces: Vec<Piece> = Vec::new();
    let mut lines: Vec<usize> = Vec::new();
    // byte offset of each character, and of the end
    let at: Vec<usize> = text.char_indices().map(|(b, _)| b).chain([text.len()]).collect();
    let mut end = 0;
    for ((line, key, (kind, fields)), (from, to)) in scan.entries.into_iter().zip(scan.spans) {
        if let Some(i) = list.iter().position(|r| r.key == key) {
            errors.push((line, format!("the key '{key}' is used twice (first at line {})", lines[i])));
            continue;
        }
        lines.push(line);
        list.push(Reference { key, kind, fields });
        pieces
            .push(Piece { before: text[at[end]..at[from]].to_string(), raw: Some(text[at[from]..at[to]].to_string()) });
        end = to;
    }
    if errors.is_empty() {
        return Ok(References { list, pieces, tail: text[at[end]..].to_string() });
    }
    errors.sort_by_key(|e| e.0);
    Err(errors.into_iter().map(|(line, what)| format!("line {line}: {what}")).collect())
}

impl References {
    pub fn list(&self) -> &[Reference] {
        &self.list
    }

    pub fn get(&self, key: &str) -> Option<&Reference> {
        self.list.iter().find(|r| r.key == key)
    }

    /// Add a reference as the last one. Err (nothing changed) when its key is used.
    pub fn add(&mut self, new: Reference) -> Result<(), String> {
        if self.get(&new.key).is_some() {
            return Err(format!("the key '{}' is already used by a Listed reference", new.key));
        }
        let tail = std::mem::replace(&mut self.tail, "\n".to_string());
        let before = if tail.is_empty() && self.list.is_empty() {
            String::new()
        } else if tail.ends_with("\n\n") {
            tail
        } else if tail.ends_with('\n') {
            tail + "\n"
        } else {
            tail + "\n\n"
        };
        self.list.push(new);
        self.pieces.push(Piece { before, raw: None });
        Ok(())
    }

    /// Put `new` in place of the reference with its key; its position and the text around it stay, and
    /// so does every other entry. Err (nothing changed) when no reference has the key.
    pub fn replace(&mut self, new: Reference) -> Result<(), String> {
        let i = self.position(&new.key)?;
        if self.list[i] != new {
            self.list[i] = new;
            self.pieces[i].raw = None;
        }
        Ok(())
    }

    /// Remove the reference with this key and give it back. The comments that stood before it stay.
    pub fn remove(&mut self, key: &str) -> Result<Reference, String> {
        let i = self.position(key)?;
        let gone = self.list.remove(i);
        let before = self.pieces.remove(i).before;
        if !before.trim().is_empty() {
            match self.pieces.get_mut(i) {
                Some(next) => next.before.insert_str(0, &before),
                None => self.tail.insert_str(0, &before),
            }
        }
        Ok(gone)
    }

    fn position(&self, key: &str) -> Result<usize, String> {
        self.list.iter().position(|r| r.key == key).ok_or_else(|| format!("no Listed reference has the key '{key}'"))
    }

    /// The text of `references.bib`; [`parse`] reads the same references back.
    pub fn dump(&self) -> String {
        let mut out = String::new();
        for (r, p) in self.list.iter().zip(&self.pieces) {
            out.push_str(&p.before);
            match &p.raw {
                Some(raw) => out.push_str(raw),
                None => out.push_str(&r.text()),
            }
        }
        out.push_str(&self.tail);
        out
    }

    /// What [`find`] compares: these references, after the papers in the list it is given.
    pub fn known(&self) -> Vec<Known> {
        self.list.iter().map(known_of).collect()
    }
}

/// A Listed reference as a [`Known`] work.
pub fn known_of(r: &Reference) -> Known {
    Known {
        key: r.key.clone(),
        title: dedup::normalise(r.field("title").unwrap_or_default()),
        year: r.field("year").map(str::to_string),
        doi: r.doi(),
        paper: false,
    }
}

/// The cleaned DOI of a field or card value: the first word, without quotes and without a
/// `https://doi.org/` or `doi:` prefix; None when empty. Not [`dedup::first_doi`]: it needs a
/// well-formed DOI, where a hand-typed one has to match too.
fn doi_of(value: &str) -> Option<String> {
    let word = value.split_whitespace().next()?.trim_matches(['"', '\'']);
    let lower = word.to_lowercase();
    let doi = ["https://doi.org/", "http://doi.org/", "https://dx.doi.org/", "http://dx.doi.org/", "doi:"]
        .iter()
        .find_map(|p| lower.strip_prefix(p))
        .unwrap_or(&lower);
    Some(dedup::clean_doi(doi)).filter(|d| !d.is_empty())
}

/// A work that is already in the base: a paper (its card) or a Listed reference.
#[derive(Debug, Clone, PartialEq)]
pub struct Known {
    pub key: String,
    /// Normalised, see [`dedup::normalise`].
    pub title: String,
    pub year: Option<String>,
    /// Cleaned, see [`dedup::clean_doi`].
    pub doi: Option<String>,
    /// A paper, not a Listed reference.
    pub paper: bool,
}

/// The papers of these cards as [`Known`] works.
pub fn known_papers(cards: &[Card]) -> Vec<Known> {
    cards
        .iter()
        .map(|c| {
            let year = py_get(&c.fm, "year");
            Known {
                key: c.key(),
                title: dedup::normalise(&py_get(&c.fm, "title")),
                year: (!year.is_empty()).then_some(year),
                doi: doi_of(&py_get(&c.fm, "doi")),
                paper: true,
            }
        })
        .collect()
}

/// How a work matches one already known.
#[derive(Debug, Clone, PartialEq)]
pub enum Found<'a> {
    /// The same DOI: the same work.
    Doi(&'a Known),
    /// The same title and year but no common DOI: a likely duplicate, for the user to decide.
    Likely(&'a Known),
}

/// The work of `known` that has the DOI given (a DOI match, the first), else the first with the same
/// title and year. `known` lists the papers first, so that a paper wins over a Listed reference.
pub fn find<'a>(known: &'a [Known], doi: Option<&str>, title: &str, year: Option<&str>) -> Option<Found<'a>> {
    let doi = doi.and_then(doi_of);
    if let Some(k) = doi.as_ref().and_then(|d| known.iter().find(|k| k.doi.as_ref() == Some(d))) {
        return Some(Found::Doi(k));
    }
    let title = dedup::normalise(title);
    if title.is_empty() || year.is_none() {
        return None;
    }
    known.iter().find(|k| k.title == title && k.year.as_deref() == year).map(Found::Likely)
}

/// The key `Surname_Year` for a new reference, with the first of the suffixes a, b, ... that
/// `used` does not refuse when the plain key is used. None when the 26 suffixes are used too.
pub fn new_key(surname: &str, year: &str, used: impl Fn(&str) -> bool) -> Option<String> {
    let name: String = surname.nfkd().filter(|c| c.is_ascii_alphabetic() || *c == '-').collect();
    let name = name.trim_start_matches('-');
    let base = format!("{}_{year}", if name.is_empty() { "Anon" } else { name });
    std::iter::once(base.clone()).chain(('a'..='z').map(|c| format!("{base}{c}"))).find(|k| !used(k))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::MemSource;

    const TEXT: &str = "@article{Doe_2020,\n  title = {A {B} \\& c},\n  author = \"Doe, J.\",\n  year = 2020,\n  doi = {10.1/X.},\n}\n\n@book{Roe_2019, title={Z}, year={2019}}\n";

    #[test]
    fn a_missing_file_is_an_empty_list_and_a_file_is_read_and_written_back() {
        assert!(load(&MemSource::new()).unwrap().list().is_empty());
        let mut src = MemSource::new();
        src.insert(FILE, TEXT);
        let refs = load(&src).unwrap();
        assert_eq!(refs.list().len(), 2);
        let doe = refs.get("Doe_2020").unwrap();
        assert_eq!(
            (doe.kind.as_str(), doe.field("title"), doe.field("author"), doe.doi().as_deref()),
            ("article", Some("A {B} \\& c"), Some("Doe, J."), Some("10.1/x"))
        );
        assert_eq!(parse(&refs.dump()).unwrap(), refs);
        assert_eq!(parse(&References::default().dump()).unwrap(), References::default());
    }

    #[test]
    fn an_unreadable_text_or_a_repeated_key_is_refused_with_its_line() {
        let errors = parse("% c\n@a{k, x={1}}\n@b{k, y={2}}\nnote @ here\n@c{n, bad, z={3}\n").unwrap_err();
        assert_eq!(
            errors,
            [
                "line 3: the key 'k' is used twice (first at line 2)",
                "line 4: an '@' that opens no entry",
                "line 5: text that is no field, in entry 'n'",
                "line 5: entry 'n' is not closed",
            ]
        );
    }

    #[test]
    fn add_refuses_a_used_key() {
        let mut refs = parse(TEXT).unwrap();
        assert!(refs.add(Reference::new("Doe_2020", "misc", &[])).is_err());
        refs.add(Reference::new("Poe_2021", "MISC", &[("title", "T")])).unwrap();
        assert_eq!(refs.list().len(), 3);
        assert_eq!(parse(&refs.dump()).unwrap().get("Poe_2021").unwrap().field("title"), Some("T"));
    }

    const HAND: &str = "% my own header, mail me at me@example.org\n\n@article{a_1, title={A}}\n\n% about b (see x@y.org)\n@book{b_2,\n  title = {B},\n  year = 2001\n}\n\n% the end\n";

    #[test]
    fn a_rewrite_keeps_the_text_between_entries_and_the_entries_it_did_not_touch() {
        // a comment line with an '@' (an e-mail address) is no invalid text
        let mut refs = parse(HAND).unwrap();
        assert_eq!(refs.dump(), HAND);
        refs.add(Reference::new("c_3", "misc", &[("title", "C")])).unwrap();
        refs.replace(Reference::new("a_1", "article", &[("title", "A2")])).unwrap();
        let text = refs.dump();
        assert_eq!(
            text,
            "% my own header, mail me at me@example.org\n\n@article{a_1,\n  title = {A2},\n}\n\n% about b (see x@y.org)\n@book{b_2,\n  title = {B},\n  year = 2001\n}\n\n% the end\n\n@misc{c_3,\n  title = {C},\n}\n"
        );
        assert_eq!(parse(&text).unwrap(), refs);
        // a removed entry leaves the comment that stood before it
        refs.remove("b_2").unwrap();
        let text = refs.dump();
        assert!(
            text.contains("% about b (see x@y.org)\n") && !text.contains("book") && text.contains("@misc{c_3"),
            "{text}"
        );
        assert_eq!(parse(&text).unwrap(), refs);
        // an edit that changes nothing leaves the entry as typed
        let mut refs = parse(HAND).unwrap();
        refs.replace(refs.get("b_2").unwrap().clone()).unwrap();
        assert_eq!(refs.dump(), HAND);
        assert!(refs.replace(Reference::new("none", "misc", &[])).is_err() && refs.remove("none").is_err());
        // a file with no comment line: the first entry is not preceded by the header twice
        assert!(References::default().dump().starts_with(HEADER));
        let mut empty = parse("").unwrap();
        empty.add(Reference::new("k", "misc", &[])).unwrap();
        assert_eq!(empty.dump(), "@misc{k,\n}\n");
    }

    #[test]
    fn each_type_needs_its_details_and_a_key_comes_from_the_first_author() {
        let mut book = Reference::new("k", "book", &[("title", "T"), ("author", " "), ("year", "1999")]);
        assert_eq!(book.missing(), ["author", "publisher"]);
        book.fields.push(("publisher".into(), "{P}".into()));
        book.fields.push(("author".into(), "{Doe, Jane and Roe, R.}".into()));
        assert!(book.missing().is_empty());
        assert_eq!(book.suggest_key(|_| false).as_deref(), Some("Doe_1999"));
        let other = Reference::new("k", "misc", &[("author", "Jane van Roe"), ("title", "T")]);
        assert_eq!(
            (other.suggest_key(|k| k == "Roe_nd").as_deref(), other.missing()),
            (Some("Roe_nda"), vec!["url", "year"])
        );
        assert!(Reference::new("k", "inproceedings", &[]).missing().is_empty());
        assert_eq!(type_of("phdthesis").map(|t| t.name), Some("thesis"));
    }

    #[test]
    fn a_new_key_takes_the_first_free_suffix() {
        let used = |k: &str| ["Doe_2020", "Doe_2020a"].contains(&k);
        assert_eq!(new_key("Doe", "2020", used).as_deref(), Some("Doe_2020b"));
        assert_eq!(new_key("Müller", "2020", used).as_deref(), Some("Muller_2020"));
        assert_eq!(new_key("", "2020", used).as_deref(), Some("Anon_2020"));
        assert_eq!(new_key("Doe", "2020", |_| true), None);
        let doe = Reference::new("", "misc", &[("author", "Doe, J."), ("year", "2020")]);
        assert_eq!(doe.free_key(|k| k.len() < 10), "Doe_2020_1");
    }

    #[test]
    fn matching_finds_a_doi_first_then_the_same_title_and_year() {
        let refs = parse(TEXT).unwrap();
        let mut known = vec![Known {
            key: "Paper_2020".into(),
            title: "other".into(),
            year: Some("2020".into()),
            doi: Some("10.1/x".into()),
            paper: true,
        }];
        known.extend(refs.known());
        assert!(
            matches!(find(&known, Some("https://doi.org/10.1/X"), "", None), Some(Found::Doi(k)) if k.key == "Paper_2020")
        );
        assert!(matches!(find(&known, None, "z", Some("2019")), Some(Found::Likely(k)) if k.key == "Roe_2019"));
        assert_eq!(find(&known, Some("10.2/y"), "Z", Some("2018")), None);
        assert_eq!(find(&known, None, "Z", None), None);
    }
}
