//! The details of a cited work and how they reach the CSL processor.
//!
//! A [`Work`] holds BibTeX terms, as `library.bib` and `references.bib` do, so a document can carry it and
//! Merlit can take it back as a Listed reference. [`Work::csl`] turns it into CSL variables, the form every CSL
//! processor is specified for.

use std::collections::BTreeMap;

use hayagriva::citationberg::json::{DateValue, Item, LiteralName, NameItem, NameValue, Value, VecDate, VecDateRange};
use merlit_core::references::import::untex;
use merlit_core::references::Reference;
use merlit_core::{authors, bib, index::Card, references};
use serde::{Deserialize, Serialize};

use crate::adjust::{clean, protect};

/// The details of one work: its key, its BibTeX type (lower case) and its fields as BibTeX text without the
/// outer braces.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Work {
    pub key: String,
    pub kind: String,
    pub fields: BTreeMap<String, String>,
}

impl From<&Reference> for Work {
    fn from(r: &Reference) -> Work {
        let fields = r.fields.iter().map(|(n, v)| (n.clone(), bib::strip_delimiters(v).to_string())).collect();
        Work { key: r.key.clone(), kind: r.kind.clone(), fields }
    }
}

impl Work {
    /// The details of a paper: its card, with its entry of `library.bib` for what the card does not hold.
    pub fn from_card(card: &Card, entry: Option<&bib::Entry>) -> Result<Work, String> {
        let text = bib::entry_text(&card.fm, entry, &[]);
        let read = references::parse(&text).map_err(|e| format!("card '{}': {}", card.key(), e.join("; ")))?;
        let mut work = Work::from(read.list().first().ok_or_else(|| format!("card '{}' has no key", card.key()))?);
        // what a card says of a paper without a DOI
        if work.text("doi").is_some_and(|d| d.eq_ignore_ascii_case("none")) {
            work.fields.remove("doi");
        }
        // `library.bib` writes every thesis as a master's
        if work.kind == "mastersthesis" {
            work.fields.entry("type".into()).or_insert_with(|| "Thesis".into());
        }
        // a card writes persons `Surname I.`, so several words without initials are an organisation
        if let Some(names) = work.fields.get_mut("author") {
            let person = |n: &str| n.contains([',', '{']) || !n.contains(' ') || surname_first(n).is_some();
            let fixed = split_names(names).into_iter().map(|n| if person(&n) { n } else { format!("{{{n}}}") });
            *names = fixed.collect::<Vec<_>>().join(" and ");
        }
        Ok(work)
    }

    /// The field as plain text; None when it is missing or empty.
    pub fn text(&self, name: &str) -> Option<String> {
        let raw = self.fields.get(name)?;
        let link = matches!(name, "doi" | "url");
        let text = clean(&untex(raw, link));
        let text = if link { text } else { plain(&text) };
        Some(text.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|t| !t.is_empty())
    }

    /// The work as CSL variables, with its key as `id`. `without_points`: the style writes `Jr`, not `Jr.`
    pub(crate) fn csl(&self, without_points: bool) -> Item {
        let (kind, genre) = match self.kind.as_str() {
            "article" => ("article-journal", None),
            "book" | "booklet" | "collection" | "proceedings" | "manual" => ("book", None),
            "incollection" | "inbook" => ("chapter", None),
            "inproceedings" | "conference" => ("paper-conference", None),
            "phdthesis" | "thesis" => ("thesis", Some("PhD thesis")),
            "mastersthesis" => ("thesis", Some("Master’s thesis")),
            "techreport" | "report" => ("report", None),
            "unpublished" => ("manuscript", None),
            // `misc` is a web page in references.bib and a preprint in library.bib
            _ if self.text("doi").is_some() => ("article", None),
            _ if self.text("url").is_some() => ("webpage", None),
            _ => ("document", None),
        };
        let mut out: BTreeMap<String, Value> = BTreeMap::new();
        let mut put = |name: &str, value: Option<String>| {
            if let Some(v) = value {
                let words = matches!(
                    name,
                    "title" | "container-title" | "collection-title" | "publisher" | "publisher-place" | "genre"
                );
                out.insert(name.into(), Value::String(if words { protect(&v) } else { v }));
            }
        };
        let first = |names: &[&str]| names.iter().find_map(|n| self.text(n));
        put("id", Some(self.key.clone()));
        put("type", Some(kind.into()));
        put("title", self.text("title"));
        put("volume", self.text("volume"));
        put("DOI", self.text("doi").map(|d| bare_doi(&d).to_string()));
        put("ISBN", self.text("isbn"));
        put("ISSN", self.text("issn"));
        put("edition", self.text("edition").map(ordinal));
        put("publisher-place", first(&["address", "location"]));
        put("page", self.text("pages").map(|p| pages(&p)));
        put(
            "genre",
            if genre.is_some() || kind == "report" { self.text("type").or(genre.map(str::to_string)) } else { None },
        );
        let number = first(&["number", "issue"]);
        match kind {
            "article-journal" => {
                put("issue", number);
                put("container-title", first(&["journal", "journaltitle"]));
                put("publisher", self.text("publisher"));
            }
            // a preprint server is its publisher
            "article" => put("publisher", first(&["journal", "journaltitle", "publisher", "howpublished"])),
            "thesis" | "report" => {
                put("number", number);
                put("publisher", first(&["school", "institution", "publisher"]));
            }
            _ => {
                put("collection-number", number);
                put("collection-title", self.text("series"));
                put("container-title", first(&["booktitle", "journal"]));
                put("publisher", first(&["publisher", "organization"]));
            }
        }
        // the address of a printed work stands only for a missing DOI or page, as reference managers do it
        let online =
            matches!(kind, "webpage" | "document" | "article" | "report") || !self.fields.contains_key("pages");
        put("URL", self.text("url").filter(|_| online && self.text("doi").is_none()));
        for role in ["author", "editor"] {
            let mut names: Vec<NameValue> = self
                .fields
                .get(role)
                .map(|v| split_names(v).iter().filter_map(|n| name(n)).collect())
                .unwrap_or_default();
            for n in names.iter_mut().filter(|_| without_points) {
                if let NameValue::Item(NameItem { suffix: Some(s), .. }) = n {
                    *s = s.replace('.', "");
                }
            }
            if !names.is_empty() {
                out.insert(role.into(), Value::Names(names));
            }
        }
        if let Some(parts) = self.date() {
            let date_parts = VecDateRange(vec![VecDate(parts)]);
            out.insert(
                "issued".into(),
                Value::Date(DateValue::DateParts { date_parts, literal: None, season: None, circa: false }),
            );
        }
        Item(out)
    }

    /// The year, and the month when there is one. None without a year of four digits: the styles write `n.d.`
    fn date(&self) -> Option<Vec<i16>> {
        let text = self.text("year").or_else(|| self.text("date"))?;
        let year = text.split(|c: char| !c.is_ascii_digit()).find(|d| d.len() == 4)?.parse().ok()?;
        const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
        let month = self.text("month").map(|m| m.to_lowercase());
        let month = month.and_then(|m| {
            m.parse()
                .ok()
                .filter(|n| (1..=12).contains(n))
                .or_else(|| MONTHS.iter().position(|n| m.starts_with(n)).map(|i| i as i16 + 1))
        });
        Some([year].into_iter().chain(month).collect())
    }
}

/// A text without what no citation shows: protecting braces, math signs, `<sub>` and the like.
/// shortcut: sub- and superscripts inside a title become plain text (H2O2), carry them as runs when a user needs them.
fn plain(text: &str) -> String {
    let mut out = text.replace("&amp;", "&");
    for tag in ["sub", "sup", "i", "b", "em", "strong", "scp"] {
        out = out.replace(&format!("<{tag}>"), "").replace(&format!("</{tag}>"), "");
    }
    let math = out.matches('$').count() >= 2;
    out.chars().filter(|c| !matches!(c, '{' | '}') && !(math && matches!(c, '$' | '_' | '^'))).collect()
}

fn bare_doi(doi: &str) -> &str {
    let at = doi.to_ascii_lowercase().find("doi.org/").map_or(0, |i| i + "doi.org/".len());
    let doi = &doi[at..];
    if doi.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("doi:")) {
        doi[4..].trim()
    } else {
        doi
    }
}

/// `251--258` as `251-258`: the style chooses the dash.
fn pages(text: &str) -> String {
    let text = text.replace(['\u{2010}', '\u{2011}', '\u{2012}', '\u{2013}', '\u{2014}', '\u{2212}'], "-");
    text.split('-').map(str::trim).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-")
}

/// `2nd` as `2`: the style writes the ending.
fn ordinal(text: String) -> String {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    match text[digits..].to_ascii_lowercase().as_str() {
        "st" | "nd" | "rd" | "th" if digits > 0 => text[..digits].to_string(),
        _ => text,
    }
}

/// The words of a text at the white space that stands outside braces.
fn words(text: &str) -> Vec<&str> {
    let (mut out, mut depth, mut from) = (Vec::new(), 0i64, 0);
    for (i, c) in text.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ if c.is_whitespace() && depth <= 0 => {
                out.push(&text[from..i]);
                from = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&text[from..]);
    out.retain(|w| !w.is_empty());
    out
}

/// The names of a BibTeX value, which `and` separates.
fn split_names(value: &str) -> Vec<String> {
    words(value).split(|w| w.eq_ignore_ascii_case("and")).map(|n| n.join(" ")).filter(|n| !n.is_empty()).collect()
}

fn is_suffix(word: &str) -> bool {
    matches!(word, "Jr." | "Jr" | "Sr." | "Sr" | "II" | "III" | "IV")
}

/// `(surname, initials, suffix)` of a name written `Surname I.`; None for any other.
fn surname_first(text: &str) -> Option<(String, String, Option<String>)> {
    let mut words: Vec<&str> = text.split_whitespace().collect();
    let suffix = words.last().filter(|w| words.len() > 2 && is_suffix(w)).map(|w| w.to_string());
    words.truncate(words.len() - usize::from(suffix.is_some()));
    // also `Yu.`, the initial of a transliterated name
    let two = |w: &str| w.chars().count() == 3 && w.ends_with('.') && w.starts_with(char::is_uppercase);
    let mut given = 0;
    while given + 1 < words.len() {
        let w = words[words.len() - 1 - given];
        if !two(w) && (!w.starts_with(char::is_uppercase) || !authors::card_surname(&format!("X {w}")).eq("X")) {
            break;
        }
        given += 1;
    }
    let (surname, given) = words.split_at(words.len() - given);
    // `J. A. B.` is no surname with initials
    let real = surname.iter().any(|w| w.chars().filter(|c| c.is_alphabetic()).count() > 1);
    (!given.is_empty() && real).then(|| (surname.join(" "), given.join(" "), suffix))
}

/// One name as CSL has it: `Surname I.` (cards), `Surname, Given` and `Surname, Suffix, Given`, `{An Organisation}`
/// or, as BibTeX reads a name without a comma, `Given von Surname`. A particle stays part of the surname.
fn name(raw: &str) -> Option<NameValue> {
    let text = clean(&untex(raw, false));
    let text = text.trim();
    let clean = |s: &str| s.replace(['{', '}'], "").split_whitespace().collect::<Vec<_>>().join(" ");
    let person = |family: &str, given: &str, suffix: Option<&str>| {
        let filled = |s: &str| Some(clean(s)).filter(|s| !s.is_empty());
        let (family, given) = (filled(family), filled(given));
        // a given name alone is all there is
        let (family, given) = if family.is_none() { (given, None) } else { (family, given) };
        let suffix = suffix.and_then(filled);
        // The processor takes a particle off the surname, unless it gets the first word as one that stays.
        let family = family?;
        let (particle, family) = match family.split_once(' ') {
            Some((first, rest)) => (Some(first.to_string()), rest.to_string()),
            None => (None, family),
        };
        Some(NameValue::Item(NameItem {
            family,
            given,
            non_dropping_particle: particle,
            dropping_particle: None,
            suffix,
            comma_suffix: None,
        }))
    };
    let parts = words(text);
    if parts.len() == 1 && text.starts_with('{') || text == "others" {
        return Some(clean(text)).filter(|l| !l.is_empty()).map(|literal| NameValue::Literal(LiteralName { literal }));
    }
    // commas outside braces
    let mut depth = 0i64;
    let commas: Vec<&str> = text
        .split(|c| {
            depth += i64::from(c == '{') - i64::from(c == '}');
            c == ',' && depth <= 0
        })
        .map(str::trim)
        .collect();
    match commas[..] {
        [family, given] if is_suffix(given) => person(family, "", Some(given)),
        [family, given] => person(family, given, None),
        [family, a, b, ..] if is_suffix(b) => person(family, a, Some(b)),
        [family, suffix, given, ..] => person(family, given, Some(suffix)),
        _ => {
            if let Some((family, given, suffix)) = surname_first(text) {
                return person(&family, &given, suffix.as_deref());
            }
            let last = parts.len().saturating_sub(1);
            let from = parts.iter().position(|w| w.starts_with(char::is_lowercase)).unwrap_or(last).min(last);
            person(&parts[from..].join(" "), &parts[..from].join(" "), None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(raw: &str) -> String {
        match name(raw) {
            Some(NameValue::Literal(l)) => format!("[{}]", l.literal),
            Some(NameValue::Item(n)) => format!(
                "{}{}|{}|{}",
                n.non_dropping_particle.map(|p| p + " ").unwrap_or_default(),
                n.family,
                n.given.unwrap_or_default(),
                n.suffix.unwrap_or_default()
            ),
            None => "-".into(),
        }
    }

    #[test]
    fn the_surname_is_the_surname_in_every_form() {
        for (raw, want) in [
            ("Champion C.", "Champion|C.|"),
            ("Champion, C.", "Champion|C.|"),
            ("Champion, Christophe", "Champion|Christophe|"),
            ("Tran H. N.", "Tran|H. N.|"),
            ("Tran H.N.", "Tran|H.N.|"),
            ("Germond J.-F.", "Germond|J.-F.|"),
            ("Castro Novais J.", "Castro Novais|J.|"),
            ("Müller Ø.", "Müller|Ø.|"),
            ("Ivanov Yu. A.", "Ivanov|Yu. A.|"),
            ("da Silva G.", "da Silva|G.|"),
            ("van der Berg J.", "van der Berg|J.|"),
            ("Doe J. Jr.", "Doe|J.|Jr."),
            ("Doe, Jr., Jane", "Doe|Jane|Jr."),
            ("Doe, Jane, Jr.", "Doe|Jane|Jr."),
            ("Jane Doe", "Doe|Jane|"),
            ("J. A. Doe", "Doe|J. A.|"),
            ("Jane van der Berg", "van der Berg|Jane|"),
            ("Jane {van der Berg}", "van der Berg|Jane|"),
            ("M{\\\"u}ller, J{\\\"o}rg", "Müller|Jörg|"),
            ("IAEA", "IAEA||"),
            ("{Agency for Nothing, and More}", "[Agency for Nothing, and More]"),
            ("others", "[others]"),
            ("J. A.", "A.|J.|"),
            ("{}", "-"),
            (",", "-"),
        ] {
            assert_eq!(show(raw), want, "{raw}");
        }
        assert_eq!(split_names("Doe J. and {A and B} and  Roe, R."), ["Doe J.", "{A and B}", "Roe, R."]);
    }

    #[test]
    fn a_card_gives_its_work() {
        let card = |text: &str| Card { fm: merlit_core::frontmatter::parse_check(text).unwrap(), folder: "x".into() };
        let c = card("---\nkey: Doe_2020\ntitle: \"T & U\"\nauthors: [Doe J., Invented Dose Collaboration]\nyear: 2020\ndoi: none\ntype: thesis\n---\n");
        let work = Work::from_card(&c, None).unwrap();
        assert!(!work.fields.contains_key("doi"), "no DOI is not a DOI");
        assert_eq!(work.fields["author"], "Doe J. and {Invented Dose Collaboration}");
        assert_eq!(work.csl(false).0["genre"], Value::String("Thesis".into()));
        assert_eq!(work.csl(false).0["title"], Value::String("T & U".into()));
        let entry = (
            "article".to_string(),
            vec![("author".to_string(), "{Doe, Jane}".to_string()), ("volume".to_string(), "{7}".to_string())],
        );
        let work = Work::from_card(&c, Some(&entry)).unwrap();
        assert_eq!(
            (work.kind.as_str(), work.fields["author"].as_str(), work.fields["volume"].as_str()),
            ("article", "Doe, Jane", "7")
        );
    }

    #[test]
    fn details_become_csl_variables() {
        let work = |kind: &str, fields: &[(&str, &str)]| Work::from(&Reference::new("k", kind, fields)).csl(false).0;
        let text = |v: &BTreeMap<String, Value>, n: &str| {
            v.get(n).and_then(|v| v.to_str().map(|v| v.chars().filter_map(crate::adjust::shown).collect::<String>()))
        };
        let w = work(
            "article",
            &[
                ("title", "{H$_2$O$_2$} &amp; <i>x</i> 5\\%"),
                ("doi", "https://doi.org/10.1/X"),
                ("pages", "1 -- 9"),
                ("url", "https://a.org"),
                ("year", "2020"),
                ("month", "Dec"),
            ],
        );
        assert_eq!(text(&w, "title").as_deref(), Some("H2O2 & x 5%"));
        assert_eq!(
            (text(&w, "DOI").as_deref(), text(&w, "page").as_deref(), text(&w, "URL")),
            (Some("10.1/X"), Some("1-9"), None)
        );
        assert!(
            matches!(&w["issued"], Value::Date(DateValue::DateParts { date_parts, .. }) if date_parts.0[0].0 == [2020, 12])
        );
        let w = work("book", &[("edition", "2nd"), ("year", "in press"), ("url", "https://a.org")]);
        assert_eq!((text(&w, "edition").as_deref(), text(&w, "URL").as_deref()), (Some("2"), Some("https://a.org")));
        assert!(!w.contains_key("issued"));
    }
}
