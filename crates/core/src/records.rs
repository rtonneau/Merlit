//! A paper's `records.yaml` (schema v2): the numbers the paper reports, as structured records,
//! each anchored to a PDF page. This module is the spec, and ports `tools/base/records.py`: the
//! strict YAML subset ([`parse`]), the schema checks ([`validate`]), the canonical writer
//! ([`dump`]) and the schema migrations ([`migrate`]). It is pure: the database files built from
//! the records (`records.sql`, `records.sqlite`) are [`crate::records_db`] plus
//! `merlit build db`, and the commands that read and write files live in the CLI.
//!
//! Layout of a file (comments with `#`, blank lines are free):
//!
//! ```yaml
//! schema_version: 2
//! records:
//!   - id: Chappuis_2024#rate-1
//!     type: rate
//!     page: 5                                  # PDF page index, as in <!-- page N -->
//!     source: main                             # optional: main (default) | si
//!     reaction: "e-aq + O2 -> O2.-"
//!     k: {value: 1.9e10, unit: "M-1 s-1"}
//!     o2: {value: 21, unit: "%"}               # optional condition
//!     verified: {date: 2026-11-24, page: 5}    # optional
//!     note: "measured at 25 C"                 # optional
//! ```
//!
//! `records: []` is a valid empty list. Every record is one `- ` item whose `key: value` lines
//! follow at any deeper indent; nothing nests deeper than one flow map, `{value: 2, unit: Gy}`.
//! A value is a number, a plain, 'single-quoted' or "double-quoted" string, or a one-level flow
//! map of those. In double quotes a backslash starts an escape (`"\n"`, `"\u00b5"`), so write
//! backslashes and LaTeX in single quotes, where a quote is doubled (`''`). Quote any text that
//! starts with one of ``|>[{&*!%@`` or a backtick, holds `: ` or ` #`, or would read as a number (a
//! unit "1"). Anything else (block maps, anchors, multi-line strings, tabs) is an error with its
//! line number.
//!
//! # Schema v2
//!
//! v1 files are refused: run `merlit build migrate`. Top level: `schema_version: 2`
//! (required, an integer) and `records:` (required, a list).
//!
//! Common fields of a record:
//!
//! - `id`, required: `<Key>#<type>-<N>`. Key is the card key of the paper, type one of the five
//!   types, N a positive integer without leading zeros (`Chappuis_2024#rate-3`). N counts per
//!   paper and per type. An ID is never reused: a retired record keeps its number and a new
//!   record takes the next one, because syntheses and other papers cite IDs. (The check sees only
//!   the current file, so it cannot enforce this; it only rejects a duplicate ID inside one file.)
//! - `type`, required: `rate | gvalue | beam | amount | finding`. Must match the type inside the id.
//! - `page`, required: PDF page index (integer >= 1, as in the page markers) that holds the value;
//!   the base check requires a `<!-- page N -->` marker with that N in the `.lite.md` (in the SI
//!   text when `source` is `si`).
//! - `source`, optional: `main` (default: the paper's main PDF) or `si` (the paper's supplement,
//!   whose page markers `page` and `verified.page` then refer to).
//! - `figure`, optional: `{name: "Fig. 35", file: "fig-35.json"}`: the record is one point read
//!   off a curve of that figure (digitised). `name` is non-empty text, `file` the name of a `.json`
//!   or `.csv` file (no directory part) in the paper's `digitised/` folder. This module validates
//!   only the shape; the base check also reads the file. Put the x value of the point in a
//!   condition (`dose`, `time`, `dpp`, ...) and the read-off uncertainty in `note`.
//! - `verified`, optional: `{date: YYYY-MM-DD, page: N}`: checked against the PDF on that date, on
//!   PDF page N (also a marker page). Absent = unverified OCR extraction.
//! - `note`, optional: free text (a string), e.g. what a qualifier or range in the paper was.
//!
//! A quantity is `{value: <number>, unit: <string>}`, in the paper's own units: no conversion, no
//! qualifier in `value` (put "<" or a range in `note`). A dimensionless unit is written "" for a
//! ratio and pH for pH. Value and unit are both required.
//!
//! Fields per type (X = required, o = optional; all quantities are `{value, unit}`):
//!
//! | type    |   | field     | what |
//! |---------|---|-----------|------|
//! | rate    | X | reaction  | string `A + B -> C`: species separated by " + ", one " -> ", at least one species on each side (a coefficient stays in the species text: `2 OH -> H2O2`) |
//! |         | X | k         | quantity: the rate constant, e.g. `{value: 1.9e10, unit: "M-1 s-1"}` |
//! | gvalue  | X | species   | string: the species the yield is of |
//! |         | X | g         | quantity: the G-value, e.g. `{value: 2.7, unit: "molecules/100 eV"}` |
//! | beam    | X | particle  | string, e.g. electron, proton |
//! |         | o | energy    | quantity |
//! | amount  | X | species   | string: the compound or species measured |
//! |         | X | amount    | quantity: how much of it, a mass, concentration or fraction in the paper's unit ("ng", "mg/L", "M", "%"), e.g. a point of a decay curve |
//! | finding | X | statement | string: the paper's claim, one sentence |
//!
//! Conditions, optional on every type, each a quantity (no other key is accepted): `dose`,
//! `dose_rate`, `dpp`, `pulse_length`, `frequency`, `o2`, `ph`, `temperature`, `time`. `dpp` is
//! the dose per pulse, `frequency` the repetition frequency, `time` the time after the pulse or
//! after the start of irradiation at which the value holds.

use std::collections::{BTreeSet, HashMap};
use std::sync::OnceLock;

use regex::Regex;

use crate::pytext::{float_repr, head, is_space, json_str, lstrip, repr_str, rstrip, splitlines, strip};

/// The schema version this module reads and writes.
pub const SCHEMA_VERSION: i64 = 2;
/// A paper's records file, next to its card.md.
pub const RECORDS_NAME: &str = "records.yaml";
pub const TYPES: [&str; 5] = ["rate", "gvalue", "beam", "amount", "finding"];
pub const CONDITIONS: [&str; 9] =
    ["dose", "dose_rate", "dpp", "pulse_length", "frequency", "o2", "ph", "temperature", "time"];
pub const SOURCES: [&str; 2] = ["main", "si"];
pub const FIGURE_KEYS: [&str; 2] = ["name", "file"];
pub const COMMON_KEYS: [&str; 7] = ["id", "type", "page", "source", "figure", "verified", "note"];
const STRING_KEYS: [&str; 5] = ["reaction", "species", "particle", "statement", "note"];
/// The quantities of a record that are not conditions (the `quantities` table of the database).
pub const MEASURES: [&str; 4] = ["k", "g", "energy", "amount"];

/// (required keys, optional keys besides the conditions and the common keys) of a type.
pub fn fields(kind: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    Some(match kind {
        "rate" => (&["reaction", "k"], &[]),
        "gvalue" => (&["species", "g"], &[]),
        "beam" => (&["particle"], &["energy"]),
        "amount" => (&["species", "amount"], &[]),
        "finding" => (&["statement"], &[]),
        _ => return None,
    })
}

fn is_quantity_key(k: &str) -> bool {
    MEASURES.contains(&k) || CONDITIONS.contains(&k)
}

/// A parsed scalar. An integer keeps its (normalised) digits, so a long one loses nothing.
#[derive(Debug, Clone, PartialEq)]
pub enum Scalar {
    Int(String),
    Float(f64),
    Text(String),
}

/// The value of a field: a scalar or a one-level flow map (in file order).
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Scalar(Scalar),
    Map(Vec<(String, Scalar)>),
}

impl Value {
    /// The text of a text scalar.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Value::Scalar(Scalar::Text(t)) => Some(t),
            _ => None,
        }
    }

    /// The entry `key` of a flow map.
    pub fn entry(&self, key: &str) -> Option<&Scalar> {
        match self {
            Value::Map(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            Value::Scalar(_) => None,
        }
    }
}

/// One record: its fields in file order and the line each came from.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    /// The line of its `- `.
    pub line: usize,
    fields: Vec<(String, Value, usize)>,
}

impl Record {
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.fields.iter().find(|(k, _, _)| k == key).map(|(_, v, _)| v)
    }

    /// The text of a text field.
    pub fn text(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Value::as_text)
    }

    /// `(key, value)` of every field, in file order.
    pub fn fields(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.fields.iter().map(|(k, v, _)| (k.as_str(), v))
    }

    /// The line of a field.
    pub fn line_of(&self, key: &str) -> Option<usize> {
        self.fields.iter().find(|(k, _, _)| k == key).map(|(_, _, l)| *l)
    }

    /// The `id` field, when it is text.
    pub fn id(&self) -> Option<&str> {
        self.text("id")
    }
}

/// A parsed `records.yaml`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Doc {
    pub schema_version: Option<i64>,
    /// `None` when there is no `records:` key.
    pub records: Option<Vec<Record>>,
    /// The line of each top-level key.
    pub lines: Vec<(String, usize)>,
}

impl Doc {
    /// The records (none when there is no `records:` key).
    pub fn records(&self) -> &[Record] {
        self.records.as_deref().unwrap_or(&[])
    }

    /// The record with this ID; the last one when an ID is given twice.
    pub fn find(&self, id: &str) -> Option<&Record> {
        self.records().iter().rev().find(|r| r.id() == Some(id))
    }
}

fn normalise_int(text: &str) -> String {
    let (neg, digits) = match text.strip_prefix('-') {
        Some(d) => (true, d),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() {
        "0".into()
    } else if neg {
        format!("-{digits}")
    } else {
        digits.into()
    }
}

/// `^[-+]?\d+$`
fn is_int(s: &str) -> bool {
    let d = s.strip_prefix(['-', '+']).unwrap_or(s);
    !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())
}

/// `^[-+]?(\d+\.\d*|\.\d+|\d+)([eE][-+]?\d+)?$`
fn is_float(s: &str) -> bool {
    let s = s.strip_prefix(['-', '+']).unwrap_or(s);
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let int_digits = i;
    let mut frac_digits = 0;
    let mut dot = false;
    if i < b.len() && b[i] == b'.' {
        dot = true;
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            frac_digits += 1;
        }
    }
    if !(int_digits > 0 || (dot && frac_digits > 0)) {
        return false;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
            i += 1;
        }
        let from = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == from {
            return false;
        }
    }
    i == b.len()
}

/// A plain scalar: an int, a float or a string.
pub(crate) fn plain(text: &str) -> Result<Scalar, String> {
    let text = strip(text);
    let mut it = text.chars();
    let Some(first) = it.next() else {
        return Err("empty value (write \"\" for an empty text)".into());
    };
    if "|>[{&*!%@`#'\"".contains(first) || (first == '-' && it.next() == Some(' ')) {
        return Err("unsupported YAML syntax; quote the text".into());
    }
    if text.contains(": ") || text.ends_with(':') {
        return Err("': ' inside a plain value; quote the text".into());
    }
    if text.contains('\t') {
        return Err("literal tab character in the text".into());
    }
    if is_int(text) {
        return Ok(Scalar::Int(normalise_int(text)));
    }
    if is_float(text) {
        if let Ok(f) = text.parse::<f64>() {
            return Ok(Scalar::Float(f));
        }
    }
    Ok(Scalar::Text(text.to_string()))
}

/// JSON-decode the body of a double-quoted string (Python's strict `json.loads`).
fn json_unescape(body: &[char]) -> Option<String> {
    let mut out = String::new();
    let mut i = 0;
    let hex4 = |at: usize| -> Option<u32> {
        let h: String = body.get(at..at + 4)?.iter().collect();
        if h.chars().all(|c| c.is_ascii_hexdigit()) {
            u32::from_str_radix(&h, 16).ok()
        } else {
            None
        }
    };
    while i < body.len() {
        let c = body[i];
        if c < ' ' {
            return None;
        }
        if c != '\\' {
            out.push(c);
            i += 1;
            continue;
        }
        let e = *body.get(i + 1)?;
        i += 2;
        match e {
            '"' => out.push('"'),
            '\\' => out.push('\\'),
            '/' => out.push('/'),
            'b' => out.push('\u{8}'),
            'f' => out.push('\u{c}'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'u' => {
                let mut cp = hex4(i)?;
                i += 4;
                if (0xD800..0xDC00).contains(&cp) && body.get(i) == Some(&'\\') && body.get(i + 1) == Some(&'u') {
                    if let Some(lo) = hex4(i + 2).filter(|lo| (0xDC00..0xE000).contains(lo)) {
                        cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                        i += 6;
                    }
                }
                out.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
            }
            _ => return None,
        }
    }
    Some(out)
}

/// The quoted string starting at `chars[pos]`: its text and the index after it.
pub(crate) fn quoted(chars: &[char], pos: usize) -> Result<(String, usize), String> {
    let quote = chars[pos];
    let kind = if quote == '"' { "double" } else { "single" };
    let unterminated = || format!("unterminated {kind}-quoted string");
    let start = pos + 1;
    let mut i = start;
    let (body_end, end);
    if quote == '"' {
        loop {
            match chars.get(i) {
                None => return Err(unterminated()),
                Some('"') => break,
                Some('\\') => {
                    if i + 1 >= chars.len() {
                        return Err(unterminated());
                    }
                    i += 2;
                }
                Some(_) => i += 1,
            }
        }
        body_end = i;
        end = i + 1;
    } else {
        // `'((?:[^']|'')*)'`: when the string runs out, the regex gives back its last `''`.
        let mut last_pair = None;
        loop {
            match chars.get(i) {
                None => match last_pair {
                    Some(p) => {
                        body_end = p;
                        end = p + 1;
                        break;
                    }
                    None => return Err(unterminated()),
                },
                Some('\'') if chars.get(i + 1) == Some(&'\'') => {
                    last_pair = Some(i);
                    i += 2;
                }
                Some('\'') => {
                    body_end = i;
                    end = i + 1;
                    break;
                }
                Some(_) => i += 1,
            }
        }
    }
    let body = &chars[start..body_end];
    if body.contains(&'\t') {
        return Err("literal tab character in the text".into());
    }
    if quote == '\'' {
        let s: String = body.iter().collect();
        return Ok((s.replace("''", "'"), end));
    }
    match json_unescape(body) {
        Some(s) => Ok((s, end)),
        None => Err("bad escape in the double-quoted string (use \\\\, \\\", \\n, \\t, \\uXXXX)".into()),
    }
}

pub(crate) fn skip_spaces(c: &[char], mut i: usize) -> usize {
    while c.get(i) == Some(&' ') {
        i += 1;
    }
    i
}

fn show(c: &[char], i: usize) -> String {
    c.iter().skip(i).take(20).collect()
}

/// A one-level flow map `{key: scalar, ...}` (a trailing comment is allowed).
fn flow_map(c: &[char]) -> Result<Vec<(String, Scalar)>, String> {
    let mut i = 1;
    let mut result: Vec<(String, Scalar)> = Vec::new();
    loop {
        i = skip_spaces(c, i);
        if c.get(i) == Some(&'}') && result.is_empty() {
            i += 1;
            break;
        }
        let k0 = i;
        if !c.get(i).is_some_and(|ch| ch.is_ascii_alphabetic() || *ch == '_') {
            return Err(format!("expected a key in the flow map, got '{}'", show(c, i)));
        }
        i += 1;
        while c.get(i).is_some_and(|ch| ch.is_alphanumeric() || *ch == '_') {
            i += 1;
        }
        let key: String = c[k0..i].iter().collect();
        i = skip_spaces(c, i);
        if c.get(i) != Some(&':') {
            return Err(format!("expected ':' after '{key}' in the flow map"));
        }
        i = skip_spaces(c, i + 1);
        if result.iter().any(|(k, _)| *k == key) {
            return Err(format!("'{key}' given twice in the flow map"));
        }
        let parsed;
        if matches!(c.get(i), Some('"' | '\'')) {
            let (s, end) = quoted(c, i)?;
            parsed = Scalar::Text(s);
            i = end;
        } else {
            let mut j = i;
            while j < c.len() && c[j] != ',' && c[j] != '}' {
                j += 1;
            }
            if j >= c.len() {
                return Err("flow map not closed with '}'".into());
            }
            let text: String = c[i..j].iter().collect();
            parsed = plain(&text)?;
            i = j;
        }
        result.push((key, parsed));
        i = skip_spaces(c, i);
        match c.get(i) {
            Some(',') => i += 1,
            Some('}') => {
                i += 1;
                break;
            }
            None => return Err("flow map not closed with '}'".into()),
            Some(_) => return Err(format!("expected ',' or '}}' in the flow map, got '{}'", show(c, i))),
        }
    }
    let rest: String = c[i..].iter().collect();
    let rest = strip(&rest);
    if !rest.is_empty() && !rest.starts_with('#') {
        return Err("trailing text after the flow map".into());
    }
    Ok(result)
}

/// `re.sub(r"\s+#.*$", "", s)`: drop a trailing ` # comment`.
fn drop_comment(s: &str) -> &str {
    let mut run_start = None;
    for (i, c) in s.char_indices() {
        if is_space(c) {
            run_start.get_or_insert(i);
        } else {
            if c == '#' {
                if let Some(r) = run_start {
                    return &s[..r];
                }
            }
            run_start = None;
        }
    }
    s
}

/// The right-hand side of a `key: value` line (a comment is allowed).
pub(crate) fn scalar(value: &str) -> Result<Value, String> {
    let value = strip(value);
    let chars: Vec<char> = value.chars().collect();
    match chars.first() {
        Some('"' | '\'') => {
            let (s, end) = quoted(&chars, 0)?;
            let rest: String = chars[end..].iter().collect();
            let rest = strip(&rest);
            if !rest.is_empty() && !rest.starts_with('#') {
                return Err("trailing text after the quoted string".into());
            }
            Ok(Value::Scalar(Scalar::Text(s)))
        }
        Some('{') => flow_map(&chars).map(Value::Map),
        _ => plain(drop_comment(value)).map(Value::Scalar),
    }
}

/// `^([A-Za-z_]\w*)\s*:(?:\s+(.*)|\s*)$`: the key and the value text of a line body.
pub(crate) fn key_value(body: &str) -> Option<(&str, &str)> {
    let mut it = body.char_indices();
    let (_, first) = it.next()?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    let key_end = body.char_indices().find(|&(_, c)| !(c.is_alphanumeric() || c == '_')).map_or(body.len(), |(i, _)| i);
    let rest = lstrip(&body[key_end..]).strip_prefix(':')?;
    if rest.is_empty() {
        return Some((&body[..key_end], ""));
    }
    if rest.starts_with(is_space) {
        return Some((&body[..key_end], lstrip(rest)));
    }
    None
}

/// Parse a `records.yaml` text: the document and its `line N: ...` errors. A parse error leaves
/// the offending field out of its record.
pub fn parse(text: &str) -> (Doc, Vec<String>) {
    let mut doc = Doc::default();
    let mut errors = Vec::new();
    let mut current: Option<usize> = None;
    for (idx, raw) in splitlines(text).into_iter().enumerate() {
        let number = idx + 1;
        let lead = raw.len() - lstrip(raw).len();
        if raw[..lead].contains('\t') {
            errors.push(format!("line {number}: tab in the indentation"));
            continue;
        }
        let line = rstrip(raw);
        if strip(line).is_empty() || lstrip(line).starts_with('#') {
            continue;
        }
        let indent = line.chars().count() - lstrip(line).chars().count();
        let mut body = lstrip(line);
        let dash = body.starts_with("- ") || body == "-";
        if dash {
            let Some(records) = doc.records.as_mut() else {
                errors.push(format!("line {number}: record outside 'records:'"));
                current = None;
                continue;
            };
            records.push(Record { line: number, fields: Vec::new() });
            current = Some(records.len() - 1);
            body = lstrip(&body[1..]);
            if body.is_empty() {
                continue;
            }
        } else if indent == 0 {
            current = None;
        }
        let Some((key, value)) = key_value(body) else {
            errors.push(format!(
                "line {number}: expected '<key>: <value>' or '- <key>: <value>', got '{}'",
                head(body, 40)
            ));
            continue;
        };
        if !dash && indent == 0 {
            if doc.lines.iter().any(|(k, _)| k == key) {
                errors.push(format!("line {number}: '{key}' given twice"));
                continue;
            }
            doc.lines.push((key.to_string(), number));
            match key {
                "records" => {
                    let v = if value.starts_with('#') { "" } else { strip(drop_comment(value)) };
                    if v == "[]" {
                        doc.records = Some(Vec::new());
                    } else if !v.is_empty() {
                        errors.push(format!("line {number}: 'records' must be a list of '- ' items (or [])"));
                    } else {
                        doc.records = Some(Vec::new());
                    }
                }
                "schema_version" => {
                    let parsed = if value.is_empty() { Err("missing value".to_string()) } else { scalar(value) };
                    match parsed {
                        Err(e) => errors.push(format!("line {number}: schema_version: {e}")),
                        Ok(Value::Scalar(Scalar::Int(i))) => doc.schema_version = i.parse().ok(),
                        Ok(_) => errors.push(format!("line {number}: schema_version must be an integer")),
                    }
                }
                _ => {
                    errors.push(format!("line {number}: unknown top-level key '{key}' (want schema_version, records)"))
                }
            }
            continue;
        }
        let Some(rec) = current.and_then(|i| doc.records.as_mut().and_then(|r| r.get_mut(i))) else {
            errors.push(format!("line {number}: '{key}' outside a '- ' record"));
            continue;
        };
        if rec.line_of(key).is_some() {
            errors.push(format!("line {number}: '{key}' given twice in the record of line {}", rec.line));
            continue;
        }
        let parsed = if value.is_empty() {
            Err("missing value (block maps are not supported; use a flow map {a: 1, b: 2})".to_string())
        } else {
            scalar(value)
        };
        match parsed {
            Ok(v) => rec.fields.push((key.to_string(), v, number)),
            Err(e) => errors.push(format!("line {number}: {key}: {e}")),
        }
    }
    (doc, errors)
}

// ---- the schema checks (records.py `validate_records`) ----

/// Python's `$` at the end of a pattern also matches before a final `\n`: the text a `^...\z`
/// pattern is tried on (none of these patterns can match a `\n` themselves).
fn py_end(s: &str) -> &str {
    s.strip_suffix('\n').unwrap_or(s)
}

/// `^([^#\s]+)#([a-z]+)-([1-9]\d*)$` (Python's `\s` also holds U+001C..U+001F).
fn id_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^([^#\s\x1c-\x1f]+)#([a-z]+)-([1-9]\d*)\z").expect("a valid regex"))
}

fn date_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\d{4}-\d{2}-\d{2}\z").expect("a valid regex"))
}

/// `<Key>#<type>-<N>`: the key, the type and the number (its digits) of a record ID; None when the
/// ID does not have that shape (N a positive integer without leading zeros).
pub fn split_id(id: &str) -> Option<(&str, &str, &str)> {
    let c = id_re().captures(py_end(id))?;
    Some((c.get(1)?.as_str(), c.get(2)?.as_str(), c.get(3)?.as_str()))
}

/// Text shaped as a date `YYYY-MM-DD` (records.py `DATE_RE`; the writer leaves it unquoted).
fn date_shaped(s: &str) -> bool {
    date_re().is_match(py_end(s))
}

/// `datetime.date.fromisoformat` of a text: true for a real date written `YYYY-MM-DD` in ASCII
/// digits, year 1 or later.
pub(crate) fn real_date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let num = |r: std::ops::Range<usize>| -> Option<u32> {
        let t = &s[r];
        if t.bytes().all(|c| c.is_ascii_digit()) {
            t.parse().ok()
        } else {
            None
        }
    };
    let (Some(y), Some(m), Some(d)) = (num(0..4), num(5..7), num(8..10)) else {
        return false;
    };
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    y >= 1 && (1..=days).contains(&d)
}

/// `str(x)` of a scalar in a message: the text itself, the integer, `repr(float)`.
pub fn scalar_str(s: &Scalar) -> String {
    match s {
        Scalar::Int(d) => d.clone(),
        Scalar::Float(f) => float_repr(*f),
        Scalar::Text(t) => t.clone(),
    }
}

/// `str(x)` of a value in a message; a flow map prints as a Python dict.
fn py_str(v: &Value) -> String {
    match v {
        Value::Scalar(s) => scalar_str(s),
        Value::Map(m) => {
            let items: Vec<String> = m
                .iter()
                .map(|(k, x)| {
                    let x = match x {
                        Scalar::Text(t) => repr_str(t),
                        other => scalar_str(other),
                    };
                    format!("{}: {x}", repr_str(k))
                })
                .collect();
            format!("{{{}}}", items.join(", "))
        }
    }
}

pub(crate) fn quantity_error(v: &Value) -> Option<String> {
    let Value::Map(m) = v else {
        return Some("must be a quantity {value: <number>, unit: <text>}".into());
    };
    let mut extra: Vec<&str> = m.iter().map(|(k, _)| k.as_str()).filter(|k| *k != "value" && *k != "unit").collect();
    extra.sort_unstable();
    if let Some(k) = extra.first() {
        return Some(format!("unknown quantity key '{k}' (want value, unit)"));
    }
    let (Some(value), Some(unit)) = (v.entry("value"), v.entry("unit")) else {
        return Some("a quantity needs both value and unit".into());
    };
    match value {
        Scalar::Text(_) => return Some("value must be a number (put a qualifier or a range in note)".into()),
        Scalar::Float(f) if !f.is_finite() => return Some("value must be finite".into()),
        _ => {}
    }
    if !matches!(unit, Scalar::Text(_)) {
        return Some("unit must be text (quote it, e.g. unit: \"1\"; write \"\" for a ratio)".into());
    }
    None
}

/// `^\S(.*\S)?$`: one species, no white space at its ends (`.` stops at a line break).
fn species_shaped(s: &str) -> bool {
    let c = py_end(s);
    !c.is_empty() && !c.contains('\n') && !c.starts_with(is_space) && !c.ends_with(is_space)
}

fn reaction_error(s: &str) -> Option<&'static str> {
    if s.matches(" -> ").count() != 1 {
        return Some("reaction must be 'A + B -> C' (exactly one ' -> ')");
    }
    for side in s.split(" -> ") {
        for species in side.split(" + ") {
            if !species_shaped(species) || crate::pytext::split(species).any(|w| w == "+") {
                return Some("reaction must be 'A + B -> C' (species joined by ' + ', at least one on each side)");
            }
        }
    }
    None
}

/// The page markers a record's pages must be among (None: not checked), and the name of that text.
#[derive(Clone, Copy)]
struct Markers<'a> {
    pages: Option<&'a BTreeSet<i64>>,
    text: &'static str,
}

fn page_error(value: Option<&Scalar>, what: &str, markers: Markers<'_>) -> Option<String> {
    let Some(Scalar::Int(d)) = value.filter(|v| matches!(v, Scalar::Int(d) if !d.starts_with('-') && d != "0")) else {
        return Some(format!("{what} must be a PDF page index, an integer >= 1"));
    };
    let pages = markers.pages?;
    if d.parse::<i64>().is_ok_and(|n| pages.contains(&n)) {
        return None;
    }
    Some(format!("{what} {d} has no '<!-- page {d} -->' marker in the {}", markers.text))
}

fn figure_error(v: &Value) -> Option<&'static str> {
    let shape =
        matches!(v, Value::Map(m) if m.len() == FIGURE_KEYS.len() && FIGURE_KEYS.iter().all(|k| v.entry(k).is_some()));
    if !shape {
        return Some("figure must be {name: \"Fig. 35\", file: \"fig-35.json\"}");
    }
    if !matches!(v.entry("name"), Some(Scalar::Text(n)) if !strip(n).is_empty()) {
        return Some("figure name must be non-empty text");
    }
    let file_ok = matches!(v.entry("file"), Some(Scalar::Text(f))
        if (f.ends_with(".json") || f.ends_with(".csv")) && !f.starts_with('.') && !f.contains(['/', '\\']));
    if !file_ok {
        return Some("figure file must be the name of a .json or .csv file in digitised/ (no directory part)");
    }
    None
}

/// The checks of one record; `seen` holds the IDs of the records before it, with their lines.
fn record_errors(
    rec: &Record,
    key: Option<&str>,
    markers: (Markers<'_>, Markers<'_>),
    seen: &mut HashMap<String, usize>,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut err =
        |k: &str, message: String| out.push(format!("line {}: {message}", rec.line_of(k).unwrap_or(rec.line)));
    let types = TYPES.join(", ");
    let mut kind = None;
    match rec.get("type") {
        None => err("type", format!("missing 'type' (want {types})")),
        Some(v) => match v.as_text().filter(|t| TYPES.contains(t)) {
            Some(t) => kind = Some(t),
            None => err("type", format!("unknown type '{}' (want {types})", py_str(v))),
        },
    }
    match rec.get("id") {
        None => err("id", "missing 'id' (want <Key>#<type>-<N>)".into()),
        Some(v) => match v.as_text().and_then(|t| split_id(t).map(|parts| (t, parts))) {
            None => err(
                "id",
                format!("bad id '{}' (want <Key>#<type>-<N>, N a positive integer without leading zeros)", py_str(v)),
            ),
            Some((ident, (id_key, id_type, _))) => {
                if let Some(k) = key.filter(|k| *k != id_key) {
                    err("id", format!("id '{ident}' does not start with the card key '{k}'"));
                }
                if let Some(kd) = kind.filter(|kd| *kd != id_type) {
                    err("id", format!("id '{ident}' says type '{id_type}', the record says '{kd}'"));
                }
                match seen.get(ident) {
                    Some(first) => err("id", format!("duplicate id '{ident}' (first on line {first})")),
                    None => {
                        seen.insert(ident.to_string(), rec.line_of("id").unwrap_or(rec.line));
                    }
                }
            }
        },
    }
    let mut si = false;
    if let Some(v) = rec.get("source") {
        match v.as_text().filter(|t| SOURCES.contains(t)) {
            Some(t) => si = t == "si",
            None => err("source", format!("unknown source '{}' (want {})", py_str(v), SOURCES.join(", "))),
        }
    }
    if let Some(message) = rec.get("figure").and_then(figure_error) {
        err("figure", message.into());
    }
    let markers = if si { markers.1 } else { markers.0 };
    let scalar = |v: &Value| match v {
        Value::Scalar(s) => Some(s.clone()),
        Value::Map(_) => None,
    };
    match rec.get("page") {
        None => err("page", "missing 'page' (the PDF page index of the value)".into()),
        Some(v) => {
            if let Some(message) = page_error(scalar(v).as_ref(), "page", markers) {
                err("page", message);
            }
        }
    }
    if let Some(v) = rec.get("verified") {
        match v {
            Value::Map(m) if m.len() == 2 && v.entry("date").is_some() && v.entry("page").is_some() => {
                if !matches!(v.entry("date"), Some(Scalar::Text(d)) if date_shaped(d) && real_date(d)) {
                    err("verified", "verified date must be a real date written YYYY-MM-DD".into());
                }
                if let Some(message) = page_error(v.entry("page"), "verified page", markers) {
                    err("verified", message);
                }
            }
            _ => err("verified", "verified must be {date: YYYY-MM-DD, page: N}".into()),
        }
    }
    let (required, optional) = kind.and_then(fields).unwrap_or((&[], &[]));
    let allowed =
        |k: &str| COMMON_KEYS.contains(&k) || required.contains(&k) || optional.contains(&k) || CONDITIONS.contains(&k);
    for (k, _) in rec.fields() {
        if allowed(k) {
            continue;
        }
        match kind {
            Some(kd) => {
                let mut want: Vec<&str> = required.iter().chain(optional).chain(CONDITIONS.iter()).copied().collect();
                want.sort_unstable();
                err(k, format!("unknown key '{k}' for a {kd} record (want {})", want.join(", ")));
            }
            None => err(k, format!("unknown key '{k}'")),
        }
    }
    for k in required {
        if rec.get(k).is_none() {
            err(k, format!("missing '{k}' (required for a {} record)", kind.unwrap_or_default()));
        }
    }
    for (k, v) in rec.fields() {
        if !allowed(k) {
            continue;
        }
        if STRING_KEYS.contains(&k) {
            match v.as_text().filter(|t| !strip(t).is_empty()) {
                None => err(k, format!("{k} must be non-empty text")),
                Some(t) if k == "reaction" => {
                    if let Some(message) = reaction_error(t) {
                        err(k, message.into());
                    }
                }
                Some(_) => {}
            }
        } else if is_quantity_key(k) {
            if let Some(message) = quantity_error(v) {
                err(k, format!("{k}: {message}"));
            }
        }
    }
    out
}

/// The schema errors of a parsed `records.yaml` (see [`parse`]), each `line N: ...`. `key` is the
/// paper's card key (record IDs must start with it; None skips that check); `pages` the page-marker
/// numbers of its `.lite.md` and `si_pages` those of its SI text, used for `source: si` records
/// (None skips that page check).
pub fn validate(
    doc: &Doc,
    key: Option<&str>,
    pages: Option<&BTreeSet<i64>>,
    si_pages: Option<&BTreeSet<i64>>,
) -> Vec<String> {
    let mut errors = Vec::new();
    match doc.line_of("schema_version") {
        None => errors.push(format!("line 1: missing 'schema_version' (want schema_version: {SCHEMA_VERSION})")),
        Some(line) => {
            if let Some(version) = doc.schema_version.filter(|v| *v != SCHEMA_VERSION) {
                let hint = if version < SCHEMA_VERSION { "run `merlit build migrate`" } else { "update the tools" };
                errors.push(format!(
                    "line {line}: unsupported schema_version {version} (this tool reads only {SCHEMA_VERSION}; {hint})"
                ));
            }
        }
    }
    let Some(records) = &doc.records else {
        errors.push("line 1: missing 'records:' list (write 'records: []' for none)".into());
        return errors;
    };
    let markers = (Markers { pages, text: ".lite.md" }, Markers { pages: si_pages, text: "SI text" });
    let mut seen = HashMap::new();
    for rec in records {
        errors.extend(record_errors(rec, key, markers, &mut seen));
    }
    errors
}

// ---- the canonical writer (records.py `dump_records`) and the migrations (its former `migrate_doc`) ----

/// A record without its line numbers: its fields in order.
pub type PlainRecord = Vec<(String, Value)>;

/// A records file without the parser's bookkeeping (records.py `plain_doc`): what the writer and
/// the migrations work on.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlainDoc {
    pub schema_version: Option<i64>,
    pub records: Vec<PlainRecord>,
}

/// The value of `key` in a plain record.
pub fn plain_get<'a>(rec: &'a PlainRecord, key: &str) -> Option<&'a Value> {
    rec.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

impl Doc {
    /// The line of a top-level key.
    pub fn line_of(&self, key: &str) -> Option<usize> {
        self.lines.iter().find(|(k, _)| k == key).map(|(_, l)| *l)
    }

    /// The document without its line numbers; a field whose key starts with `_` is dropped, as
    /// records.py dropped its bookkeeping keys (no records when there is no `records:` list).
    pub fn plain(&self) -> PlainDoc {
        let record = |r: &Record| {
            r.fields().filter(|(k, _)| !k.starts_with('_')).map(|(k, v)| (k.to_string(), v.clone())).collect()
        };
        PlainDoc { schema_version: self.schema_version, records: self.records().iter().map(record).collect() }
    }
}

/// The canonical text of a scalar: a number as Python writes it, text double-quoted (a date under
/// the key `date` bare), with U+0085, U+2028 and U+2029 escaped since the parser breaks lines there.
pub(crate) fn scalar_text(s: &Scalar, key: Option<&str>) -> String {
    match s {
        Scalar::Int(d) => d.clone(),
        Scalar::Float(f) => float_repr(*f),
        Scalar::Text(t) if key == Some("date") && date_shaped(t) => t.clone(),
        Scalar::Text(t) => {
            json_str(t).replace('\u{85}', "\\u0085").replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029")
        }
    }
}

pub(crate) fn value_text(v: &Value) -> String {
    match v {
        Value::Scalar(s) => scalar_text(s, None),
        Value::Map(m) => {
            let items: Vec<String> = m.iter().map(|(k, x)| format!("{k}: {}", scalar_text(x, Some(k)))).collect();
            format!("{{{}}}", items.join(", "))
        }
    }
}

/// id, type, page, source, figure, the type's fields, the conditions, verified, note; any other
/// key last, sorted (a key starting with `_` is left out).
fn key_order(rec: &PlainRecord) -> Vec<&str> {
    let mut known: Vec<&str> = vec!["id", "type", "page", "source", "figure"];
    if let Some((required, optional)) = plain_get(rec, "type").and_then(Value::as_text).and_then(fields) {
        known.extend(required);
        known.extend(optional);
    }
    known.extend(CONDITIONS);
    known.extend(["verified", "note"]);
    let mut out: Vec<&str> = known.iter().copied().filter(|k| plain_get(rec, k).is_some()).collect();
    let mut rest: Vec<&str> =
        rec.iter().map(|(k, _)| k.as_str()).filter(|k| !known.contains(k) && !k.starts_with('_')).collect();
    rest.sort_unstable();
    out.extend(rest);
    out
}

/// The canonical text of a records file: `schema_version`, `records:`, each record's keys in the
/// fixed order (id, type, page, source, figure, the type's fields, conditions, verified, note; any
/// other key last, sorted), strings double-quoted, no comments and no blank lines. Records keep
/// their order. `parse(dump(d))` holds the same data, and dumping that again gives the same text.
/// A migration rewrites files through this function, so the comments of a file are lost. Err for
/// a record with no field, which has no text.
pub fn dump(doc: &PlainDoc) -> Result<String, String> {
    let version = doc.schema_version.map_or_else(|| "None".to_string(), |v| v.to_string());
    let mut out = format!("schema_version: {version}\n");
    if doc.records.is_empty() {
        out.push_str("records: []\n");
        return Ok(out);
    }
    out.push_str("records:\n");
    for rec in &doc.records {
        let order = key_order(rec);
        if order.is_empty() {
            return Err("an empty record has no records.yaml form".into());
        }
        for (i, k) in order.iter().enumerate() {
            let Some(value) = plain_get(rec, k) else { continue };
            let text = match value {
                Value::Map(m) if *k == "figure" => {
                    let mut sorted: Vec<(String, Scalar)> =
                        FIGURE_KEYS.iter().filter_map(|f| value.entry(f).map(|x| (f.to_string(), x.clone()))).collect();
                    sorted.extend(m.iter().filter(|(f, _)| !FIGURE_KEYS.contains(&f.as_str())).cloned());
                    value_text(&Value::Map(sorted))
                }
                _ => value_text(value),
            };
            out.push_str(if i == 0 { "  - " } else { "    " });
            out.push_str(k);
            out.push_str(": ");
            out.push_str(&text);
            out.push('\n');
        }
    }
    Ok(out)
}

/// One migration step: a document of one version turned into one of the next (the runner then
/// sets its `schema_version`).
pub type Step<'a> = &'a dyn Fn(PlainDoc) -> PlainDoc;

/// v1 -> v2: v2 only adds the optional `source` and `figure` fields, so the records are unchanged
/// (a record without `source` is a main-PDF record); the file is rewritten canonically.
fn migrate_1_to_2(doc: PlainDoc) -> PlainDoc {
    doc
}

/// The registered steps, by the version they start from (tests pass their own registry).
pub const MIGRATIONS: &[(i64, Step<'static>)] = &[(1, &migrate_1_to_2)];

/// The document at version `target` and the versions it passed through, by the steps of
/// `registry`. Err when it has no `records:` list, no `schema_version`, is newer than `target`,
/// or a step is missing.
pub fn migrate(doc: &Doc, target: i64, registry: &[(i64, Step<'_>)]) -> Result<(PlainDoc, Vec<i64>), String> {
    if doc.records.is_none() {
        return Err("missing 'records:' list (write 'records: []' for none)".into());
    }
    let mut plain = doc.plain();
    let mut version = match plain.schema_version {
        Some(v) if v <= target => v,
        other => {
            let shown = other.map_or_else(|| "None".to_string(), |v| v.to_string());
            return Err(format!("schema_version {shown} cannot be migrated to {target}"));
        }
    };
    let mut passed = Vec::new();
    while version < target {
        let Some(step) = registry.iter().find(|(from, _)| *from == version).map(|(_, s)| *s) else {
            return Err(format!("no migration from schema_version {version}"));
        };
        passed.push(version);
        plain = step(plain);
        version += 1;
        plain.schema_version = Some(version);
    }
    Ok((plain, passed))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "schema_version: 1\nrecords:\n  - id: T_1#finding-1\n    type: finding\n    page: 1\n    statement: \"A verified statement.\"\n    verified: {date: 2026-11-24, page: 1}\n  - id: T_1#rate-1\n    type: rate\n    page: 2\n    reaction: 'A + B -> C'  # comment\n    k: {value: 1.5, unit: \"M-1 s-1\"}\n    ph: {value: 7, unit: pH}\n";

    #[test]
    fn reads_records() {
        let (doc, errs) = parse(FILE);
        assert!(errs.is_empty(), "{errs:?}");
        assert_eq!(doc.schema_version, Some(1));
        assert_eq!(doc.records().len(), 2);
        let r = doc.find("T_1#rate-1").unwrap();
        assert_eq!(r.line, 8);
        assert_eq!(r.text("reaction"), Some("A + B -> C"));
        assert_eq!(r.get("page"), Some(&Value::Scalar(Scalar::Int("2".into()))));
        assert_eq!(r.get("k").unwrap().entry("value"), Some(&Scalar::Float(1.5)));
        assert_eq!(r.get("ph").unwrap().entry("value"), Some(&Scalar::Int("7".into())));
        let v = doc.find("T_1#finding-1").unwrap().get("verified").unwrap();
        assert_eq!(v.entry("date"), Some(&Scalar::Text("2026-11-24".into())));
        assert!(doc.find("T_1#rate-9").is_none());
        assert_eq!(r.fields().next().map(|(k, _)| k), Some("id"));
    }

    #[test]
    fn empty_and_missing_lists() {
        let (doc, errs) = parse("schema_version: 2\nrecords: []\n");
        assert!(errs.is_empty());
        assert_eq!(doc.records, Some(vec![]));
        let (doc, _) = parse("schema_version: 2\n");
        assert_eq!(doc.records, None);
        assert!(doc.records().is_empty());
    }

    fn errs(text: &str) -> Vec<String> {
        parse(text).1
    }

    #[test]
    fn parse_errors_match_records_py() {
        assert_eq!(errs("records:\n  - id: a\n\tx: 1\n"), ["line 3: tab in the indentation"]);
        assert_eq!(errs("- id: a\n"), ["line 1: record outside 'records:'"]);
        assert_eq!(errs("schema_version: 2\nschema_version: 2\n"), ["line 2: 'schema_version' given twice"]);
        assert_eq!(errs("foo: 1\n"), ["line 1: unknown top-level key 'foo' (want schema_version, records)"]);
        assert_eq!(errs("schema_version: x\n"), ["line 1: schema_version must be an integer"]);
        assert_eq!(errs("schema_version:\n"), ["line 1: schema_version: missing value"]);
        assert_eq!(errs("records: 5\n"), ["line 1: 'records' must be a list of '- ' items (or [])"]);
        assert_eq!(errs("records:\n  - id: a\n    id: b\n"), ["line 3: 'id' given twice in the record of line 2"]);
        assert_eq!(errs("records:\n  stray: 1\n"), ["line 2: 'stray' outside a '- ' record"]);
        assert_eq!(errs("records:\n  - ???\n"), ["line 2: expected '<key>: <value>' or '- <key>: <value>', got '???'"]);
        assert_eq!(
            errs("records:\n  - id:\n"),
            ["line 2: id: missing value (block maps are not supported; use a flow map {a: 1, b: 2})"]
        );
        assert_eq!(errs("records:\n  - n: @x\n"), ["line 2: n: unsupported YAML syntax; quote the text"]);
        assert_eq!(errs("records:\n  - n: a: b\n"), ["line 2: n: ': ' inside a plain value; quote the text"]);
        assert_eq!(errs("records:\n  - n: \"abc\n"), ["line 2: n: unterminated double-quoted string"]);
        assert_eq!(errs("records:\n  - n: 'abc\n"), ["line 2: n: unterminated single-quoted string"]);
        assert_eq!(errs("records:\n  - n: \"a\" b\n"), ["line 2: n: trailing text after the quoted string"]);
        assert_eq!(
            errs("records:\n  - n: \"a\\qb\"\n"),
            ["line 2: n: bad escape in the double-quoted string (use \\\\, \\\", \\n, \\t, \\uXXXX)"]
        );
        assert_eq!(errs("records:\n  - k: {value: 1\n"), ["line 2: k: flow map not closed with '}'"]);
        assert_eq!(errs("records:\n  - k: {value 1}\n"), ["line 2: k: expected ':' after 'value' in the flow map"]);
        assert_eq!(errs("records:\n  - k: {value: 1, value: 2}\n"), ["line 2: k: 'value' given twice in the flow map"]);
        assert_eq!(errs("records:\n  - k: {a: 1} x\n"), ["line 2: k: trailing text after the flow map"]);
        assert_eq!(errs("records:\n  - k: {a: 1,}\n"), ["line 2: k: expected a key in the flow map, got '}'"]);
    }

    #[test]
    fn a_bad_field_is_left_out() {
        let (doc, errs) = parse("records:\n  - id: a\n    page: @x\n    type: t\n    page: 3\n");
        assert_eq!(errs.len(), 1);
        let r = &doc.records()[0];
        assert_eq!(r.get("page"), Some(&Value::Scalar(Scalar::Int("3".into()))));
        assert_eq!(r.text("type"), Some("t"));
    }

    #[test]
    fn quoting_and_numbers() {
        let (doc, errs) = parse(
            "records:\n  - a: 'it''s'\n    b: \"x\\u00b5\\n\"\n    c: 1e3\n    d: -007\n    e: .5\n    f: 3.\n    g: 1e\n    h: abc # note\n    i: \"\"\n    j: 12345678901234567890123\n",
        );
        assert!(errs.is_empty(), "{errs:?}");
        let r = &doc.records()[0];
        assert_eq!(r.text("a"), Some("it's"));
        assert_eq!(r.text("b"), Some("x\u{b5}\n"));
        assert_eq!(r.get("c"), Some(&Value::Scalar(Scalar::Float(1000.0))));
        assert_eq!(r.get("d"), Some(&Value::Scalar(Scalar::Int("-7".into()))));
        assert_eq!(r.get("e"), Some(&Value::Scalar(Scalar::Float(0.5))));
        assert_eq!(r.get("f"), Some(&Value::Scalar(Scalar::Float(3.0))));
        assert_eq!(r.text("g"), Some("1e"));
        assert_eq!(r.text("h"), Some("abc"));
        assert_eq!(r.text("i"), Some(""));
        assert_eq!(r.get("j"), Some(&Value::Scalar(Scalar::Int("12345678901234567890123".into()))));
    }

    #[test]
    fn a_single_quoted_string_gives_back_a_trailing_pair() {
        // The Python regex backtracks: `'a''` is the string `a` followed by a stray quote.
        assert_eq!(errs("records:\n  - n: 'a''\n"), ["line 2: n: trailing text after the quoted string"]);
    }

    #[test]
    fn the_last_record_with_an_id_wins() {
        let (doc, _) = parse("records:\n  - id: a#x-1\n    n: 1\n  - id: a#x-1\n    n: 2\n");
        assert_eq!(doc.find("a#x-1").unwrap().get("n"), Some(&Value::Scalar(Scalar::Int("2".into()))));
    }

    // ---- tests/test_records.py, ported: the validator (the check cases are in crates/merlit/tests/check.rs) ----

    const KEY: &str = "Testauthor_2099";

    const VALID: &str = r##"# a comment
schema_version: 2
records:
  - id: Testauthor_2099#rate-1
    type: rate
    page: 2
    reaction: "e-aq + O2 -> O2.-"
    k: {value: 1.9e10, unit: "M-1 s-1"}
    o2: {value: 21, unit: "%"}   # trailing comment
    ph: {value: 7, unit: pH}
    verified: {date: 2026-11-24, page: 2}
    note: 'it''s "measured"'
  - id: Testauthor_2099#gvalue-1
    type: gvalue
    page: 1
    species: •OH
    g: {value: 2.7, unit: molecules/100 eV}
    dose: {value: 2, unit: Gy}
    dpp: {value: 1.5, unit: Gy}
  - id: Testauthor_2099#beam-1
    type: beam
    page: 2
    particle: electron
    energy: {value: 6, unit: MeV}
    pulse_length: {value: 1, unit: "µs"}
    frequency: {value: 100, unit: Hz}
    dose_rate: {value: 1e6, unit: Gy/s}
  - id: Testauthor_2099#finding-1
    type: finding
    page: 2
    statement: "Oxygen is depleted within the pulse."
    time: {value: 0, unit: ""}
"##;

    fn set(pages: &[i64]) -> BTreeSet<i64> {
        pages.iter().copied().collect()
    }

    /// The parse errors of `text`, else its schema errors with the key and the pages {1, 2}.
    fn problems(text: &str) -> Vec<String> {
        let (doc, errors) = parse(text);
        if !errors.is_empty() {
            return errors;
        }
        validate(&doc, Some(KEY), Some(&set(&[1, 2])), None)
    }

    /// A single rate record with the given fields replaced (None removes a field; a new key goes last).
    fn one(fields: &[(&str, Option<&str>)]) -> String {
        let mut base: Vec<(String, String)> = [
            ("id", "Testauthor_2099#rate-1"),
            ("type", "rate"),
            ("page", "2"),
            ("reaction", "\"A + B -> C\""),
            ("k", "{value: 1, unit: s-1}"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        for (k, v) in fields {
            let at = base.iter().position(|(b, _)| b == k);
            match (v, at) {
                (None, Some(i)) => {
                    base.remove(i);
                }
                (None, None) => {}
                (Some(v), Some(i)) => base[i].1 = v.to_string(),
                (Some(v), None) => base.push((k.to_string(), v.to_string())),
            }
        }
        let id = base.remove(0).1;
        let mut out = format!("schema_version: 2\nrecords:\n  - id: {id}");
        for (k, v) in base {
            out += &format!("\n    {k}: {v}");
        }
        out + "\n"
    }

    fn assert_error(errors: &[String], needles: &[&str]) {
        assert!(!errors.is_empty(), "expected an error");
        let text = errors.join("\n");
        for n in needles {
            assert!(text.contains(n), "{n:?} not in {text:?}");
        }
        assert!(errors.iter().all(|e| e.starts_with("line ")), "{errors:?}");
    }

    fn text(s: &str) -> Value {
        Value::Scalar(Scalar::Text(s.into()))
    }

    fn int(s: &str) -> Scalar {
        Scalar::Int(s.into())
    }

    #[test]
    fn valid_file_parses_and_validates() {
        let (doc, errors) = parse(VALID);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(doc.schema_version, Some(2));
        let ids: Vec<&str> = doc.records().iter().filter_map(Record::id).collect();
        assert_eq!(
            ids,
            [
                "Testauthor_2099#rate-1",
                "Testauthor_2099#gvalue-1",
                "Testauthor_2099#beam-1",
                "Testauthor_2099#finding-1"
            ]
        );
        let first = &doc.records()[0];
        assert_eq!(
            first.get("k"),
            Some(&Value::Map(vec![
                ("value".into(), Scalar::Float(1.9e10)),
                ("unit".into(), Scalar::Text("M-1 s-1".into()))
            ]))
        );
        assert_eq!(
            first.get("o2"),
            Some(&Value::Map(vec![("value".into(), int("21")), ("unit".into(), Scalar::Text("%".into()))]))
        );
        assert_eq!(
            first.get("verified"),
            Some(&Value::Map(vec![("date".into(), Scalar::Text("2026-11-24".into())), ("page".into(), int("2"))]))
        );
        assert_eq!(first.text("note"), Some("it's \"measured\""));
        assert_eq!((first.line, first.line_of("k")), (4, Some(8)));
        assert_eq!(doc.records()[1].text("species"), Some("•OH"));
        assert!(validate(&doc, Some(KEY), Some(&set(&[1, 2])), None).is_empty());
    }

    // scenario: records/Empty list is valid
    #[test]
    fn empty_record_list_is_valid() {
        assert!(problems("schema_version: 2\nrecords: []\n").is_empty());
        assert!(problems("schema_version: 2\nrecords:\n").is_empty());
    }

    // scenario: records/List may be unindented
    #[test]
    fn unindented_list_and_crlf_are_valid() {
        let text = VALID.replace("  - id", "- id").replace("\n    ", "\n  ").replace('\n', "\r\n");
        assert_eq!(problems(&text), Vec::<String>::new());
    }

    #[test]
    fn validation_without_key_or_pages_skips_those_checks() {
        let (doc, errors) = parse(&VALID.replace("Testauthor_2099", "Other_2000"));
        assert!(errors.is_empty());
        assert!(validate(&doc, None, None, None).is_empty());
    }

    // scenario: records/Syntax errors carry their line
    #[test]
    fn parse_errors_carry_line_numbers() {
        for (text, needle) in [
            ("schema_version: 2\nrecords:\n  - id: x\n    k: {value: 1, unit: s\n", "line 4: k: flow map not closed"),
            ("schema_version: 2\nrecords:\n  - id: x\n    k: {value 1}\n", "line 4: k: expected ':'"),
            ("schema_version: 2\nrecords:\n  - id: x\n    k: {a: {b: 1}}\n", "line 4: k:"),
            ("schema_version: 2\nrecords:\n  - id: x\n    k:\n      value: 1\n", "line 4: k: missing value"),
            ("schema_version: 2\nrecords:\n  - id: x\n    note: \"open\n", "line 4: note: unterminated"),
            ("schema_version: 2\nrecords:\n  - id: x\n    note: 'a' b\n", "line 4: note: trailing text"),
            ("schema_version: 2\nrecords:\n  - id: x\n    note: a: b\n", "line 4: note: ': ' inside"),
            ("schema_version: 2\nrecords:\n  - id: x\n    note: [a, b]\n", "line 4: note: unsupported YAML"),
            ("schema_version: 2\nrecords:\n  - id: x\n    note: \"\\q\"\n", "line 4: note: bad escape"),
            ("schema_version: 2\nrecords:\n  - id: x\n    note: 'a\tb'\n", "line 4: note: literal tab"),
            ("schema_version: 2\nrecords:\n  - id: x\n  \tpage: 1\n", "line 4: tab in the indentation"),
            ("schema_version: 2\nrecords:\n  - id: x\n    id: y\n", "line 4: 'id' given twice"),
            ("schema_version: 2\nrecords:\n  - id: x\n    this is not yaml\n", "line 4: expected '<key>: <value>'"),
            ("schema_version: 2\nrecords: oops\n", "line 2: 'records' must be a list"),
            ("schema_version: 2\nschema_version: 2\nrecords: []\n", "line 2: 'schema_version' given twice"),
            ("schema_version: one\nrecords: []\n", "line 1: schema_version must be an integer"),
            ("schema_version: 2\nextra: 1\nrecords: []\n", "line 2: unknown top-level key 'extra'"),
            ("schema_version: 2\n- id: x\nrecords: []\n", "line 2: record outside 'records:'"),
            ("schema_version: 2\nrecords:\n    page: 1\n", "line 3: 'page' outside a '- ' record"),
        ] {
            let errors = parse(text).1;
            assert!(errors.iter().any(|e| e.contains(needle)), "{needle}: {errors:?}");
        }
    }

    // scenario: records/Missing version is reported
    // scenario: records/Version one points to the migration
    // scenario: records/Other versions are refused
    #[test]
    fn missing_or_wrong_schema_version() {
        assert_error(&problems("records: []\n"), &["missing 'schema_version'"]);
        assert_error(
            &problems("schema_version: 1\nrecords: []\n"),
            &["line 1: unsupported schema_version 1", "merlit build migrate"],
        );
        assert_error(
            &problems("schema_version: 3\nrecords: []\n"),
            &["line 1: unsupported schema_version 3", "update the tools"],
        );
        assert_error(&problems("schema_version: 2\n"), &["missing 'records:'"]);
    }

    #[test]
    fn one_valid_record_baseline() {
        assert_eq!(problems(&one(&[])), Vec::<String>::new());
    }

    // scenario: records/Id names card key and type
    // scenario: records/Unknown or missing type is refused
    #[test]
    fn bad_type_and_id() {
        assert_error(&problems(&one(&[("type", Some("measure"))])), &["line 4: unknown type 'measure'"]);
        assert_error(&problems(&one(&[("type", None)])), &["missing 'type'"]);
        assert_error(
            &problems(&one(&[("id", Some("Testauthor_2099#gvalue-1"))])),
            &["says type 'gvalue', the record says 'rate'"],
        );
        assert_error(
            &problems(&one(&[("id", Some("Other_2000#rate-1"))])),
            &["does not start with the card key 'Testauthor_2099'"],
        );
        for bad in [
            "Testauthor_2099#rate-0",
            "Testauthor_2099#rate-01",
            "Testauthor_2099#rate",
            "rate-1",
            "Testauthor_2099#rate-x",
        ] {
            assert_error(&problems(&one(&[("id", Some(bad))])), &["bad id"]);
        }
    }

    // scenario: records/Duplicate id is refused
    #[test]
    fn duplicate_ids() {
        let text = one(&[]) + "  - id: Testauthor_2099#rate-1\n    type: rate\n    page: 1\n    reaction: A -> B\n    k: {value: 1, unit: s-1}\n";
        assert_error(&problems(&text), &["line 8: duplicate id 'Testauthor_2099#rate-1' (first on line 3)"]);
    }

    // scenario: records/Page has a marker
    #[test]
    fn page_required_integer_and_in_markers() {
        assert_error(&problems(&one(&[("page", None)])), &["missing 'page'"]);
        for bad in ["0", "two", "1.5"] {
            assert_error(&problems(&one(&[("page", Some(bad))])), &["page must be a PDF page index"]);
        }
        assert_error(&problems(&one(&[("page", Some("3"))])), &["line 5: page 3 has no '<!-- page 3 -->' marker"]);
    }

    // scenario: records/Source decides which text
    #[test]
    fn source_main_si_and_default() {
        assert!(problems(&one(&[("source", Some("main"))])).is_empty());
        assert_eq!(problems(&one(&[])), problems(&one(&[("source", Some("main"))])));
        assert_error(
            &problems(&one(&[("source", Some("supplement"))])),
            &["line 8: unknown source 'supplement' (want main, si)"],
        );
        assert_error(&problems(&one(&[("source", Some("\"\""))])), &["unknown source"]);
    }

    // scenario: records/Source decides which text
    #[test]
    fn si_records_are_checked_against_the_si_markers() {
        let (doc, errors) = parse(&one(&[
            ("source", Some("si")),
            ("page", Some("4")),
            ("verified", Some("{date: 2026-11-24, page: 4}")),
        ]));
        assert!(errors.is_empty());
        let main = set(&[1, 2]);
        assert!(validate(&doc, Some(KEY), Some(&main), None).is_empty());
        assert!(validate(&doc, Some(KEY), Some(&main), Some(&set(&[4]))).is_empty());
        assert_error(
            &validate(&doc, Some(KEY), Some(&main), Some(&set(&[1, 2]))),
            &["page 4 has no '<!-- page 4 -->' marker in the SI text", "verified page 4 has no"],
        );
        let (main_doc, _) = parse(&one(&[("page", Some("4"))]));
        assert_error(
            &validate(&main_doc, Some(KEY), Some(&main), Some(&set(&[4]))),
            &["page 4 has no '<!-- page 4 -->' marker in the .lite.md"],
        );
    }

    // scenario: records/Figure names a data file
    #[test]
    fn figure_shape() {
        assert!(problems(&one(&[("figure", Some("{name: \"Fig. 35\", file: \"fig-35.json\"}"))])).is_empty());
        assert!(problems(&one(&[("figure", Some("{file: fig-35.json, name: 'Fig. 35'}"))])).is_empty());
        for (bad, needle) in [
            (r#"{name: "Fig. 35"}"#, "figure must be"),
            (r#"{file: "fig-35.json"}"#, "figure must be"),
            (r#"{name: "Fig. 35", file: "fig-35.json", dpi: 3}"#, "figure must be"),
            (r#""Fig. 35""#, "figure must be"),
            (r#"{name: "", file: "fig-35.json"}"#, "figure name must be non-empty text"),
            (r#"{name: 35, file: "fig-35.json"}"#, "figure name must be non-empty text"),
            (r#"{name: "Fig. 35", file: "fig-35.txt"}"#, "figure file must be the name of a .json or .csv file"),
            (
                r#"{name: "Fig. 35", file: "digitised/fig-35.json"}"#,
                "figure file must be the name of a .json or .csv file",
            ),
            (r#"{name: "Fig. 35", file: "..\fig-35.json"}"#, "figure file must be the name of a .json or .csv file"),
            (r#"{name: "Fig. 35", file: ".json"}"#, "figure file must be the name of a .json or .csv file"),
            (r#"{name: "Fig. 35", file: 35}"#, "figure file must be the name of a .json or .csv file"),
        ] {
            assert_error(&problems(&one(&[("figure", Some(bad))])), &["line 8:", needle]);
        }
    }

    // scenario: records/Written file reads back the same
    #[test]
    fn v2_fields_round_trip_through_the_writer() {
        let (doc, errors) = parse(&one(&[
            ("source", Some("si")),
            ("page", Some("1")),
            ("figure", Some("{file: fig-35.json, name: 'Fig. 35'}")),
        ]));
        assert!(errors.is_empty());
        let out = dump(&doc.plain()).unwrap();
        assert_eq!(
            out,
            "schema_version: 2\nrecords:\n  - id: \"Testauthor_2099#rate-1\"\n    type: \"rate\"\n    page: 1\n    source: \"si\"\n    \
             figure: {name: \"Fig. 35\", file: \"fig-35.json\"}\n    reaction: \"A + B -> C\"\n    k: {value: 1, unit: \"s-1\"}\n"
        );
        let (again, errors) = parse(&out);
        assert!(errors.is_empty());
        assert_eq!(dump(&again.plain()).unwrap(), out);
    }

    // scenario: records/Verified mark is complete
    #[test]
    fn verified() {
        assert!(problems(&one(&[("verified", Some("{date: 2026-11-24, page: 2}"))])).is_empty());
        for (bad, needle) in [
            ("{date: 2026-13-45, page: 2}", "real date"),
            ("{date: 24/11/2026, page: 2}", "real date"),
            ("{date: 2026-11-24}", "verified must be"),
            ("{date: 2026-11-24, page: 2, by: me}", "verified must be"),
            ("yes", "verified must be"),
            ("{date: 2026-11-24, page: 9}", "verified page 9 has no"),
        ] {
            assert_error(&problems(&one(&[("verified", Some(bad))])), &[needle]);
        }
    }

    // scenario: records/Required and unknown fields
    #[test]
    fn required_and_unknown_keys() {
        assert_error(&problems(&one(&[("reaction", None)])), &["missing 'reaction' (required for a rate record)"]);
        assert_error(&problems(&one(&[("k", None)])), &["missing 'k'"]);
        assert_error(&problems(&one(&[("species", Some("\"OH\""))])), &["unknown key 'species' for a rate record"]);
        assert_error(&problems(&one(&[("color", Some("red"))])), &["unknown key 'color'"]);
        assert_error(&problems(&one(&[("g", Some("{value: 1, unit: x}"))])), &["unknown key 'g' for a rate record"]);
    }

    // scenario: records/Quantity is complete
    #[test]
    fn bad_quantities() {
        for (quantity, needle) in [
            ("{value: 1}", "needs both value and unit"),
            ("{unit: s-1}", "needs both value and unit"),
            ("{value: 1, unit: s-1, error: 2}", "unknown quantity key 'error'"),
            ("{value: high, unit: s-1}", "value must be a number"),
            ("{value: \"1\", unit: s-1}", "value must be a number"),
            ("{value: 1, unit: 1}", "unit must be text"),
            ("12", "must be a quantity"),
            ("text", "must be a quantity"),
        ] {
            assert_error(&problems(&one(&[("k", Some(quantity))])), &["k:", needle]);
        }
    }

    // scenario: records/Condition is a quantity
    #[test]
    fn bad_quantity_in_a_condition() {
        assert_error(&problems(&one(&[("dose", Some("{value: 2}"))])), &["dose:", "needs both"]);
        assert_error(&problems(&one(&[("pulse_length", Some("3"))])), &["pulse_length:", "must be a quantity"]);
    }

    // scenario: records/Reaction has two sides
    #[test]
    fn bad_reactions() {
        for reaction in [
            "\"A + B\"",
            "\"A -> B -> C\"",
            "\"-> B\"",
            "\"A ->\"",
            "\"A + -> B\"",
            "\"A ->B\"",
            "\"A  +  B -> C\"",
            "\"\"",
        ] {
            assert_error(&problems(&one(&[("reaction", Some(reaction))])), &["reaction"]);
        }
    }

    #[test]
    fn good_reactions() {
        for reaction in ["\"e-aq + O2 -> O2.-\"", "H2O2 -> 2 OH", "\"•OH + •OH -> H2O2\"", "\"H+ + e-aq -> H\""] {
            assert!(problems(&one(&[("reaction", Some(reaction))])).is_empty(), "{reaction}");
        }
    }

    // scenario: records/Empty text is refused
    #[test]
    fn empty_strings_rejected() {
        assert_error(&problems(&one(&[("note", Some("\"\""))])), &["note must be non-empty text"]);
    }

    // scenario: records/All errors are reported together
    #[test]
    fn all_errors_of_a_file_are_reported_together() {
        let text = one(&[("page", Some("0")), ("k", Some("{value: x, unit: s-1}")), ("extra", Some("1"))]);
        assert_eq!(problems(&text).len(), 3);
    }

    // scenario: records/Amount needs species and amount
    #[test]
    fn amount_type_needs_species_and_amount() {
        let amount =
            [("id", Some("Testauthor_2099#amount-1")), ("type", Some("amount")), ("reaction", None), ("k", None)];
        let with = |more: &[(&'static str, Option<&'static str>)]| one(&[&amount[..], more].concat());
        let ok = with(&[
            ("species", Some("\"PFOS\"")),
            ("amount", Some("{value: 3853.4, unit: ng}")),
            ("dose", Some("{value: 0, unit: kGy}")),
        ]);
        assert!(problems(&ok).is_empty());
        assert_error(&problems(&with(&[("species", Some("\"PFOS\""))])), &["amount"]);
        assert_error(&problems(&with(&[("amount", Some("{value: 1, unit: ng}"))])), &["species"]);
    }

    /// The exact texts of records.py (checked against Python 3.13): `str()` of a non-text value in a
    /// message, `$` before a final newline, Python's `\s`, real dates.
    #[test]
    fn messages_and_edges_are_records_pys() {
        let errs = problems(&one(&[("type", Some("{a: x, n: 1.0}")), ("source", Some("2"))]));
        assert_eq!(
            errs,
            [
                "line 4: unknown type '{'a': 'x', 'n': 1.0}' (want rate, gvalue, beam, amount, finding)",
                "line 8: unknown source '2' (want main, si)",
                "line 6: unknown key 'reaction'",
                "line 7: unknown key 'k'"
            ]
        );
        let errs = problems(&one(&[("id", Some("1e3"))]));
        assert_eq!(
            errs,
            ["line 3: bad id '1000.0' (want <Key>#<type>-<N>, N a positive integer without leading zeros)"]
        );
        let errs = problems(&one(&[
            ("color", Some("red")),
            ("type", Some("finding")),
            ("id", Some("Testauthor_2099#finding-1")),
        ]));
        let want = "for a finding record (want dose, dose_rate, dpp, frequency, o2, ph, pulse_length, statement, temperature, time)";
        assert_eq!(
            errs,
            [
                format!("line 6: unknown key 'reaction' {want}"),
                format!("line 7: unknown key 'k' {want}"),
                format!("line 8: unknown key 'color' {want}"),
                "line 3: missing 'statement' (required for a finding record)".to_string(),
            ]
        );
        assert_eq!(split_id("K_1#rate-1\n"), Some(("K_1", "rate", "1")));
        assert_eq!(split_id("K\u{1c}1#rate-1"), None);
        assert_eq!(split_id("K_1#rate-1\n\n"), None);
        assert!(
            real_date("2024-02-29")
                && !real_date("2023-02-29")
                && !real_date("0000-01-01")
                && !real_date("2026-11-24\n")
        );
        assert!(date_shaped("2026-11-24\n") && !date_shaped("2026-1-24"));
        assert!(species_shaped("A\n") && !species_shaped("A \n") && !species_shaped("A\nB") && species_shaped("A\rB"));
    }

    // ---- tests/test_migrate.py, ported: the writer and the migrations (the file cases are the CLI's) ----

    fn parsed(text: &str) -> Doc {
        let (doc, errors) = parse(text);
        assert!(errors.is_empty(), "{errors:?}");
        doc
    }

    /// Test-only v2 -> v3 (there is no v3): `note` becomes `comment`, `page` is kept.
    fn step_2_to_3(mut doc: PlainDoc) -> PlainDoc {
        for rec in &mut doc.records {
            if let Some(i) = rec.iter().position(|(k, _)| k == "note") {
                let (_, v) = rec.remove(i);
                rec.push(("comment".into(), v));
            }
        }
        doc
    }

    #[test]
    fn writer_orders_keys_and_quotes_strings() {
        let text = "schema_version: 2\nrecords:\n  - note: it's \"x\"\n    o2: {unit: \"%\", value: 21}\n    \
                    k: {value: 1.9e10, unit: M-1 s-1}\n    reaction: \"A -> B\"\n    page: 2\n    type: rate\n    \
                    id: K_2000#rate-1\n    verified: {date: 2026-11-24, page: 2}\n";
        assert_eq!(
            dump(&parsed(text).plain()).unwrap(),
            "schema_version: 2\nrecords:\n  - id: \"K_2000#rate-1\"\n    type: \"rate\"\n    page: 2\n    \
             reaction: \"A -> B\"\n    k: {value: 19000000000.0, unit: \"M-1 s-1\"}\n    \
             o2: {unit: \"%\", value: 21}\n    verified: {date: 2026-11-24, page: 2}\n    note: \"it's \\\"x\\\"\"\n"
        );
        assert_eq!(
            dump(&parsed("schema_version: 2\nrecords: []\n").plain()).unwrap(),
            "schema_version: 2\nrecords: []\n"
        );
    }

    #[test]
    fn migrate_runs_the_registered_steps_in_order() {
        let doc = parsed("schema_version: 1\nrecords:\n  - id: K_2000#finding-1\n    type: finding\n    page: 1\n    statement: s\n    note: n\n");
        let seen = std::cell::RefCell::new(vec![]);
        let first = |d: PlainDoc| {
            seen.borrow_mut().push(1);
            step_2_to_3(d)
        };
        let second = |d: PlainDoc| {
            seen.borrow_mut().push(2);
            d
        };
        let registry: [(i64, Step); 2] = [(1, &first), (2, &second)];
        let (new, passed) = migrate(&doc, 3, &registry).unwrap();
        assert_eq!((passed, seen.borrow().clone(), new.schema_version), (vec![1, 2], vec![1, 2], Some(3)));
        assert_eq!(plain_get(&new.records[0], "comment"), Some(&text("n")));
        assert_eq!(plain_get(&new.records[0], "note"), None);
        assert_eq!(migrate(&doc, 2, &[]).unwrap_err(), "no migration from schema_version 1");
        let newer = parsed("schema_version: 5\nrecords: []\n");
        assert_eq!(migrate(&newer, 2, &registry).unwrap_err(), "schema_version 5 cannot be migrated to 2");
        assert_eq!(
            migrate(&parsed("records: []\n"), 2, &registry).unwrap_err(),
            "schema_version None cannot be migrated to 2"
        );
    }

    #[test]
    fn registry_holds_the_v1_to_v2_step() {
        assert_eq!(SCHEMA_VERSION, 2);
        assert_eq!(MIGRATIONS.iter().map(|(from, _)| *from).collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn v1_to_v2_step_leaves_the_records_alone() {
        let doc = parsed(
            "schema_version: 1\nrecords:\n  - id: K_2000#finding-1\n    type: finding\n    page: 1\n    statement: s\n",
        );
        let (new, passed) = migrate(&doc, SCHEMA_VERSION, MIGRATIONS).unwrap();
        assert_eq!((passed, new.schema_version), (vec![1], Some(2)));
        let want: PlainRecord = vec![
            ("id".into(), text("K_2000#finding-1")),
            ("type".into(), text("finding")),
            ("page".into(), Value::Scalar(int("1"))),
            ("statement".into(), text("s")),
        ];
        assert_eq!(new.records, [want]);
    }

    // scenario: records/Other versions are refused
    #[test]
    fn check_rejects_a_schema_version_other_than_current() {
        for version in [0, 1, 3] {
            let errors = problems(&format!("schema_version: {version}\nrecords: []\n"));
            assert!(errors.iter().any(|e| e.contains("unsupported schema_version")), "{errors:?}");
        }
    }

    // scenario: records/Line separators are escaped
    #[test]
    fn writer_escapes_line_separator_characters() {
        for ch in ['\u{85}', '\u{2028}', '\u{2029}'] {
            let note = format!("a{ch}b");
            let rec: PlainRecord = vec![
                ("id".into(), text("X_2020#finding-1")),
                ("type".into(), text("finding")),
                ("page".into(), Value::Scalar(int("1"))),
                ("note".into(), text(&note)),
            ];
            let out = dump(&PlainDoc { schema_version: Some(2), records: vec![rec] }).unwrap();
            assert!(!out.contains(ch));
            assert_eq!(parsed(&out).records()[0].text("note"), Some(note.as_str()));
        }
    }

    #[test]
    fn writer_refuses_an_empty_record() {
        assert!(dump(&PlainDoc { schema_version: Some(2), records: vec![vec![]] }).is_err());
    }

    #[test]
    fn plain_drops_underscore_keys_as_plain_doc_did() {
        let doc = parsed("schema_version: 2\nrecords:\n  - id: K_2000#finding-1\n    _x: 1\n");
        assert_eq!(doc.plain().records, [vec![("id".to_string(), text("K_2000#finding-1"))]]);
    }
}
