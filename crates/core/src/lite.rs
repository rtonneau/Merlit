//! The `.lite.md` text of a paper from its raw OCR response (`assets/ocr.json`, or `assets/ocr.si.json`
//! for its supplement), and the rebuild decision of `merlit build lite`.
//!
//! [`lite_text`] is the converter's own pipeline, ported from the former `tools/ocr/mistral-ocr.py` (`convert`:
//! pages joined behind their page markers, figure links pointed at `assets/`, linked tables inlined,
//! the reference section replaced by a pointer to `assets/references.md`, numeric citations linked
//! to it) followed by [`crate::mdtrim::trim`]. It gives the text mistral-ocr.py wrote (and `merlit ocr` writes), byte for byte,
//! so a rebuild reproduces a converted paper. Only the text and the converter's warnings are made
//! here: the figures and `references.md` are the converter's business.
//!
//! [`rebuild`] decides what a rebuild does with the current text, given the paper's corrections
//! (`corrections.yaml`, see [`crate::corrections`]): write the rebuilt text when it equals the current
//! one apart from page markers, or apart from the corrections not applied yet; refuse otherwise (a
//! hand edit), unless forced.
//!
//! Python semantics kept: the regexes use Python's `\s` and `\w` classes, `\d` and `int()` take any
//! Unicode decimal digit, `strip` is Python's, figure ids are file names as Python's `Path(id).name`
//! reads them on this platform (`\` separates folders on Windows), and a figure's data counts as
//! usable when Python 3.14's strict `base64.b64decode(data, validate=True)` accepts it. Values of an
//! unexpected JSON type, on which mistral-ocr.py would stop with a Python error, are read as absent.

use std::collections::HashSet;
use std::sync::OnceLock;

use regex::{NoExpand, Regex};
use serde_json::Value;

use crate::corrections::{self, Correction};
use crate::difflib;
use crate::mdtrim;
use crate::pytext::{float_repr, int_of_digits, is_word, lstrip, py_regex, rstrip, splitlines, strip};

/// Where the reference list goes, and what the citations link to.
pub const REFS_LINK: &str = "assets/references.md";
/// The prefix of a supplement's figure names (`img-0.jpeg` -> `si-img-0.jpeg`).
pub const SI_IMAGE_PREFIX: &str = "si-";
/// The warning of a conversion that found no reference list.
pub const NO_REFERENCES: &str = "No reference list found; assets/references.md is not written.";
/// The error of an OCR response with no page.
pub const NO_PAGES: &str = "OCR response has no pages; nothing was written.";

/// File name of a paper's text: `<folder>.lite.md`, or `<folder>.si.lite.md` for its supplement.
pub fn lite_name(folder: &str, si: bool) -> String {
    if si {
        format!("{folder}.si.lite.md")
    } else {
        format!("{folder}.lite.md")
    }
}

/// File name of a paper's raw OCR response: `ocr.json`, or `ocr.si.json` for its supplement.
pub fn ocr_name(si: bool) -> &'static str {
    if si {
        "ocr.si.json"
    } else {
        "ocr.json"
    }
}

// ---- Python values ------------------------------------------------------------

fn get<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.as_object()?.get(key)
}

/// Python's truth value of a JSON value.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// `x.get(key) or ""` for a text field.
fn text_field<'a>(v: &'a Value, key: &str) -> &'a str {
    get(v, key).and_then(Value::as_str).unwrap_or("")
}

/// `x.get(key) or []` for a list field.
fn list_field<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    get(v, key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

/// `str(x.get(key) or "")`.
fn id_field(v: &Value, key: &str) -> String {
    match get(v, key) {
        Some(x) if truthy(x) => match x {
            Value::String(s) => s.clone(),
            Value::Bool(_) => "True".into(),
            Value::Number(n) => match (n.as_i64(), n.as_u64()) {
                (Some(i), _) => i.to_string(),
                (_, Some(u)) => u.to_string(),
                _ => float_repr(n.as_f64().unwrap_or(0.0)),
            },
            other => other.to_string(),
        },
        _ => String::new(),
    }
}

/// `Path(id).name`: the last component of a path, `.` components and a Windows drive ignored.
fn path_name(id: &str) -> String {
    let rest = if cfg!(windows) {
        let b = id.as_bytes();
        if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
            &id[2..]
        } else {
            id
        }
    } else {
        id
    };
    let mut parts = rest.split(|c| c == '/' || (cfg!(windows) && c == '\\'));
    parts.rfind(|p| !p.is_empty() && *p != ".").unwrap_or("").to_string()
}

/// Python 3.14's `base64.b64decode(data, validate=True)`: the bytes of `data` when it is base64
/// letters, then the padding that completes the last quad and nothing after it; None otherwise.
pub fn strict_base64(data: &str) -> Option<Vec<u8>> {
    let body = data.trim_end_matches('=');
    let pads = data.len() - body.len();
    if !body.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/') {
        return None;
    }
    if !matches!((body.len() % 4, pads), (0, 0) | (2, 2) | (3, 1)) {
        return None;
    }
    let value = |b: u8| -> u32 {
        match b {
            b'A'..=b'Z' => u32::from(b - b'A'),
            b'a'..=b'z' => u32::from(b - b'a') + 26,
            b'0'..=b'9' => u32::from(b - b'0') + 52,
            b'+' => 62,
            _ => 63,
        }
    };
    let mut out = Vec::with_capacity(body.len() * 3 / 4);
    for quad in body.as_bytes().chunks(4) {
        let n = quad.iter().enumerate().fold(0u32, |acc, (i, b)| acc | (value(*b) << (18 - 6 * i)));
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&bytes[..quad.len() - 1]);
    }
    Some(out)
}

/// mistral-ocr.py `decode_image`: the figure's bytes, or None when its data is not usable.
fn decode_image(data: Option<&Value>) -> Option<Vec<u8>> {
    let data = data.and_then(Value::as_str).filter(|d| !d.is_empty())?;
    let data = if data.starts_with("data:") { data.split_once(',').map_or(data, |(_, b)| b) } else { data };
    strict_base64(data)
}

// ---- conversion ---------------------------------------------------------------

/// What the conversion of an OCR response made (mistral-ocr.py's `Conversion`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Conversion {
    /// The full Markdown text, with page markers.
    pub markdown: String,
    /// The figures to write in `assets/`: (file name, bytes), in the order a Python dict keeps them.
    pub images: Vec<(String, Vec<u8>)>,
    /// The Markdown tables (their rule lines) in the text.
    pub tables: usize,
    /// The reference list: (number, text).
    pub references: Vec<(u64, String)>,
    /// The reference list is numbered (citations can be linked).
    pub numbered: bool,
    /// The citations linked.
    pub citations: usize,
    /// The pages of the response.
    pub pages: usize,
    /// The converter's warnings, in order.
    pub warnings: Vec<String>,
}

fn link_re(id: &str) -> Regex {
    py_regex(&format!(r"\]\(\s*{}\s*\)", regex::escape(id)))
}

/// Join the pages' Markdown, each behind its page marker; point figure links at `assets/` and inline
/// linked tables.
pub fn assemble_pages(doc: &Value, conv: &mut Conversion) -> Result<String, String> {
    let pages = get(doc, "pages").and_then(Value::as_array).filter(|p| !p.is_empty()).ok_or(NO_PAGES)?;
    let mut seen: HashSet<String> = HashSet::new();
    let mut parts = Vec::with_capacity(pages.len());
    for (position, page) in pages.iter().enumerate() {
        let mut text = text_field(page, "markdown").to_string();
        let index = match get(page, "index") {
            None => position as i64,
            Some(v) => {
                v.as_i64().ok_or_else(|| format!("OCR response page {position}: index {v} is not an integer"))?
            }
        };
        for image in list_field(page, "images") {
            let image_id = id_field(image, "id");
            if image_id.is_empty() {
                continue;
            }
            let mut name = path_name(&image_id);
            if seen.contains(&name) {
                name = format!("p{index}-{name}");
            }
            seen.insert(name.clone());
            let Some(blob) = decode_image(get(image, "image_base64")) else {
                conv.warnings
                    .push(format!("Page {index}: image {image_id} has no usable data; its link is left as is."));
                continue;
            };
            match conv.images.iter_mut().find(|(n, _)| *n == name) {
                Some(slot) => slot.1 = blob,
                None => conv.images.push((name.clone(), blob)),
            }
            text = link_re(&image_id).replace_all(&text, NoExpand(&format!("](assets/{name})"))).into_owned();
        }
        for table in list_field(page, "tables") {
            let (Some(Value::String(id)), Some(Value::String(content))) = (get(table, "id"), get(table, "content"))
            else {
                continue;
            };
            if id.is_empty() {
                continue;
            }
            let re = py_regex(&format!(r"\[[^\]]*\]\(\s*{}\s*\)", regex::escape(id)));
            text = re.replace_all(&text, NoExpand(strip(content))).into_owned();
        }
        // Each page opens with its marker (1-based PDF page index), see mdtrim.
        let text = strip(&text);
        let marker = mdtrim::page_marker(index + 1);
        parts.push(if text.is_empty() { marker } else { format!("{marker}\n\n{text}") });
    }
    conv.pages = pages.len();
    Ok(parts.join("\n\n"))
}

/// mistral-ocr.py's `REF_HEADING`: a line (stripped) that heads a reference list.
pub fn ref_heading() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        let words = "references(?: and notes)?|bibliography|literature cited|works cited|cited literature"
            .replace('i', "[iıİ]");
        py_regex(&format!(r"^(?:#+\s*)?(?:\d+\.?\s*)?\**\s*(?i:{words})\s*\**\s*:?\s*$"))
    })
}

fn ref_entries() -> &'static [Regex; 3] {
    static RE: OnceLock<[Regex; 3]> = OnceLock::new();
    RE.get_or_init(|| {
        [
            py_regex(r"^\s*(?:[-*]\s*)?\[(\d{1,4})\]\s*(.+)$"),
            py_regex(r"^\s*(?:[-*]\s*)?(\d{1,4})[.)]\s+(.+)$"),
            // Python: (\d{1,4})\s+(?=[A-Z])(.+)
            py_regex(r"^\s*(?:[-*]\s*)?(\d{1,4})\s+([A-Z].*)$"),
        ]
    })
}

fn list_item() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| py_regex(r"^\s*[-*]\s+(.+)$"))
}

/// Split reference lines into entries; returns (entries, numbered).
pub fn parse_references(lines: &[&str]) -> (Vec<(u64, String)>, bool) {
    let filled = lines.iter().filter(|ln| !strip(ln).is_empty()).count();
    let mut entries: Vec<(u64, String)> = Vec::new();
    for pattern in ref_entries() {
        let mut found: Vec<(u64, String)> = Vec::new();
        for line in lines {
            if let Some(m) = pattern.captures(line) {
                let number = int_of_digits(&m[1]).unwrap_or(0);
                found.push((number, strip(&m[2]).to_string()));
            } else if let Some(last) = found.last_mut() {
                if !strip(line).is_empty() && !lstrip(line).starts_with('#') {
                    last.1.push(' ');
                    last.1.push_str(strip(line));
                }
            }
        }
        if found.len() >= (filled / 3).max(1) && found.len() > entries.len() {
            entries = found;
        }
    }
    if !entries.is_empty() {
        return (entries, true);
    }
    // Unnumbered list: list items, else blank-line separated paragraphs.
    let (mut items, mut current): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    for line in lines.iter().copied().chain([""]) {
        let bullet = list_item().captures(line);
        if bullet.is_some() || strip(line).is_empty() {
            if !current.is_empty() {
                items.push(current.join(" "));
            }
            current = bullet.map(|b| vec![strip(&b[1]).to_string()]).unwrap_or_default();
        } else {
            current.push(strip(line).to_string());
        }
    }
    let entries =
        items.into_iter().enumerate().filter(|(_, t)| !t.is_empty()).map(|(i, t)| (i as u64 + 1, t)).collect();
    (entries, false)
}

fn pointer_line(count: usize) -> String {
    format!("{count} entries, see [{REFS_LINK}]({REFS_LINK}).")
}

/// Move the reference section out of the main text into `conv.references`, leaving a pointer to
/// `assets/references.md`; the OCR's own reference blocks are the fallback when no heading is found.
pub fn split_references(markdown: &str, doc: &Value, conv: &mut Conversion) -> String {
    let lines: Vec<&str> = markdown.split('\n').collect();
    if let Some(start) = lines.iter().rposition(|ln| ref_heading().is_match(strip(ln))) {
        let end = (start + 1..lines.len()).find(|&i| lstrip(lines[i]).starts_with('#')).unwrap_or(lines.len());
        let body: Vec<&str> = lines[start + 1..end].iter().copied().filter(|ln| !mdtrim::is_marker(ln)).collect();
        let (entries, numbered) = parse_references(&body);
        if !entries.is_empty() {
            static HASHES: OnceLock<Regex> = OnceLock::new();
            let hashes = HASHES.get_or_init(|| py_regex(r"^\s*(#+)"));
            let level = hashes.captures(lines[start]).map_or("##".to_string(), |c| c[1].to_string());
            let mut pointer =
                vec![format!("{level} References"), String::new(), pointer_line(entries.len()), String::new()];
            conv.references = entries;
            conv.numbered = numbered;
            let runs_into = lines[start + 1..end].iter().rfind(|ln| mdtrim::is_marker(ln));
            if let (Some(marker), true) = (runs_into, end < lines.len()) {
                // the text after the references continues on that page
                pointer.push(strip(marker).to_string());
                pointer.push(String::new());
            }
            let mut out: Vec<String> = lines[..start].iter().map(|s| s.to_string()).collect();
            out.extend(pointer);
            out.extend(lines[end..].iter().map(|s| s.to_string()));
            return out.join("\n");
        }
    }
    // Fallback: the OCR's own reference blocks, when no heading was found.
    let blocks: Vec<&str> = list_field(doc, "pages")
        .iter()
        .flat_map(|p| list_field(p, "blocks"))
        .filter(|b| b.is_object() && get(b, "type").and_then(Value::as_str) == Some("references"))
        .map(|b| text_field(b, "content"))
        .collect();
    let text = blocks.iter().copied().filter(|b| !b.is_empty()).collect::<Vec<_>>().join("\n");
    let mut markdown = markdown.to_string();
    if !strip(&text).is_empty() {
        let lines: Vec<&str> = text.split('\n').collect();
        let (entries, numbered) = parse_references(&lines);
        if !entries.is_empty() {
            let count = entries.len();
            conv.references = entries;
            conv.numbered = numbered;
            for block in &blocks {
                if !strip(block).is_empty() && markdown.contains(block) {
                    markdown = markdown.replace(block, "");
                }
            }
            markdown = format!("{}\n\n## References\n\n{}\n", rstrip(&markdown), pointer_line(count));
        }
    }
    markdown
}

/// `'3-5, 9'` -> `[3, 4, 5, 9]`; None for a malformed or huge range.
pub fn expand_numbers(spec: &str) -> Option<Vec<u64>> {
    static DASH: OnceLock<Regex> = OnceLock::new();
    let dash = DASH.get_or_init(|| py_regex(r"\s*[-–]\s*"));
    let mut numbers = Vec::new();
    for part in spec.split(',') {
        let bounds: Vec<u64> = dash.split(strip(part)).map(int_of_digits).collect::<Option<_>>()?;
        match bounds.as_slice() {
            [n] => numbers.push(*n),
            [a, b] if a < b && *b <= a + 200 => numbers.extend(*a..=*b),
            _ => return None,
        }
    }
    Some(numbers)
}

fn math_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)\$\$.*?\$\$|\$[^$\n]+\$|\\\(.*?\\\)|\\\[.*?\\\]").expect("math regex"))
}

/// mistral-ocr.py's `CITATION.sub(link, s)`: `[12]`, `[3-5]`, `[1, 4]` linked when every number
/// is a reference; not after `]`, `!`, `\` or a word character, nor before `(`, `[` or `:`.
fn link_citations_in(s: &str, known: &HashSet<u64>, count: &mut usize) -> String {
    static BODY: OnceLock<Regex> = OnceLock::new();
    let body = BODY.get_or_init(|| py_regex(r"^\[(\d{1,4}(?:\s*[-–,]\s*\d{1,4})*)\]"));
    static DIGITS: OnceLock<Regex> = OnceLock::new();
    let digits = DIGITS.get_or_init(|| Regex::new(r"\d+").expect("digits regex"));
    let mut out = String::with_capacity(s.len());
    let (mut last, mut pos) = (0, 0);
    while let Some(off) = s[pos..].find('[') {
        let start = pos + off;
        pos = start + 1;
        let Some(m) = body.captures(&s[start..]) else {
            continue;
        };
        let end = start + m[0].len();
        let prev_ok = s[..start].chars().next_back().is_none_or(|c| !(matches!(c, ']' | '!' | '\\') || is_word(c)));
        let next_ok = s[end..].chars().next().is_none_or(|c| !matches!(c, '(' | '[' | ':'));
        if !(prev_ok && next_ok) {
            continue;
        }
        let linked = match expand_numbers(&m[1]) {
            Some(numbers) if !numbers.is_empty() && numbers.iter().all(|n| known.contains(n)) => {
                *count += 1;
                let inner =
                    digits.replace_all(&m[1], |d: &regex::Captures| format!("[{0}]({REFS_LINK}#ref-{0})", &d[0]));
                format!("[{inner}]")
            }
            _ => m[0].to_string(),
        };
        out.push_str(&s[last..start]);
        out.push_str(&linked);
        last = end;
        pos = end;
    }
    out.push_str(&s[last..]);
    out
}

/// Link numeric citations `[12]`, `[3-5]`, `[1, 4]` outside math to `references.md`.
pub fn link_citations(markdown: &str, conv: &mut Conversion) -> String {
    if !conv.numbered || conv.references.is_empty() {
        return markdown.to_string();
    }
    let known: HashSet<u64> = conv.references.iter().map(|(n, _)| *n).collect();
    let mut count = 0;
    let mut out = String::with_capacity(markdown.len() + markdown.len() / 8);
    let mut last = 0;
    for math in math_re().find_iter(markdown) {
        out.push_str(&link_citations_in(&markdown[last..math.start()], &known, &mut count));
        out.push_str(math.as_str());
        last = math.end();
    }
    out.push_str(&link_citations_in(&markdown[last..], &known, &mut count));
    conv.citations += count;
    out
}

fn table_rule() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| py_regex(r"(?m)^\s*\|?\s*:?-{3,}:?\s*(\|\s*:?-{3,}:?\s*)*\|?\s*$"))
}

/// The conversion of an OCR response: pages joined, figures decoded, references split off,
/// citations linked, tables counted.
pub fn convert(doc: &Value) -> Result<Conversion, String> {
    let mut conv = Conversion::default();
    let markdown = assemble_pages(doc, &mut conv)?;
    let markdown = split_references(&markdown, doc, &mut conv);
    let markdown = link_citations(&markdown, &mut conv);
    conv.tables = table_rule().find_iter(&markdown).count();
    conv.markdown = format!("{}\n", strip(&mdtrim::collapse_blank_lines(&markdown)));
    if conv.references.is_empty() {
        conv.warnings.push(NO_REFERENCES.into());
    }
    Ok(conv)
}

/// A copy of a supplement's OCR response whose figure ids carry the `si-` prefix
/// (`img-0.jpeg` -> `si-img-0.jpeg`), in the ids and in the Markdown links to them.
///
/// Mistral names figures `img-N.jpeg` in every PDF, so the SI's would clash with the main text's
/// files in `assets/`; the saved `assets/ocr.si.json` keeps the original ids. mistral-ocr.py
/// `--si` converts the same copy, so both give the same text.
pub fn prefix_si_images(doc: &Value) -> Value {
    let mut doc = doc.clone();
    let Some(pages) = doc.get_mut("pages").and_then(Value::as_array_mut) else {
        return doc;
    };
    for page in pages.iter_mut() {
        if !page.is_object() {
            continue;
        }
        let mut text = text_field(page, "markdown").to_string();
        if let Some(images) = page.get_mut("images").and_then(Value::as_array_mut) {
            for image in images.iter_mut() {
                let old = id_field(image, "id");
                if old.is_empty() {
                    continue;
                }
                let new = format!("{SI_IMAGE_PREFIX}{}", path_name(&old));
                text = link_re(&old).replace_all(&text, NoExpand(&format!("]({new})"))).into_owned();
                if let Some(obj) = image.as_object_mut() {
                    obj.insert("id".into(), Value::String(new));
                }
            }
        }
        if let Some(obj) = page.as_object_mut() {
            obj.insert("markdown".into(), Value::String(text));
        }
    }
    doc
}

/// The `.lite.md` text of an OCR response (with page markers) and the converter's warnings. With
/// `si`, the response is a supplement's: its figures get the `si-` prefix ([`prefix_si_images`]).
/// Err for a response with no page (or a page index that is not an integer).
pub fn lite_text(doc: &Value, si: bool) -> Result<(String, Vec<String>), String> {
    let conv = if si { convert(&prefix_si_images(doc))? } else { convert(doc)? };
    Ok((mdtrim::trim(&conv.markdown).text, conv.warnings))
}

// ---- the rebuild ----------------------------------------------------------------

/// What [`rebuild`] decided for one text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Status {
    /// The corrections could not be read or applied: nothing written.
    Corrections,
    /// The text differs from the rebuild apart from markers and corrections: nothing written.
    Differs,
    /// A differing text overwritten (`--force`).
    Forced,
    /// No OCR response: nothing written.
    Skipped,
    /// The text already equals the rebuild.
    Unchanged,
    /// The rebuild written.
    Written,
}

impl Status {
    /// The word the command prints.
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Corrections => "corrections",
            Status::Differs => "differs",
            Status::Forced => "forced",
            Status::Skipped => "skipped",
            Status::Unchanged => "unchanged",
            Status::Written => "written",
        }
    }
}

/// The decision of [`rebuild`]: the status, the lines printed under it, and the text to write.
#[derive(Debug, Clone, PartialEq)]
pub struct Rebuilt {
    pub status: Status,
    pub details: Vec<String>,
    /// The text to write in place of the current one; None writes nothing.
    pub write: Option<String>,
}

/// A few unified-diff lines of `old` -> `new` (at most `limit`, each cut to 140 characters), and the
/// count of changed lines, as `"N changed line(s)"`.
pub fn diff_summary(old: &str, new: &str, limit: usize) -> (String, Vec<String>) {
    let a = splitlines(old);
    let b = splitlines(new);
    let changed: Vec<String> = difflib::unified_diff(&a, &b, "current", "rebuilt", 0)
        .into_iter()
        .filter(|d| (d.starts_with('+') || d.starts_with('-')) && !d.starts_with("+++") && !d.starts_with("---"))
        .collect();
    let head = changed.iter().take(limit).map(|d| d.chars().take(140).collect()).collect();
    (format!("{} changed line(s)", changed.len()), head)
}

/// Decide the rebuild of one text of a paper.
///
/// `current` is the text on disk (None: no file); `raw` the rebuild before corrections and
/// `warnings` the converter's; `corrections` the paper's entries for this text (main or SI), or the
/// errors of its `corrections.yaml`. A supplement text that does not exist yet is written as rebuilt.
/// A text is written only when it equals the rebuild apart from page markers, or equals the raw
/// rebuild with only some of the corrections applied (entries just added, anywhere in the list);
/// otherwise the difference is reported and nothing is written, which protects hand edits, unless
/// `force`. A correction that cannot apply blocks the rebuild, forced or not.
pub fn rebuild(
    current: Option<&str>,
    raw: &str,
    warnings: &[String],
    corrections: Result<&[Correction], &[String]>,
    si: bool,
    force: bool,
) -> Rebuilt {
    let entries = match corrections {
        Err(errors) => {
            return Rebuilt { status: Status::Corrections, details: [errors, warnings].concat(), write: None };
        }
        Ok(entries) => entries,
    };
    let (states, problems) = corrections::apply(raw, entries);
    if !problems.is_empty() {
        return Rebuilt { status: Status::Corrections, details: [problems.as_slice(), warnings].concat(), write: None };
    }
    let new = states.last().expect("states holds the raw text").clone();
    let Some(old) = current.or(if si { None } else { Some("") }) else {
        // a supplement OCR response with no text yet: the first build
        return Rebuilt { status: Status::Written, details: warnings.to_vec(), write: Some(new) };
    };
    // The current text may predate some corrections (entries added to the list, anywhere in it):
    // accept it when it is the raw text with the entries that look applied, applied, and nothing else.
    let done = corrections::applied_in(old, entries);
    let partial = corrections::apply(raw, &done).0.pop().expect("states holds the raw text");
    let stripped = mdtrim::strip_markers(old);
    let new_stripped = mdtrim::strip_markers(&new);
    if stripped != new_stripped && stripped != mdtrim::strip_markers(&partial) {
        let (count, head) = diff_summary(&stripped, &new_stripped, if force { 40 } else { 8 });
        let mut details = vec![format!("text differs apart from page markers and corrections: {count}")];
        details.extend(head);
        details.extend(warnings.iter().cloned());
        if !force {
            details.push("use --force to overwrite it with the rebuild".into());
            return Rebuilt { status: Status::Differs, details, write: None };
        }
        return Rebuilt { status: Status::Forced, details, write: Some(new) };
    }
    if new == old {
        return Rebuilt { status: Status::Unchanged, details: warnings.to_vec(), write: None };
    }
    Rebuilt { status: Status::Written, details: warnings.to_vec(), write: Some(new) }
}

#[cfg(test)]
mod tests {
    //! tests/test_lite.py, converter section (ported; mistral-ocr.py and test_lite.py are gone),
    //! and the conversion details mistral-ocr.py gave (outputs of Python 3.14).
    use serde_json::json;

    use super::*;

    fn pages(texts: &[&str], first: i64) -> Value {
        json!({"pages": texts.iter().enumerate().map(|(i, t)| json!({"index": first + i as i64, "markdown": t, "images": [], "tables": []})).collect::<Vec<_>>()})
    }

    // test_assemble_pages_uses_one_based_pdf_page_index
    #[test]
    fn assemble_pages_uses_one_based_pdf_page_index() {
        let mut conv = Conversion::default();
        let text = assemble_pages(&pages(&["first", "second"], 4), &mut conv).unwrap();
        assert_eq!(text, "<!-- page 5 -->\n\nfirst\n\n<!-- page 6 -->\n\nsecond");
    }

    // test_references_section_ignores_markers_and_keeps_the_page_it_runs_into
    #[test]
    fn references_section_ignores_markers_and_keeps_the_page_it_runs_into() {
        let doc = pages(
            &["# Intro\n\nbody", "## References\n\n[1] Doe A. First.", "[2] Roe B. Second.\n\n## Appendix\n\nextra"],
            0,
        );
        let conv = convert(&doc).unwrap();
        assert_eq!(conv.references.iter().map(|(n, _)| *n).collect::<Vec<_>>(), [1, 2]);
        assert!(conv.references.iter().all(|(_, t)| !t.contains("page")));
        let md = &conv.markdown;
        assert!(md.find("<!-- page 3 -->").unwrap() < md.find("## Appendix").unwrap());
        assert_eq!(md.matches("<!-- page 3 -->").count(), 1);
    }

    #[test]
    fn no_pages_is_an_error_and_an_index_defaults_to_the_position() {
        assert_eq!(convert(&json!({"pages": []})).unwrap_err(), NO_PAGES);
        assert_eq!(convert(&json!({})).unwrap_err(), NO_PAGES);
        let conv = convert(&json!({"pages": [{"markdown": "a"}, {"markdown": null}]})).unwrap();
        assert_eq!(conv.markdown, "<!-- page 1 -->\n\na\n\n<!-- page 2 -->\n");
        assert_eq!(conv.warnings, [NO_REFERENCES]);
    }

    #[test]
    fn citations_are_linked_outside_math_only_to_known_references() {
        let doc = pages(
            &[
                "Text [1], [2-3], [1, 3] and [9]; $x[1]$ a[1] ![1] [1](u) [1]: \\[1] [3–1] $$[2]$$ [2]",
                "## References\n\n[1] A.\n[2] B.\n[3] C.",
            ],
            0,
        );
        let conv = convert(&doc).unwrap();
        let first = conv.markdown.split("\n\n").nth(1).unwrap();
        let l = |n: u32| format!("[{n}](assets/references.md#ref-{n})");
        assert_eq!(
            first,
            format!(
                "Text [{}], [{}-{}], [{}, {}] and [9]; $x[1]$ a[1] ![1] [1](u) [1]: \\[1] [3–1] $$[2]$$ [{}]",
                l(1),
                l(2),
                l(3),
                l(1),
                l(3),
                l(2)
            )
        );
        assert_eq!(conv.citations, 4);
    }

    #[test]
    fn figures_get_assets_links_or_a_warning_and_tables_are_inlined() {
        let doc = json!({"pages": [
            {"index": 0, "markdown": "![a](img-0.jpeg) ![b]( img-1.jpeg ) [t](tbl-0.md)",
             "images": [{"id": "img-0.jpeg", "image_base64": "data:image/jpeg;base64,QUJD"},
                        {"id": "img-1.jpeg", "image_base64": "QUJ"}],
             "tables": [{"id": "tbl-0.md", "content": "\n| a |\n|---|\n"}]},
            {"index": 1, "markdown": "![c](img-0.jpeg)", "images": [{"id": "img-0.jpeg", "image_base64": "data:,"}]},
        ]});
        let conv = convert(&doc).unwrap();
        assert_eq!(
            conv.markdown,
            "<!-- page 1 -->\n\n![a](assets/img-0.jpeg) ![b]( img-1.jpeg ) | a |\n|---|\n\n<!-- page 2 -->\n\n![c](assets/p1-img-0.jpeg)\n"
        );
        assert_eq!(
            conv.warnings,
            ["Page 0: image img-1.jpeg has no usable data; its link is left as is.", NO_REFERENCES]
        );
    }

    #[test]
    fn strict_base64_is_pythons() {
        for (s, ok) in [
            ("", true),
            ("AAAA", true),
            ("AAAA==", false),
            ("AB==", true),
            ("ABC=", true),
            ("A", false),
            ("AB=", false),
            ("=", false),
            ("AB==\n", false),
            ("AB=C", false),
            ("ABC", false),
            ("AB===", false),
            ("ABC==", false),
            ("Q UJD", false),
            ("QUI=QUI=", false),
            ("QUJD", true),
            ("é", false),
        ] {
            assert_eq!(strict_base64(s).is_some(), ok, "{s:?}");
        }
        assert_eq!(strict_base64("aGVsbG8="), Some(b"hello".to_vec()));
        assert_eq!(strict_base64("U0kgRklHVVJF"), Some(b"SI FIGURE".to_vec()));
        assert_eq!(strict_base64("QUI="), Some(b"AB".to_vec()));
    }

    // mistral-ocr.py's Conversion.images and .tables (outputs of Python 3.14)
    #[test]
    fn figures_are_decoded_and_tables_counted() {
        let doc = json!({"pages": [
            {"index": 0, "markdown": "![a](img-0.jpeg)

| a | b |
|---|:---:|
| 1 | 2 |

[t](tbl-0.md)",
             "images": [{"id": "img-0.jpeg", "image_base64": "data:image/jpeg;base64,aGVsbG8="}],
             "tables": [{"id": "tbl-0.md", "content": "| x |
|---|
| y |"}]},
            {"index": 1, "markdown": "![b](img-0.jpeg)", "images": [{"id": "img-0.jpeg", "image_base64": "QUI="}]},
        ]});
        let conv = convert(&doc).unwrap();
        assert_eq!(
            conv.images,
            [("img-0.jpeg".to_string(), b"hello".to_vec()), ("p1-img-0.jpeg".to_string(), b"AB".to_vec())]
        );
        assert_eq!(conv.tables, 2);
    }

    #[test]
    fn the_reference_blocks_are_the_fallback() {
        let doc = json!({"pages": [
            {"index": 0, "markdown": "Body [1].\n\n1. Doe A. First.\n2. Roe B. Second.",
             "blocks": [{"type": "text", "content": "Body [1]."}, {"type": "references", "content": "1. Doe A. First.\n2. Roe B. Second."}]},
        ]});
        let conv = convert(&doc).unwrap();
        assert_eq!(
            conv.markdown,
            "<!-- page 1 -->\n\nBody [[1](assets/references.md#ref-1)].\n\n## References\n\n2 entries, see [assets/references.md](assets/references.md).\n"
        );
    }

    #[test]
    fn unnumbered_references_are_items_or_paragraphs() {
        assert_eq!(
            parse_references(&["- Doe A.", "  more", "- Roe B."]),
            (vec![(1, "Doe A. more".into()), (2, "Roe B.".into())], false)
        );
        assert_eq!(
            parse_references(&["Doe A.", "", "Roe B.", "x"]),
            (vec![(1, "Doe A.".into()), (2, "Roe B. x".into())], false)
        );
        assert_eq!(parse_references(&["1 Doe A.", "2 roe B.", "3 Poe C."]).0.len(), 2);
        assert_eq!(parse_references(&["１２. Fullwidth digits."]).0, [(12, "Fullwidth digits.".to_string())]);
    }

    #[test]
    fn expand_numbers_like_python() {
        assert_eq!(expand_numbers("3-5, 9"), Some(vec![3, 4, 5, 9]));
        assert_eq!(expand_numbers("5-3"), None);
        assert_eq!(expand_numbers("1-202"), None);
        assert_eq!(expand_numbers("1 – 3"), Some(vec![1, 2, 3]));
    }

    // test_ingest.py test_si_figures_get_si_prefix_and_match_build_lite (the Rust side)
    #[test]
    fn si_figures_get_the_si_prefix() {
        let doc = json!({"pages": [{"index": 0, "markdown": "Fig.\n\n![img-0.jpeg](img-0.jpeg)",
                                    "images": [{"id": "img-0.jpeg", "image_base64": "data:image/jpeg;base64,U0kgRklHVVJF"}], "tables": []}]});
        let (si, _) = lite_text(&doc, true).unwrap();
        assert_eq!(si, "<!-- page 1 -->\n\nFig.\n\n![img-0.jpeg](assets/si-img-0.jpeg)\n");
        assert!(lite_text(&doc, false).unwrap().0.contains("assets/img-0.jpeg"));
        assert_eq!(doc["pages"][0]["images"][0]["id"], "img-0.jpeg"); // the response itself is untouched
    }

    #[test]
    fn diff_summary_lists_the_changed_lines() {
        let (count, head) = diff_summary("a\nb\nc\n", "a\nB\nc\nd\n", 8);
        assert_eq!(count, "3 changed line(s)");
        assert_eq!(head, ["-b", "+B", "+d"]);
        // a removed `--` line reads as a header and is not counted, as in build.py
        assert_eq!(diff_summary("--x\na\n", "a\n", 8).0, "0 changed line(s)");
        let (_, head) = diff_summary("x\n", &format!("{}\n", "é".repeat(200)), 8);
        assert_eq!(head[1].chars().count(), 140);
    }
}
