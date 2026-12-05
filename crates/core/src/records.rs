//! Read a paper's `records.yaml` (schema v2): the strict YAML subset of `tools/base/records.py`.
//!
//! Read-only and pure: [`parse`] takes the text and returns the [`Doc`] it could read plus the
//! `line N: ...` parse errors (the same texts as `records.parse_records`; a field that fails to
//! parse is left out of its record). [`Doc::find`] looks a record up by its ID. This module only
//! parses; the schema checks (types, required fields, ID shape, pages) are the validator's job.
//!
//! The subset: top-level `schema_version: <int>` and `records:` (a list of `- ` items, or `[]`);
//! every record is a `- ` item whose `key: value` lines follow at any deeper indent; a value is a
//! number, a plain, 'single-quoted' or "double-quoted" string, or a one-level flow map
//! `{value: 2, unit: Gy}` of those. Comments (`#`) and blank lines are free.

use crate::pytext::{head, is_space, lstrip, rstrip, splitlines, strip};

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
fn plain(text: &str) -> Result<Scalar, String> {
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
fn quoted(chars: &[char], pos: usize) -> Result<(String, usize), String> {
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

fn skip_spaces(c: &[char], mut i: usize) -> usize {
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
fn scalar(value: &str) -> Result<Value, String> {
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
fn key_value(body: &str) -> Option<(&str, &str)> {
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
            errors.push(format!("line {number}: expected '<key>: <value>' or '- <key>: <value>', got '{}'", head(body, 40)));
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
                _ => errors.push(format!("line {number}: unknown top-level key '{key}' (want schema_version, records)")),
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
}
