//! EndNote citations turned into Document citations ([`convert`]): a Word file in, a converted copy and a report out.
//! Nothing is written anywhere.
//!
//! EndNote keeps a citation in a field `ADDIN EN.CITE`. Its details, XML with a `<record>` for each work, stand in the
//! code of the field or, in base64, in its data, which an inner field `EN.CITE.DATA` repeats. A citation is converted
//! whole or left as it was. Only the marks, the code and the data of its field change: the visible text and its
//! formatting stay until Merlit updates the document. The list of works (`EN.REFLIST`) becomes the Document
//! bibliography in the same way: its paragraphs stay, inside the content control by which the pane knows it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

use base64::alphabet::STANDARD;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use base64::Engine;
use merlit_cite::Work;
use merlit_cli::references::{self as disk, Duplicate};
use merlit_core::document_citation::{DocumentCitation, DocumentWork, Look, WorkDetails, VERSION};
use merlit_core::index::Card;
use merlit_core::pytext::collapse_space;
use merlit_core::references::{import, known_of, Known, Reference, References};
use serde::Serialize;

use crate::docx::{edited, written, Edits, Field, Fields, Kind, Package, What, Xml};

const CITE: &str = "EN.CITE";
const DATA: &str = "EN.CITE.DATA";
const LIST: &str = "EN.REFLIST";
/// One list of works for each section of the document.
const SECTIONS: &str = "EN.SECTION.REFLIST";
/// As `DocumentField::Citation` is written.
const OURS: &str = "MERLIT.CITE";
/// The content control of the Document bibliography: `BIBLIOGRAPHY` of `dashboard/web/src/word/document.ts`.
const BIBLIOGRAPHY: &str = "MERLIT.BIBLIOGRAPHY";

/// A converted document and what was done.
#[derive(Debug)]
pub struct Conversion {
    /// The new Word file.
    pub document: Vec<u8>,
    /// The number of citations converted.
    pub converted: usize,
    /// The works cited that the base has, each once.
    pub matched: Vec<Matched>,
    /// The works cited that it has not, each once, under the key the citations use.
    pub to_add: Vec<Reference>,
    /// The citations left as they were.
    pub left: Vec<Left>,
    /// The texts of converted citations that Merlit would write in another way, such as `Doe (2020)` or a text changed
    /// by hand: the first update asks about them.
    pub asks: Vec<String>,
    /// EndNote's list of works was kept, and why.
    pub list_kept: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct Matched {
    /// As the document has it.
    pub title: String,
    /// The work of the base, and whether the DOI or the title and year tell so.
    pub work: Duplicate,
}

/// A citation that was not converted.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Left {
    /// Its visible text.
    pub text: String,
    /// Where it stands, such as `the text`.
    pub place: &'static str,
    pub why: String,
}

/// Convert the EndNote citations of a Word file. `cards` and `refs` are the papers and the Listed references of the
/// base. Err: why the file is refused.
pub fn convert(file: &[u8], cards: &[Card], refs: &References) -> Result<Conversion, String> {
    let package = Package::read(file)?;
    let base = disk::known_works(cards, refs);
    let keys = base.iter().map(|k| k.key.clone()).collect();
    let mut works = Works {
        cards,
        base,
        matched: Vec::new(),
        to_add: Vec::new(),
        added: Vec::new(),
        by_title: HashMap::new(),
        by_doi: HashMap::new(),
        keys,
        seen: HashSet::new(),
    };
    let (mut converted, mut left, mut asks, mut list_kept) = (0, Vec::new(), Vec::new(), None);
    let mut new = BTreeMap::new();
    let mut text = None;
    for (n, part) in package.parts.iter().enumerate() {
        let named = |e: String| format!("{}: {e}", part.name);
        let xml = Xml::parse(&part.xml).map_err(named)?;
        let fields = Fields::read(&xml).map_err(named)?;
        let place = match part.kind {
            Kind::Text => "the text",
            Kind::Footnotes => "a footnote",
            Kind::Endnotes => "an endnote",
            Kind::HeaderFooter => "a header or footer",
            Kind::Comments => "a comment",
        };
        let mut edits = Edits::new();
        for (f, field) in fields.fields.iter().enumerate() {
            let around =
                || std::iter::successors(field.within, |w| fields.fields[*w].within).map(|w| &fields.fields[w]);
            let cites = |g: &Field| g.is_addin(CITE) || g.is_addin(DATA);
            let en = |g: &Field| g.addin().is_some_and(|(n, _)| n.len() > 3 && n[..3].eq_ignore_ascii_case("EN."));
            let known = |g: &Field| cites(g) || g.is_addin(LIST) || g.is_addin(SECTIONS);
            // a field of EndNote that Merlit does not know is not touched, and said
            if en(field) && !known(field) && !around().any(en) {
                let place = if field.in_box { "a text box" } else { place };
                let name = field.addin().map_or("", |(n, _)| n).to_string();
                let text = collapse_space(&Of { xml: &xml, fields: &fields, f }.visible()).trim().to_string();
                left.push(Left { text, place, why: format!("Merlit does not know the EndNote field {name}") });
                continue;
            }
            // inside another one it is a part of that, unless that one never ends and so runs over the rest of the text
            if !cites(field) || around().any(|g| cites(g) && (g.end.is_some() || field.is_addin(DATA))) {
                continue;
            }
            let of = Of { xml: &xml, fields: &fields, f };
            let place = if field.in_box { "a text box" } else { place };
            let read = if field.in_box || matches!(part.kind, Kind::HeaderFooter | Kind::Comments) {
                Err(format!("Merlit has no citations in {place}"))
            } else if around().any(|g| g.is_addin(LIST) || g.is_addin(OURS)) {
                Err("it stands inside another citation or the list of works".into())
            } else {
                of.citation()
            };
            match read {
                Ok((cited, mut change)) => {
                    let visible = of.visible();
                    let data = works.data(cited, &visible);
                    of.write(&data, &mut change)?;
                    if data.text != visible {
                        asks.push(visible);
                    }
                    edits.append(&mut change);
                    converted += 1;
                }
                Err(why) => left.push(Left { text: collapse_space(&of.visible()).trim().to_string(), place, why }),
            }
        }
        if part.kind == Kind::Text {
            text = Some((n, xml, fields, edits));
        } else if !edits.is_empty() {
            new.insert(n, edited(&part.xml, edits)?);
        }
    }
    let (n, xml, fields, mut edits) = text.ok_or("the file has no text")?;
    if converted == 0 && left.is_empty() {
        return Err("the document has no EndNote citation".into());
    }
    // the list comes last: it stays when any citation does. Merlit has one bibliography for the document: the first list
    // becomes it, and any other list stays, as one for each section does
    let lists = fields
        .fields
        .iter()
        .enumerate()
        .filter(|(_, f)| (f.is_addin(LIST) || f.is_addin(SECTIONS)) && !f.in_box && !fields.items[f.begin].deleted);
    for (n, (f, field)) in lists.enumerate() {
        let of = Of { xml: &xml, fields: &fields, f };
        let list = if n > 0 {
            Err("the document has more than one list of works, and Merlit has one bibliography".into())
        } else if field.is_addin(SECTIONS) {
            Err("EndNote's list of works is made for each section, and Merlit has one bibliography for the document"
                .into())
        } else if !left.is_empty() {
            Err("some EndNote citations were not converted".into())
        } else {
            of.list()
        };
        match list {
            Ok(mut change) => edits.append(&mut change),
            Err(why) => {
                if n == 0 {
                    edits.extend(of.empty_list());
                }
                list_kept.get_or_insert(why);
            }
        }
    }
    if !edits.is_empty() {
        new.insert(n, edited(xml.text, edits)?);
    }
    let Works { matched, to_add, .. } = works;
    Ok(Conversion { document: package.with(&new)?, converted, matched, to_add, left, asks, list_kept })
}

// ---- The works ----

struct Works<'a> {
    cards: &'a [Card],
    base: Vec<Known>,
    matched: Vec<Matched>,
    to_add: Vec<Reference>,
    /// The same works as `to_add`, to compare with, and where each stands by its title and year and by its DOI.
    added: Vec<Known>,
    by_title: HashMap<(String, Option<String>), Vec<usize>>,
    by_doi: HashMap<String, Vec<usize>>,
    /// The keys of the base and of `to_add`.
    keys: HashSet<String>,
    /// The keys in `matched`.
    seen: HashSet<String>,
}

impl Works<'_> {
    /// The key of a work: that of the base when it has it, else a new one.
    fn key(&mut self, mut r: Reference) -> String {
        if let Some(found) = disk::find(&self.base, &r) {
            let work = Duplicate::of(self.cards, found);
            let key = work.key.clone();
            if self.seen.insert(key.clone()) {
                self.matched.push(Matched { title: r.field("title").unwrap_or_default().to_string(), work });
            }
            return key;
        }
        // two works with the same title and year, such as two editorials, are one only with the same authors
        let new = known_of(&r);
        let same = |a: &Known, added: &Reference| match (&a.doi, &new.doi) {
            (Some(a), Some(b)) => a == b,
            _ => a.title == new.title && a.year == new.year && added.field("author") == r.field("author"),
        };
        let mut near: Vec<usize> =
            self.by_title.get(&(new.title.clone(), new.year.clone())).into_iter().flatten().copied().collect();
        near.extend(new.doi.as_ref().and_then(|d| self.by_doi.get(d)).into_iter().flatten().copied());
        near.sort_unstable();
        if let Some(at) = near.into_iter().find(|at| same(&self.added[*at], &self.to_add[*at])) {
            return self.added[at].key.clone();
        }
        r.key = r.free_key(|k| self.keys.contains(k));
        self.keys.insert(r.key.clone());
        let key = r.key.clone();
        let known = known_of(&r);
        let at = self.added.len();
        self.by_title.entry((known.title.clone(), known.year.clone())).or_default().push(at);
        if let Some(doi) = &known.doi {
            self.by_doi.entry(doi.clone()).or_default().push(at);
        }
        self.added.push(known);
        self.to_add.push(r);
        key
    }

    fn data(&mut self, Cited { cites, shown, look }: Cited, visible: &str) -> DocumentCitation {
        let even = |t: &str| collapse_space(t).trim().to_string();
        // Merlit asks before it writes over a text that is not the one it knows: one that the user changed, and one in
        // a form that Merlit has not. A citation not yet formatted, `{Doe, 2020 #1}`, is nobody's text.
        let by_hand =
            shown.filter(|s| !even(s).is_empty() && even(s) != even(visible) && !visible.trim_start().starts_with('{'));
        let text = if cites.iter().any(|c| c.other_form) {
            String::new()
        } else {
            by_hand.unwrap_or_else(|| visible.to_string())
        };
        let items = cites.into_iter().map(|c| {
            let work = Work::from(&c.record);
            DocumentWork {
                work: Some(WorkDetails::to_carry(&work.kind, &work.fields)),
                key: self.key(c.record),
                page: c.page,
                prefix: c.prefix,
                suffix: c.suffix,
                hide_author: c.hide_author,
            }
        });
        DocumentCitation { version: VERSION, text, look, user_look: Vec::new(), kept: None, items: items.collect() }
    }
}

// ---- EndNote's XML ----

/// What EndNote keeps of one citation.
struct Cited {
    cites: Vec<Cite>,
    /// The text as EndNote wrote it.
    shown: Option<String>,
    /// What its style made of the whole text.
    look: Vec<Look>,
}

struct Cite {
    page: Option<String>,
    prefix: Option<String>,
    suffix: Option<String>,
    hide_author: bool,
    /// The author outside the brackets, or no year: Merlit writes no such citation.
    other_form: bool,
    record: Reference,
}

impl Cited {
    fn read(text: &str) -> Result<Cited, String> {
        let xml = Xml::parse(text)?;
        let mut cites = Vec::new();
        let (mut shown, mut look) = (None, Vec::new());
        for c in xml.children(0, "Cite") {
            let value = |name: &str| -> Result<Option<String>, String> {
                let text = xml.children(c, name).next().map(|i| xml.text_of(i)).transpose()?.unwrap_or_default();
                Ok(Some(plain(&text)).filter(|t| !t.is_empty()))
            };
            let on = |name: &str| xml.attr(c, name).as_deref() == Some("1");
            if let (None, Some(d)) = (&shown, xml.children(c, "DisplayText").next()) {
                (shown, look) = (Some(xml.text_of(d)?), look_of(&xml, d)?);
            }
            let record = xml.children(c, "record").next().ok_or("the document does not hold the details of a work")?;
            cites.push(Cite {
                page: value("Pages")?.map(|p| page(&p).to_string()).filter(|p| !p.is_empty()),
                prefix: value("Prefix")?,
                suffix: value("Suffix")?,
                hide_author: on("ExcludeAuth"),
                other_form: on("AuthorYear") || on("ExcludeYear"),
                record: reference(&xml, record)?,
            });
        }
        if cites.is_empty() {
            return Err("it names no work".into());
        }
        Ok(Cited { cites, shown, look })
    }
}

/// One line without control characters.
fn plain(text: &str) -> String {
    let text: String = text.chars().filter(|c| !c.is_control() || c.is_whitespace()).collect();
    collapse_space(&text).trim().to_string()
}

/// `12` of `p. 12`.
fn page(text: &str) -> &str {
    let lower = text.to_ascii_lowercase();
    let mark = ["pp.", "p.", "pp ", "p "].into_iter().find(|m| lower.starts_with(m));
    text[mark.map_or(0, str::len)..].trim_start()
}

/// The formatting that the `<style>` elements give the whole text.
fn look_of(xml: &Xml, shown: usize) -> Result<Vec<Look>, String> {
    let mut styled = String::new();
    let mut looks = vec![("italic", Look::Italic), ("bold", Look::Bold), ("superscript", Look::Superscript)];
    for s in xml.children(shown, "style") {
        styled.push_str(&xml.text_of(s)?);
        let face = xml.attr(s, "face").unwrap_or_default();
        looks.retain(|(name, _)| face.split_whitespace().any(|f| f == *name));
    }
    let whole = !styled.trim().is_empty() && styled.trim() == xml.text_of(shown)?.trim();
    Ok(looks.into_iter().filter(|_| whole).map(|(_, look)| look).collect())
}

/// An EndNote `<record>` as a Listed reference without a key. It is written as the RIS entry that EndNote would export
/// and read by the import, so it passes the same checks as any file the user imports.
fn reference(xml: &Xml, record: usize) -> Result<Reference, String> {
    let all = |path: &[&str]| -> Result<Vec<String>, String> {
        let mut at = vec![record];
        for name in path {
            at = at.iter().flat_map(|i| xml.children(*i, name)).collect();
        }
        let texts = at.into_iter().map(|i| xml.text_of(i).map(|t| plain(&t))).collect::<Result<Vec<_>, _>>()?;
        Ok(texts.into_iter().filter(|t| !t.is_empty()).collect())
    };
    let kind =
        xml.children(record, "ref-type").next().and_then(|i| xml.attr(i, "name")).unwrap_or_default().to_lowercase();
    let kind = match kind.as_str() {
        "journal article" | "electronic article" => "JOUR",
        "magazine article" | "newspaper article" => "MGZN",
        "book" | "edited book" | "electronic book" => "BOOK",
        "book section" | "electronic book section" => "CHAP",
        "conference proceedings" | "conference paper" => "CONF",
        "encyclopedia" | "dictionary" => "ENCYC",
        "thesis" => "THES",
        "report" => "RPRT",
        "web page" => "ELEC",
        _ => "GEN",
    };
    let mut ris = format!("TY  - {kind}\n");
    let fields: [(&str, &[&str]); 18] = [
        ("TI", &["titles", "title"]),
        ("AU", &["contributors", "authors", "author"]),
        ("A2", &["contributors", "secondary-authors", "author"]),
        ("PY", &["dates", "year"]),
        ("JF", &["periodical", "full-title"]),
        ("T2", &["titles", "secondary-title"]),
        ("JA", &["periodical", "abbr-1"]),
        ("T3", &["titles", "tertiary-title"]),
        ("VL", &["volume"]),
        ("IS", &["number"]),
        ("SP", &["pages"]),
        ("ET", &["edition"]),
        ("CY", &["pub-location"]),
        ("PB", &["publisher"]),
        ("SN", &["isbn"]),
        ("DO", &["electronic-resource-num"]),
        ("M3", &["work-type"]),
        ("UR", &["urls", "related-urls", "url"]),
    ];
    for (tag, path) in fields {
        for value in all(path)? {
            // an address of EndNote's own or a file of the user is no address for others
            let web = value.starts_with("http://") || value.starts_with("https://");
            if tag != "UR" || web {
                ris.push_str(&format!("{tag}  - {value}\n"));
            }
        }
    }
    ris.push_str("ER  - \n");
    let read = import::read(ris.as_bytes())?;
    match (read.entries.into_iter().next(), read.unreadable.into_iter().next()) {
        (Some((_, r)), None) => Ok(r),
        (_, why) => Err(format!(
            "the details of a work cannot be used: {}",
            why.map_or_else(|| "there are none".into(), |(_, why)| why)
        )),
    }
}

/// The bytes of a field's data. EndNote does not always write the padding.
fn decoded(data: &str) -> Vec<u8> {
    const LENIENT: GeneralPurposeConfig = GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true);
    let text: String = data.split_whitespace().collect();
    GeneralPurpose::new(&STANDARD, LENIENT).decode(text).unwrap_or_default()
}

/// EndNote's XML in these bytes, which can have a header before it and padding behind it.
fn endnote_xml(bytes: &[u8]) -> Result<String, String> {
    const CUT: &str = "its data is damaged";
    const END: &str = "</EndNote>";
    let utf16: Vec<u8> = "<EndNote".bytes().flat_map(|b| [b, 0]).collect();
    let find = |what: &[u8]| bytes.windows(what.len()).position(|w| w == what);
    let text = if let Some(at) = find(b"<EndNote") {
        // what is not text can only be the padding: else the end is missing
        bytes[at..].utf8_chunks().next().map(|c| c.valid().to_string()).unwrap_or_default()
    } else {
        let units: Vec<u16> =
            bytes[find(&utf16).ok_or(CUT)?..].as_chunks().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
        String::from_utf16_lossy(&units)
    };
    let end = text.rfind(END).ok_or(CUT)? + END.len();
    Ok(text[..end].to_string())
}

// ---- The fields ----

/// A field of a part.
struct Of<'a> {
    xml: &'a Xml<'a>,
    fields: &'a Fields,
    f: usize,
}

const NOT_WHOLE: &str = "its field is not whole";
const UNUSUAL: &str = "its field has an unusual form";

impl Of<'_> {
    fn field(&self) -> &Field {
        &self.fields.fields[self.f]
    }

    /// The visible text. Of a citation marked as deleted, the text deleted.
    fn visible(&self) -> String {
        let field = self.field();
        let Some(from) = field.separate else { return String::new() };
        let to = field.end.unwrap_or(from);
        // the code of the fields inside, marked once for each item
        let mut code = vec![false; to.saturating_sub(from)];
        for g in self.fields.fields_in(self.f, from..to) {
            let end = g.separate.or(g.end).unwrap_or(to).min(to);
            code[g.begin - from..end.max(g.begin) - from].fill(true);
        }
        let deleted = self.fields.items[field.begin].deleted;
        let shown = self
            .fields
            .items_of(field, from..to)
            .filter(|(at, i)| i.what == What::Content && (deleted || !i.deleted) && !code[at - from]);
        shown.map(|(_, i)| written(self.xml, i.node).unwrap_or_default()).collect()
    }

    /// The marks `(begin, separate, end)`, when all are there and none is marked as deleted without the others.
    fn marks(&self) -> Result<(usize, usize, usize), String> {
        let field = self.field();
        let (Some(separate), Some(end)) = (field.separate, field.end) else { return Err(NOT_WHOLE.into()) };
        let deleted = |at: usize| self.fields.items[at].deleted;
        if deleted(separate) != deleted(field.begin) || deleted(end) != deleted(field.begin) {
            return Err("a tracked change deletes a part of it".into());
        }
        if self.fields.items[field.begin].simple && self.xml.declares(self.fields.items[field.begin].node) {
            return Err(UNUSUAL.into());
        }
        Ok((field.begin, separate, end))
    }

    /// Err: the visible part of the citation holds something that is no text, which the next update would remove.
    fn only_text(&self, separate: usize, end: usize) -> Result<(), String> {
        const TEXT: [&str; 15] = [
            "r",
            "p",
            "t",
            "delText",
            "tab",
            "br",
            "cr",
            "noBreakHyphen",
            "softHyphen",
            "lastRenderedPageBreak",
            "fldChar",
            "fldData",
            "instrText",
            "delInstrText",
            "proofErr",
        ];
        const WRAP: [&str; 4] = ["ins", "del", "moveFrom", "moveTo"];
        let (xml, items) = (self.xml, &self.fields.items);
        let range = if items[separate].simple {
            xml.inside(items[separate].node)
        } else {
            items[separate].node + 1..items[end].node
        };
        let mut format = 0;
        for i in range {
            let n = &xml.nodes[i];
            if n.start < format {
                continue;
            }
            if n.is("rPr") || n.is("pPr") {
                // the formatting of a run or a paragraph is no content
                format = n.end;
                continue;
            }
            let link = n.is("hyperlink") && xml.attr(i, "anchor").is_some_and(|a| a.starts_with("_ENREF"));
            if !(n.is_word() && (TEXT.contains(&n.name) || WRAP.contains(&n.name) || link)) {
                return Err(
                    "its visible part holds more than text, such as a picture, a note mark or an equation".into()
                );
            }
        }
        Ok(())
    }

    /// Delete the code between two marks. Err: there is more than code, which would be lost.
    fn delete_code(&self, begin: usize, separate: usize, edits: &mut Edits) -> Result<(), String> {
        const CODE: [&str; 13] = [
            "instrText",
            "delInstrText",
            "fldChar",
            "fldSimple",
            "t",
            "delText",
            "tab",
            "br",
            "cr",
            "noBreakHyphen",
            "softHyphen",
            "sym",
            "lastRenderedPageBreak",
        ];
        for (at, item) in self.fields.items_of(self.field(), begin + 1..separate) {
            if !CODE.contains(&self.xml.nodes[item.node].name) {
                return Err(UNUSUAL.into());
            }
            self.fields.delete(self.xml, at, edits);
        }
        Ok(())
    }

    /// The data of a field: the `fldData` of its first mark.
    fn data(&self, field: &Field) -> Option<Vec<u8>> {
        let data = self.xml.children(self.fields.items[field.begin].node, "fldData").next()?;
        Some(decoded(&self.xml.text_of(data).ok()?))
    }

    /// What EndNote keeps of this citation, and the changes that take the rest of EndNote out of it.
    fn citation(&self) -> Result<(Cited, Edits), String> {
        let (begin, separate, end) = self.marks()?;
        let (xml, fields, field) = (self.xml, self.fields, self.field());
        if self.visible().trim().is_empty() {
            return Err("it shows no text".into());
        }
        self.only_text(separate, end)?;
        let mut edits = Edits::new();
        self.delete_code(begin, separate, &mut edits)?;
        // a link to the entry in the list of works: the text stays, the link would lead nowhere
        for inner in fields.fields_in(self.f, separate..end) {
            let (Some(s), Some(e)) = (inner.separate, inner.end) else { return Err(NOT_WHOLE.into()) };
            if !inner.code.trim_start().to_ascii_uppercase().starts_with("HYPERLINK") {
                return Err("its text holds another field".into());
            }
            fields.delete(xml, inner.begin, &mut edits);
            self.delete_code(inner.begin, s, &mut edits)?;
            fields.delete(xml, s, &mut edits);
            fields.delete(xml, e, &mut edits);
        }
        let (from, last) = (fields.items[begin].node, fields.items[end].node);
        let to = if from == last { xml.inside(from).end } else { last };
        for i in from + 1..to {
            let n = &xml.nodes[i];
            let link = n.is("hyperlink")
                && n.inner < n.inner_end
                && xml.attr(i, "anchor").is_some_and(|a| a.starts_with("_ENREF"));
            if link && n.end <= xml.nodes[last].inner_end && !xml.declares(i) {
                edits.extend([(n.start..n.inner, String::new()), (n.inner_end..n.end, String::new())]);
            }
        }

        let inline = field.code.find("<EndNote").map(|at| field.code.as_bytes()[at..].to_vec());
        let live = |g: &&Field| !fields.items[g.begin].deleted || fields.items[begin].deleted;
        let inner = fields.fields_in(self.f, begin..separate).filter(|g| g.is_addin(DATA)).filter(live);
        let inner: Vec<u8> = inner.filter_map(|g| self.data(g)).flatten().collect();
        let mut first = None;
        for source in [inline, self.data(field), Some(inner)].into_iter().flatten().filter(|b| !b.is_empty()) {
            match endnote_xml(&source).and_then(|text| Cited::read(&text)) {
                Ok(cited) => return Ok((cited, edits)),
                Err(why) => first = first.or(Some(why)),
            }
        }
        Err(first.unwrap_or_else(|| "the document does not hold its details".into()))
    }

    /// Write this data in place of EndNote's.
    fn write(&self, data: &DocumentCitation, edits: &mut Edits) -> Result<(), String> {
        let (begin, separate, end) = self.marks()?;
        let items = &self.fields.items;
        let json = serde_json::to_string(data).map_err(|e| format!("internal: {e}"))?;
        // as Word writes the data of a field: UTF-16, in lines, the last one closed too, else Word cuts the data
        let bytes: Vec<u8> = json.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let text = base64::engine::general_purpose::STANDARD.encode(bytes);
        let lines: String =
            (0..text.len()).step_by(76).map(|at| format!("{}\n", &text[at..text.len().min(at + 76)])).collect();
        // `delInstrText` in a citation marked as deleted
        let code = (begin + 1..separate)
            .map(|at| self.xml.nodes[items[at].node].name)
            .find(|n| n.ends_with("nstrText"))
            .unwrap_or("instrText");
        let code = if items[begin].deleted { code } else { "instrText" };
        let node = &self.xml.nodes[items[begin].node];
        let (p, ns) = self.xml.prefix(items[begin].node);
        let first = format!(
            "<{p}:fldChar{ns} {p}:fldCharType=\"begin\"><{p}:fldData xml:space=\"preserve\">{lines}</{p}:fldData></{p}:fldChar>\
             <{p}:{code}{ns} xml:space=\"preserve\"> ADDIN {OURS} </{p}:{code}>"
        );
        if !items[begin].simple {
            edits.push((node.range(), first));
            return Ok(());
        }
        let run = |inner: &str| format!("<{p}:r{ns}>{inner}</{p}:r>");
        let mark = |kind: &str| run(&format!("<{p}:fldChar {p}:fldCharType=\"{kind}\"/>"));
        edits.push((node.start..node.inner, run(&first) + &mark("separate")));
        edits.extend(self.fields.simple_data(self.xml, begin));
        let last = &self.xml.nodes[items[end].node];
        edits.push((last.inner_end..last.end, mark("end")));
        Ok(())
    }

    // ---- The list of works ----

    /// The content control of the Document bibliography, up to its content and from there on.
    fn control(&self, paragraph: usize) -> (String, String) {
        let (p, ns) = self.xml.prefix(paragraph);
        (
            format!("<{p}:sdt{ns}><{p}:sdtPr><{p}:alias {p}:val=\"Merlit bibliography\"/><{p}:tag {p}:val=\"{BIBLIOGRAPHY}\"/></{p}:sdtPr><{p}:sdtContent>"),
            format!("</{p}:sdtContent></{p}:sdt>"),
        )
    }

    /// An empty Document bibliography before EndNote's list, which stays.
    fn empty_list(&self) -> Edits {
        let Some(at) = self.xml.paragraph(self.fields.items[self.field().begin].node) else { return Edits::new() };
        let (p, ns) = self.xml.prefix(at);
        let (open, close) = self.control(at);
        let start = self.xml.nodes[at].start;
        vec![(start..start, format!("{open}<{p}:p{ns}/>{close}"))]
    }

    /// Put the paragraphs of EndNote's list into a Document bibliography, without its field. What else stands in the
    /// first and the last paragraph stays outside. Err: why that cannot be done.
    fn list(&self) -> Result<Edits, String> {
        const FORM: &str = "EndNote's list of works has an unusual form";
        let (begin, separate, end) = self.marks().map_err(|_| FORM)?;
        let (xml, fields, field) = (self.xml, self.fields, self.field());
        let node = |at: usize| fields.items[at].node;
        let (Some(first), Some(last)) = (xml.paragraph(node(begin)), xml.paragraph(node(end))) else {
            return Err(FORM.into());
        };
        let (one, two) = (&xml.nodes[first], &xml.nodes[last]);
        if one.parent != two.parent
            || field.within.is_some()
            || fields.items[begin].simple
            || xml.declares(first)
            || xml.declares(last)
        {
            return Err(FORM.into());
        }
        // what stands beside the list in its first and last paragraph stays outside the control: runs are told apart below,
        // but an equation or a content control is no run, and in the control the next update would rewrite it
        const PLAIN: [&str; 9] =
            ["pPr", "r", "ins", "del", "moveFrom", "moveTo", "proofErr", "bookmarkStart", "bookmarkEnd"];
        let (at_begin, at_end) = (&xml.nodes[node(begin)], &xml.nodes[node(end)]);
        for (paragraph, outside) in [(first, 0..at_begin.start), (last, at_end.end..usize::MAX)] {
            let other =
                xml.inside(paragraph).filter(|c| xml.nodes[*c].parent == Some(paragraph)).map(|c| &xml.nodes[c]);
            if other
                .filter(|c| outside.contains(&c.start) && c.end <= outside.end)
                .any(|c| !(c.is_word() && PLAIN.contains(&c.name)))
            {
                return Err("EndNote's list of works has more than text beside it, such as an equation".into());
            }
        }
        let mut edits = Edits::new();
        self.delete_code(begin, separate, &mut edits).map_err(|_| FORM)?;
        for at in [begin, separate, end] {
            fields.delete(xml, at, &mut edits);
        }

        // what a paragraph holds in the list and beside it
        let shows = |at: &usize| {
            let n = &xml.nodes[node(*at)];
            n.name != "lastRenderedPageBreak"
                && !(matches!(n.name, "t" | "delText") && xml.text[n.inner..n.inner_end].trim().is_empty())
        };
        let holding = |paragraph: usize, range: Range<usize>| -> Vec<usize> {
            fields
                .items_of(field, range)
                .map(|(at, _)| at)
                .filter(|at| xml.paragraph(node(*at)) == Some(paragraph))
                .filter(shows)
                .collect()
        };
        let before = holding(first, 0..begin);
        let after = holding(last, end + 1..fields.items.len());
        let starts = first == last || !holding(first, separate + 1..end).is_empty();
        let ends = first == last || !holding(last, separate + 1..end).is_empty();
        // a paragraph is cut beside the run of a mark, which must hold nothing of the other side
        let run = |at: usize, others: &[usize], paragraph: usize| {
            let run = xml.nodes[node(at)].parent.filter(|r| xml.nodes[*r].parent == Some(paragraph)).ok_or(FORM)?;
            let alone = others.iter().all(|o| xml.nodes[node(*o)].parent != Some(run));
            alone.then_some(&xml.nodes[run]).ok_or(FORM)
        };
        let form = |paragraph: usize| xml.children(paragraph, "pPr").next();
        let section = |paragraph: usize| form(paragraph).and_then(|f| xml.children(f, "sectPr").next());
        // the tags that end a paragraph and go on with another one of its form
        let cut = |paragraph: usize| {
            let n = &xml.nodes[paragraph];
            let form = form(paragraph).map(|f| &xml.text[xml.nodes[f].range()]).unwrap_or_default();
            let name = &xml.text[n.inner_end + 2..n.end - 1];
            (format!("</{name}>"), format!("<{name}>{form}"))
        };
        let (open, close) = self.control(first);
        let (p, ns) = xml.prefix(first);

        let from = if before.is_empty() {
            edits.push((one.start..one.start, open));
            one.start
        } else if starts {
            let at = run(begin, &before, first)?.start;
            if section(first).is_some() {
                return Err(FORM.into());
            }
            let (end, again) = cut(first);
            edits.push((at..at, end + &open + &again));
            one.start
        } else {
            edits.push((one.end..one.end, open));
            one.end
        };
        let to = if ends { two.end } else { two.start };
        let mut paragraphs = 0;
        for i in first..=last {
            let n = &xml.nodes[i];
            if n.parent != one.parent || n.start < from || n.start >= to {
                continue;
            }
            // the pane knows a bibliography of paragraphs only, and a section break must not become part of a line
            let holds = !n.is("p") && xml.inside(i).any(|c| xml.nodes[c].is("p"));
            if holds || (n.is("p") && i != last && section(i).is_some()) {
                return Err(FORM.into());
            }
            paragraphs += usize::from(n.is("p"));
        }
        let mut close = if paragraphs == 0 { format!("<{p}:p{ns}/>{close}") } else { close };
        if !ends {
            edits.push((two.start..two.start, close));
        } else if !after.is_empty() {
            let at = run(end, &after, last)?.end;
            if section(last).is_some() {
                return Err(FORM.into());
            }
            let (end, again) = cut(last);
            edits.push((at..at, end + &close + &again));
        } else {
            let next = xml.nodes[last..].iter().find(|n| {
                n.start >= two.end && n.parent == two.parent && matches!(n.name, "p" | "tbl" | "sdt" | "sectPr")
            });
            if let Some(s) = section(last) {
                let s = xml.nodes[s].range();
                close.push_str(&format!("<{p}:p{ns}><{p}:pPr>{}</{p}:pPr></{p}:p>", &xml.text[s.clone()]));
                edits.push((s, String::new()));
            } else if !next.is_some_and(|n| n.is("p")) {
                // Word needs a paragraph behind the control
                close.push_str(&format!("<{p}:p{ns}/>"));
            }
            edits.push((two.end..two.end, close));
        }
        Ok(edits)
    }
}
