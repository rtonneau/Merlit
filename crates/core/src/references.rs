//! Listed references: the works the user cites that have no paper in the base, kept in
//! `references.bib` of the Data root (ADR 0024), never in the generated `library.bib`. The file is
//! hand-editable BibTeX; a rewrite keeps every entry as it is.
//!
//! Entry points: [`load`] and [`parse`] (strict: a text that cannot be read whole is refused, so a
//! rewrite never drops what it could not read), [`References::dump`] and [`References::add`], the key a new
//! entry gets ([`new_key`]) and the match with the papers and the other Listed references ([`find`]).

use std::io;

use unicode_normalization::UnicodeNormalization;

use crate::bib;
use crate::dedup;
use crate::frontmatter::py_get;
use crate::index::Card;
use crate::source::FileSource;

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

    /// Its DOI, cleaned as [`dedup::clean_doi`] cleans one (a `https://doi.org/` prefix is dropped).
    pub fn doi(&self) -> Option<String> {
        self.field("doi").and_then(doi_of)
    }
}

/// The Listed references of a valid `references.bib`, in file order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct References {
    list: Vec<Reference>,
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
    let mut lines: Vec<usize> = Vec::new();
    for (line, key, (kind, fields)) in scan.entries {
        if let Some(i) = list.iter().position(|r| r.key == key) {
            errors.push((line, format!("the key '{key}' is used twice (first at line {})", lines[i])));
            continue;
        }
        lines.push(line);
        list.push(Reference { key, kind, fields });
    }
    if errors.is_empty() {
        return Ok(References { list });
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
        self.list.push(new);
        Ok(())
    }

    /// The text of `references.bib`; [`parse`] reads the same references back.
    pub fn dump(&self) -> String {
        let mut out = String::from(HEADER);
        for r in &self.list {
            out.push_str(&format!("\n@{}{{{},\n", r.kind, r.key));
            for (name, value) in &r.fields {
                out.push_str(&format!("  {name} = {value},\n"));
            }
            out.push_str("}\n");
        }
        out
    }

    /// What [`find`] compares: these references, after the papers in the list it is given.
    pub fn known(&self) -> Vec<Known> {
        let year = |r: &Reference| r.field("year").map(str::to_string);
        self.list.iter().map(|r| Known { key: r.key.clone(), title: r.field("title").unwrap_or_default().to_string(), year: year(r), doi: r.doi(), paper: false }).collect()
    }
}

/// The cleaned DOI of a field or card value: the first word, without quotes and without a
/// `https://doi.org/` or `doi:` prefix; None when empty. Not [`dedup::first_doi`]: it needs a
/// well-formed DOI, where a hand-typed one has to match too.
fn doi_of(value: &str) -> Option<String> {
    let word = value.split_whitespace().next()?.trim_matches(['"', '\'']);
    let lower = word.to_lowercase();
    let doi = ["https://doi.org/", "http://doi.org/", "https://dx.doi.org/", "http://dx.doi.org/", "doi:"].iter().find_map(|p| lower.strip_prefix(p)).unwrap_or(&lower);
    Some(dedup::clean_doi(doi)).filter(|d| !d.is_empty())
}

/// A work that is already in the base: a paper (its card) or a Listed reference.
#[derive(Debug, Clone, PartialEq)]
pub struct Known {
    pub key: String,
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
                title: py_get(&c.fm, "title"),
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
    known.iter().find(|k| dedup::normalise(&k.title) == title && k.year.as_deref() == year).map(Found::Likely)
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
        assert_eq!((doe.kind.as_str(), doe.field("title"), doe.field("author"), doe.doi().as_deref()), ("article", Some("A {B} \\& c"), Some("Doe, J."), Some("10.1/x")));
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

    #[test]
    fn a_new_key_takes_the_first_free_suffix() {
        let used = |k: &str| ["Doe_2020", "Doe_2020a"].contains(&k);
        assert_eq!(new_key("Doe", "2020", used).as_deref(), Some("Doe_2020b"));
        assert_eq!(new_key("Müller", "2020", used).as_deref(), Some("Muller_2020"));
        assert_eq!(new_key("", "2020", used).as_deref(), Some("Anon_2020"));
        assert_eq!(new_key("Doe", "2020", |_| true), None);
    }

    #[test]
    fn matching_finds_a_doi_first_then_the_same_title_and_year() {
        let refs = parse(TEXT).unwrap();
        let mut known = vec![Known { key: "Paper_2020".into(), title: "Other".into(), year: Some("2020".into()), doi: Some("10.1/x".into()), paper: true }];
        known.extend(refs.known());
        assert!(matches!(find(&known, Some("https://doi.org/10.1/X"), "", None), Some(Found::Doi(k)) if k.key == "Paper_2020"));
        assert!(matches!(find(&known, None, "z", Some("2019")), Some(Found::Likely(k)) if k.key == "Roe_2019"));
        assert_eq!(find(&known, Some("10.2/y"), "Z", Some("2018")), None);
        assert_eq!(find(&known, None, "Z", None), None);
    }
}
