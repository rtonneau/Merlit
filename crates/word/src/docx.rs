//! A Word file as bytes: its package ([`Package`]), the XML of a part by position ([`Xml`]) and the fields in it
//! ([`Fields`]). A part is changed only by replacing ranges of its text ([`edited`]), so all that is not replaced stays
//! byte for byte. Files come from anywhere, so sizes, entries and nesting are limited and a document type declaration
//! is refused.

use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Read, Write};
use std::ops::Range;

use quick_xml::events::{BytesRef, BytesStart, Event};
use quick_xml::Reader;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// `DOCUMENT_MAX` of `dashboard/web/src/word/service.ts` is the same.
pub const FILE_MAX: usize = 100 << 20;
const ENTRIES_MAX: usize = 10_000;
/// All XML parts together, expanded.
const XML_MAX: u64 = 128 << 20;
/// The elements of one part, and how deep they nest.
const ELEMENTS_MAX: usize = 5_000_000;
const DEPTH_MAX: usize = 256;
/// The attributes of one tag, the namespaces declared at once, and the fields open at once: Word writes a few of each.
const ATTRS_MAX: usize = 512;
const NAMESPACES_MAX: usize = 512;
const FIELD_DEPTH_MAX: usize = 64;

// ---- The package ----

/// A part that can hold citations.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Text,
    Footnotes,
    Endnotes,
    HeaderFooter,
    Comments,
}

impl Kind {
    fn of(content_type: &str) -> Option<Kind> {
        let word = content_type.contains("wordprocessingml") || content_type.contains("ms-word");
        let ends = |e: &str| word && content_type.ends_with(e);
        match () {
            _ if ends(".main+xml") => Some(Kind::Text),
            _ if ends(".footnotes+xml") => Some(Kind::Footnotes),
            _ if ends(".endnotes+xml") => Some(Kind::Endnotes),
            _ if ends(".header+xml") || ends(".footer+xml") => Some(Kind::HeaderFooter),
            _ if ends(".comments+xml") => Some(Kind::Comments),
            _ => None,
        }
    }
}

pub struct Part {
    /// Its entry in the zip.
    entry: usize,
    pub name: String,
    pub kind: Kind,
    pub xml: String,
}

pub struct Package<'a> {
    zip: ZipArchive<Cursor<&'a [u8]>>,
    /// The parts with a [`Kind`]: the text, the notes, then the others.
    pub parts: Vec<Part>,
}

impl<'a> Package<'a> {
    /// Err: why the file is refused.
    pub fn read(file: &'a [u8]) -> Result<Package<'a>, String> {
        if file.len() > FILE_MAX {
            return Err(format!("the file is larger than {} MB", FILE_MAX >> 20));
        }
        if file.starts_with(&[0xd0, 0xcf, 0x11, 0xe0]) {
            return Err("the file is an older .doc or has a password: save it as .docx without one".into());
        }
        let mut zip = ZipArchive::new(Cursor::new(file)).map_err(|_| "the file is not a Word document (.docx)")?;
        if zip.len() > ENTRIES_MAX {
            return Err(format!("the file holds more than {ENTRIES_MAX} parts"));
        }
        if zip.has_duplicate_names() {
            return Err("the file holds two parts of one name".into());
        }
        // entries that share bytes would be copied again and again: the sizes must fit the file, the data not overlap
        let mut spans = Vec::new();
        for entry in 0..zip.len() {
            let file = zip.by_index_raw(entry).map_err(|e| format!("the file is damaged ({e})"))?;
            let start = file.data_start().ok_or("the file is damaged: a part has no data")?;
            spans.push((start, start.saturating_add(file.compressed_size())));
        }
        spans.sort_unstable();
        let packed = spans.iter().try_fold(0u64, |sum, (a, b)| sum.checked_add(b - a));
        if packed.is_none_or(|p| p > file.len() as u64)
            || spans.windows(2).any(|w| w[1].0 < w[0].1)
            || spans.last().is_some_and(|s| s.1 > file.len() as u64)
        {
            return Err("the file is damaged: its parts overlap".into());
        }
        let mut left = XML_MAX;
        let mut texts: Vec<(usize, String, Vec<u8>)> = Vec::new();
        let mut types = None;
        for entry in 0..zip.len() {
            let mut file = zip.by_index_raw(entry).map_err(|e| format!("the file is damaged ({e})"))?;
            let name = file.name().map_err(|e| format!("the file is damaged ({e})"))?.to_string();
            let lower = name.to_ascii_lowercase();
            if !(lower.ends_with(".xml") || lower.ends_with(".rels")) {
                continue;
            }
            drop(file);
            file = zip.by_index(entry).map_err(|e| format!("{name} cannot be read ({e})"))?;
            let mut bytes = Vec::new();
            file.by_ref().take(left + 1).read_to_end(&mut bytes).map_err(|e| format!("{name} cannot be read ({e})"))?;
            left = left
                .checked_sub(bytes.len() as u64)
                .ok_or_else(|| format!("the text of the file is larger than {} MB", XML_MAX >> 20))?;
            if bytes.windows(9).any(|w| w == b"<!DOCTYPE") {
                return Err(format!("{name} has a document type declaration, which Word never writes"));
            }
            if lower == "[content_types].xml" {
                types = Some(content_types(&utf8(&name, bytes)?).map_err(|e| format!("{name}: {e}"))?);
            } else if lower.ends_with(".xml") {
                texts.push((entry, name, bytes));
            }
        }
        let types = types.ok_or("the file is not a Word document: it has no list of its parts")?;
        let mut parts = Vec::new();
        for (entry, name, bytes) in texts {
            let lower = name.to_ascii_lowercase();
            if let Some(kind) = types.get(&lower).or_else(|| types.get("*.xml")).and_then(|t| Kind::of(t)) {
                parts.push(Part { entry, kind, xml: utf8(&name, bytes)?, name });
            }
        }
        if parts.iter().filter(|p| p.kind == Kind::Text).count() != 1 {
            return Err("the file is not a Word document: it has no text".into());
        }
        parts.sort_by_key(|p| p.kind as u8);
        Ok(Package { zip, parts })
    }

    /// The file with `changed`, the new text of some parts by their place in `parts`.
    pub fn with(mut self, changed: &BTreeMap<usize, String>) -> Result<Vec<u8>, String> {
        let failed = |e: String| format!("the new document cannot be made ({e})");
        let new: HashMap<usize, &String> = changed.iter().map(|(i, text)| (self.parts[*i].entry, text)).collect();
        let mut out = ZipWriter::new(Cursor::new(Vec::new()));
        for entry in 0..self.zip.len() {
            let old = self.zip.by_index_raw(entry).map_err(|e| failed(e.to_string()))?;
            let Some(text) = new.get(&entry) else {
                out.raw_copy_file(old).map_err(|e| failed(e.to_string()))?;
                continue;
            };
            let name = old.name().map_err(|e| failed(e.to_string()))?.to_string();
            let mut options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            if let Some(time) = old.last_modified() {
                options = options.last_modified_time(time);
            }
            drop(old);
            out.start_file(name, options).map_err(|e| failed(e.to_string()))?;
            out.write_all(text.as_bytes()).map_err(|e| failed(e.to_string()))?;
        }
        Ok(out.finish().map_err(|e| failed(e.to_string()))?.into_inner())
    }
}

fn utf8(name: &str, bytes: Vec<u8>) -> Result<String, String> {
    String::from_utf8(bytes).map_err(|_| format!("{name} is not UTF-8 text"))
}

/// The content type of each part by its name, lower case, and under `*.xml` that of all others.
fn content_types(text: &str) -> Result<HashMap<String, String>, String> {
    let xml = Xml::parse(text)?;
    let mut out = HashMap::new();
    for (i, node) in xml.nodes.iter().enumerate() {
        let name = match node.name {
            "Override" => xml.attr(i, "PartName").map(|n| n.trim_start_matches('/').to_ascii_lowercase()),
            "Default" => xml.attr(i, "Extension").map(|e| format!("*.{}", e.to_ascii_lowercase())),
            _ => None,
        };
        out.extend(name.zip(xml.attr(i, "ContentType")));
    }
    Ok(out)
}

// ---- XML by position ----

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
/// The same in the strict form of the format.
const W_STRICT: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";

/// An element: its tags are `start..inner` and `inner_end..end`; one that is empty has no second tag.
#[derive(Debug)]
pub struct Node<'a> {
    /// Without its prefix.
    pub name: &'a str,
    /// Word's namespace, when it is of that.
    word: Option<&'static str>,
    pub parent: Option<usize>,
    pub start: usize,
    pub inner: usize,
    pub inner_end: usize,
    pub end: usize,
}

impl Node<'_> {
    /// Is it Word's element `name`?
    pub fn is(&self, name: &str) -> bool {
        self.word.is_some() && self.name == name
    }

    /// Is it an element of Word, whatever its name?
    pub fn is_word(&self) -> bool {
        self.word.is_some()
    }

    pub fn range(&self) -> Range<usize> {
        self.start..self.end
    }
}

/// The elements of a text, in the order they start.
pub struct Xml<'a> {
    pub text: &'a str,
    pub nodes: Vec<Node<'a>>,
}

impl<'a> Xml<'a> {
    pub fn parse(text: &'a str) -> Result<Xml<'a>, String> {
        // the reader does not count a byte order mark; a second one would shift every place
        let base = if text.starts_with('\u{feff}') { '\u{feff}'.len_utf8() } else { 0 };
        if text[base..].starts_with('\u{feff}') {
            return Err("its XML starts with two byte order marks".into());
        }
        let mut reader = Reader::from_str(&text[base..]);
        let mut nodes: Vec<Node> = Vec::new();
        let mut open: Vec<usize> = Vec::new();
        // the prefixes in force, each with its namespaces from the outermost; what each open element declared
        let mut bound: HashMap<String, Vec<String>> = HashMap::new();
        let mut declared: Vec<Vec<String>> = Vec::new();
        let mut in_force = 0;
        let damaged = |at: usize, why: String| format!("its XML is damaged at {at} ({why})");
        loop {
            let start = base + reader.buffer_position() as usize;
            let event = reader.read_event().map_err(|e| damaged(start, e.to_string()))?;
            let (tag, empty) = match event {
                Event::Start(e) => (e, false),
                Event::Empty(e) => (e, true),
                Event::End(_) => {
                    let i = open.pop().ok_or_else(|| damaged(start, "a tag closes nothing".into()))?;
                    (nodes[i].inner_end, nodes[i].end) = (start, base + reader.buffer_position() as usize);
                    for prefix in declared.pop().unwrap_or_default() {
                        bound.get_mut(&prefix).map(Vec::pop);
                        in_force -= 1;
                    }
                    continue;
                }
                Event::DocType(_) => return Err("its XML has a document type declaration".into()),
                Event::Eof => break,
                _ => continue,
            };
            // the namespaces first: they apply to the element itself
            let mut mine = Vec::new();
            for (n, attribute) in tag.attributes().with_checks(false).enumerate() {
                let attribute = attribute.map_err(|e| damaged(start, e.to_string()))?;
                if n >= ATTRS_MAX {
                    return Err(damaged(start, format!("a tag has more than {ATTRS_MAX} attributes")));
                }
                let key = String::from_utf8_lossy(attribute.key.as_ref()).into_owned();
                let prefix = if key == "xmlns" { Some("") } else { key.strip_prefix("xmlns:") };
                if let Some(prefix) = prefix {
                    let value = attribute.unescape_value().map_err(|e| damaged(start, e.to_string()))?;
                    bound.entry(prefix.to_string()).or_default().push(value.into_owned());
                    mine.push(prefix.to_string());
                    in_force += 1;
                    if in_force > NAMESPACES_MAX {
                        return Err(damaged(
                            start,
                            format!("more than {NAMESPACES_MAX} namespaces are declared at once"),
                        ));
                    }
                }
            }
            let full = std::str::from_utf8(tag.name().0).map_err(|e| damaged(start, e.to_string()))?;
            let (prefix, local) = full.split_once(':').unwrap_or(("", full));
            let word = match bound.get(prefix).and_then(|n| n.last()) {
                Some(n) if n == W => Some(W),
                Some(n) if n == W_STRICT => Some(W_STRICT),
                None if !prefix.is_empty() && prefix != "xml" => {
                    return Err(damaged(start, format!("the prefix {prefix} is not declared")))
                }
                _ => None,
            };
            let end = base + reader.buffer_position() as usize;
            // the name as it stands in the text, so that it lives as long as the text
            let at = text
                .get(start + 1..start + 1 + full.len())
                .filter(|n| *n == full)
                .ok_or_else(|| damaged(start, "a tag has no name".into()))?;
            let at = &at[full.len() - local.len()..];
            nodes.push(Node { name: at, word, parent: open.last().copied(), start, inner: end, inner_end: end, end });
            if empty {
                for prefix in mine {
                    bound.get_mut(&prefix).map(Vec::pop);
                    in_force -= 1;
                }
            } else {
                open.push(nodes.len() - 1);
                declared.push(mine);
            }
            if open.len() > DEPTH_MAX || nodes.len() > ELEMENTS_MAX {
                return Err("its XML is nested too deep or holds too many elements".into());
            }
        }
        if !open.is_empty() || nodes.is_empty() {
            return Err(damaged(text.len(), "it ends too early".into()));
        }
        Ok(Xml { text, nodes })
    }

    fn tag(&self, i: usize) -> BytesStart<'a> {
        let n = &self.nodes[i];
        let text = self.text[n.start + 1..n.inner - 1].trim_end_matches('/');
        let name = text.find(|c: char| c.is_ascii_whitespace()).unwrap_or(text.len());
        BytesStart::from_content(text, name)
    }

    /// The attribute of this name, whatever its prefix.
    pub fn attr(&self, i: usize, name: &str) -> Option<String> {
        let tag = self.tag(i);
        let found =
            tag.attributes().with_checks(false).flatten().find(|a| a.key.local_name().as_ref() == name.as_bytes())?;
        found.unescape_value().ok().map(|v| v.into_owned())
    }

    /// The text inside an element, without its tags.
    pub fn text_of(&self, i: usize) -> Result<String, String> {
        let n = &self.nodes[i];
        let mut reader = Reader::from_str(&self.text[n.inner..n.inner_end]);
        let mut out = String::new();
        let bad = |e: &dyn std::fmt::Display| format!("its XML is damaged ({e})");
        loop {
            match reader.read_event().map_err(|e| bad(&e))? {
                Event::Text(t) => out.push_str(&t.xml_content().map_err(|e| bad(&e))?),
                Event::CData(t) => out.push_str(&t.xml_content().map_err(|e| bad(&e))?),
                Event::GeneralRef(r) => out.push(character(&r).ok_or_else(|| bad(&"an unknown entity"))?),
                Event::Eof => return Ok(out),
                _ => {}
            }
        }
    }

    /// The elements inside another one.
    pub fn inside(&self, i: usize) -> Range<usize> {
        let end = self.nodes[i].end;
        i + 1..i + 1 + self.nodes[i + 1..].partition_point(|n| n.start < end)
    }

    /// The direct children of this name.
    pub fn children<'s>(&'s self, i: usize, name: &'s str) -> impl Iterator<Item = usize> + 's {
        self.inside(i).filter(move |c| self.nodes[*c].parent == Some(i) && self.nodes[*c].name == name)
    }

    /// The paragraph an element stands in.
    pub fn paragraph(&self, i: usize) -> Option<usize> {
        std::iter::successors(Some(i), |i| self.nodes[*i].parent).find(|i| self.nodes[*i].is("p"))
    }

    /// Does the tag declare a prefix of its own? What replaces the tag would lose it.
    pub fn declares(&self, i: usize) -> bool {
        self.text[self.nodes[i].start..self.nodes[i].inner].contains("xmlns")
    }

    /// How an element of Word is written where this one stands: the prefix, and what its tag has to declare.
    pub fn prefix(&self, i: usize) -> (&'a str, String) {
        let tag = &self.text[self.nodes[i].start + 1..self.nodes[i].inner];
        match tag[..tag.find(self.nodes[i].name).unwrap_or(0)].strip_suffix(':') {
            Some(p) if !self.declares(i) => (p, String::new()),
            _ => ("w", format!(" xmlns:w=\"{}\"", self.nodes[i].word.unwrap_or(W))),
        }
    }
}

fn character(r: &BytesRef) -> Option<char> {
    match r.decode().ok()?.as_ref() {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => r.resolve_char_ref().ok()?,
    }
}

/// Ranges of a text and what replaces each. They do not overlap.
pub type Edits = Vec<(Range<usize>, String)>;

/// The text with these replacements. Err when the result would not be whole XML: nothing may reach Word then.
pub fn edited(text: &str, mut edits: Edits) -> Result<String, String> {
    edits.sort_by_key(|(r, _)| (r.start, r.end));
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (range, new) in &edits {
        out.push_str(text.get(at..range.start).ok_or("internal: two changes of one place")?);
        out.push_str(new);
        at = range.end;
    }
    out.push_str(&text[at..]);
    Xml::parse(&out).map_err(|e| format!("internal: {e}"))?;
    Ok(out)
}

// ---- Fields ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum What {
    Begin,
    Separate,
    End,
    /// Any other content of a run.
    Content,
}

/// What a run holds, in document order. A field written as one element (`fldSimple`) gives all three marks.
#[derive(Debug)]
pub struct Item {
    pub node: usize,
    pub what: What,
    pub simple: bool,
    /// The text it belongs to: the body, one note, one text box, ...
    pub story: usize,
    /// Marked as deleted by a tracked change.
    pub deleted: bool,
}

/// A field. `begin`, `separate` and `end` are places in [`Fields::items`].
#[derive(Debug)]
pub struct Field {
    pub begin: usize,
    pub separate: Option<usize>,
    pub end: Option<usize>,
    /// Its own code, without that of the fields inside it.
    pub code: String,
    /// The field around it.
    pub within: Option<usize>,
    pub in_box: bool,
}

impl Field {
    /// The name of an `ADDIN` field, such as `EN.CITE`, and what follows it.
    pub fn addin(&self) -> Option<(&str, &str)> {
        let code = self.code.trim_start();
        let rest = code.get(5..).filter(|_| code[..5].eq_ignore_ascii_case("ADDIN"))?.trim_start();
        Some(rest.split_at(rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '.')).unwrap_or(rest.len())))
    }

    pub fn is_addin(&self, name: &str) -> bool {
        self.addin().is_some_and(|(n, _)| n.eq_ignore_ascii_case(name))
    }
}

pub struct Fields {
    pub items: Vec<Item>,
    /// In the order they begin.
    pub fields: Vec<Field>,
}

/// What is open while the elements are read: a text of its own, or a `fldSimple`.
struct Open {
    end: usize,
    story: Option<usize>,
    simple: Option<usize>,
}

impl Fields {
    pub fn read(xml: &Xml) -> Result<Fields, String> {
        let mut out = Fields { items: Vec::new(), fields: Vec::new() };
        // for each story whether it is in a text box, and its open fields
        let mut stories: Vec<(bool, Vec<usize>)> = vec![(false, Vec::new())];
        let mut now = 0;
        let mut open: Vec<Open> = Vec::new();
        let (mut deleted, mut skipped) = (0, 0);
        for (i, node) in xml.nodes.iter().enumerate() {
            while let Some(o) = open.pop_if(|o| o.end <= node.start) {
                out.close(&o, &mut now, &mut stories);
            }
            if node.start < skipped {
                continue;
            }
            let word = node.word.is_some();
            match node.name {
                "del" | "moveFrom" if word => deleted = deleted.max(node.end),
                // a second form of the same content
                "Fallback" if !word => skipped = node.end,
                "txbxContent" | "footnote" | "endnote" | "comment" if word => {
                    open.push(Open { end: node.end, story: Some(now), simple: None });
                    stories.push((stories[now].0 || node.name == "txbxContent", Vec::new()));
                    now = stories.len() - 1;
                }
                "Choice" if !word => {
                    open.push(Open { end: node.end, story: Some(now), simple: None });
                    stories.push((true, Vec::new()));
                    now = stories.len() - 1;
                }
                "fldSimple" if word => {
                    let item = |what| Item { node: i, what, simple: true, story: now, deleted: node.start < deleted };
                    out.begin(item(What::Begin), &mut stories[now])?;
                    let f = out.fields.len() - 1;
                    out.fields[f].code = xml.attr(i, "instr").unwrap_or_default();
                    out.fields[f].separate = Some(out.items.len());
                    out.items.push(item(What::Separate));
                    open.push(Open { end: node.end, story: None, simple: Some(i) });
                }
                "rPr" => {}
                _ if !node.parent.is_some_and(|p| xml.nodes[p].is("r")) => {}
                _ => {
                    let what = match node.is("fldChar").then(|| xml.attr(i, "fldCharType")).flatten().as_deref() {
                        Some("begin") => What::Begin,
                        Some("separate") => What::Separate,
                        Some("end") => What::End,
                        _ => What::Content,
                    };
                    let item = Item { node: i, what, simple: false, story: now, deleted: node.start < deleted };
                    let at = out.items.len();
                    let last = stories[now].1.last().copied();
                    match (what, last) {
                        (What::Begin, _) => {
                            out.begin(item, &mut stories[now])?;
                            continue;
                        }
                        (What::Separate, Some(f)) => out.fields[f].separate = out.fields[f].separate.or(Some(at)),
                        (What::End, Some(f)) => {
                            out.fields[f].end = Some(at);
                            stories[now].1.pop();
                        }
                        // of a code that a tracked change replaced, the new one counts
                        (What::Content, Some(f))
                            if out.fields[f].separate.is_none()
                                && (!item.deleted || out.items[out.fields[f].begin].deleted) =>
                        {
                            out.fields[f].code.push_str(&written(xml, i)?);
                        }
                        _ => {}
                    }
                    out.items.push(item);
                }
            }
        }
        while let Some(o) = open.pop() {
            out.close(&o, &mut now, &mut stories);
        }
        Ok(out)
    }

    fn begin(&mut self, item: Item, (in_box, open): &mut (bool, Vec<usize>)) -> Result<(), String> {
        if open.len() >= FIELD_DEPTH_MAX {
            return Err(format!("it holds more than {FIELD_DEPTH_MAX} fields inside one another"));
        }
        let begin = self.items.len();
        self.fields.push(Field {
            begin,
            separate: None,
            end: None,
            code: String::new(),
            within: open.last().copied(),
            in_box: *in_box,
        });
        open.push(self.fields.len() - 1);
        self.items.push(item);
        Ok(())
    }

    fn close(&mut self, o: &Open, now: &mut usize, stories: &mut [(bool, Vec<usize>)]) {
        if let Some(before) = o.story {
            *now = before;
        }
        let Some(node) = o.simple else { return };
        // the fields that did not end inside it never will
        while let Some(f) = stories[*now].1.pop() {
            let item = &self.items[self.fields[f].begin];
            if item.node == node {
                let deleted = item.deleted;
                self.fields[f].end = Some(self.items.len());
                self.items.push(Item { node, what: What::End, simple: true, story: *now, deleted });
                return;
            }
        }
    }

    /// The items of the story of `field` in this range.
    pub fn items_of<'s>(&'s self, field: &Field, range: Range<usize>) -> impl Iterator<Item = (usize, &'s Item)> + 's {
        let story = self.items[field.begin].story;
        range.clone().zip(&self.items[range]).filter(move |(_, item)| item.story == story)
    }

    /// The fields that begin between two items, in the story of `f`.
    pub fn fields_in(&self, f: usize, range: Range<usize>) -> impl Iterator<Item = &Field> + '_ {
        let story = self.items[self.fields[f].begin].story;
        self.fields[f + 1..]
            .iter()
            .take_while(move |g| g.begin < range.end)
            .filter(move |g| g.begin >= range.start && self.items[g.begin].story == story)
    }

    /// The change that deletes the data of a `fldSimple`.
    pub fn simple_data(&self, xml: &Xml, at: usize) -> Edits {
        xml.children(self.items[at].node, "fldData").map(|i| (xml.nodes[i].range(), String::new())).collect()
    }

    /// Delete an item: the element, or the tag of a `fldSimple` that stands for it.
    pub fn delete(&self, xml: &Xml, at: usize, edits: &mut Edits) {
        let item = &self.items[at];
        let n = &xml.nodes[item.node];
        match (item.simple, item.what) {
            (false, _) => edits.push((n.range(), String::new())),
            (true, What::Begin) => {
                edits.push((n.start..n.inner, String::new()));
                edits.extend(self.simple_data(xml, at));
            }
            (true, What::End) => edits.push((n.inner_end..n.end, String::new())),
            (true, _) => {}
        }
    }
}

/// What an element in a run stands for as text.
pub fn written(xml: &Xml, i: usize) -> Result<String, String> {
    Ok(match xml.nodes[i].name {
        "t" | "delText" | "instrText" | "delInstrText" => xml.text_of(i)?,
        "tab" => "\t".into(),
        "br" | "cr" => "\n".into(),
        "noBreakHyphen" => "\u{2011}".into(),
        _ => String::new(),
    })
}
