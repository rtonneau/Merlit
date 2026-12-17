//! Minimal frontmatter parser: flat `key: value` lines and inline `[a, b]`
//! lists, as in tasks/README.md. No nesting, no multi-line values.
//!
//! Two readings: [`parse`] (the Dashboard's, lenient: a BOM, indented keys) and [`parse_check`],
//! check.py's `parse_frontmatter` exactly, which the generated files (`records.sql` and
//! `records.sqlite`, then `INDEX.md` and `library.bib`) are built from.

use std::collections::BTreeMap;

use crate::pytext::{is_space, splitlines, strip};

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Text(String),
    List(Vec<String>),
}

impl Value {
    /// Python's `str()` of the value as check.py's reader returns it: the text, or a list as
    /// `['a', 'b']`.
    pub fn py_str(&self) -> String {
        match self {
            Value::Text(t) => t.clone(),
            Value::List(items) => {
                format!("[{}]", items.iter().map(|i| crate::pytext::repr_str(i)).collect::<Vec<_>>().join(", "))
            }
        }
    }

    /// Python's truth value: a non-empty text or list.
    pub fn truthy(&self) -> bool {
        match self {
            Value::Text(t) => !t.is_empty(),
            Value::List(items) => !items.is_empty(),
        }
    }
}

/// `str(fm.get(name, ""))` of a check.py frontmatter.
pub fn py_get(fm: &Frontmatter, name: &str) -> String {
    fm.get(name).map(Value::py_str).unwrap_or_default()
}

pub type Frontmatter = BTreeMap<String, Value>;

/// Split `---` delimited frontmatter from a document. Returns the parsed
/// fields and the remaining body; no frontmatter gives an empty map.
pub fn parse(doc: &str) -> (Frontmatter, &str) {
    let mut map = Frontmatter::new();
    let text = doc.strip_prefix('\u{feff}').unwrap_or(doc);
    let Some(rest) = text.strip_prefix("---\r\n").or_else(|| text.strip_prefix("---\n")) else {
        return (map, text);
    };
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        offset += line.len();
        let l = line.trim_end_matches(['\r', '\n']);
        if l.trim_end() == "---" {
            return (map, &rest[offset..]);
        }
        if l.trim().is_empty() || l.trim_start().starts_with('#') {
            continue;
        }
        if let Some((k, v)) = l.split_once(':') {
            map.insert(k.trim().to_string(), parse_value(v.trim()));
        }
    }
    // No closing delimiter: not frontmatter.
    (Frontmatter::new(), text)
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    for q in ['"', '\''] {
        if s.len() >= 2 && s.starts_with(q) && s.ends_with(q) {
            return s[1..s.len() - 1].to_string();
        }
    }
    s.to_string()
}

/// Drop a trailing ` # comment` (outside quotes).
fn strip_comment(v: &str) -> &str {
    let v = v.trim();
    for q in ['"', '\''] {
        if let Some(rest) = v.strip_prefix(q) {
            if let Some(end) = rest.find(q) {
                let after = &rest[end + 1..];
                if after.trim().is_empty() || after.trim_start().starts_with('#') {
                    return &v[..end + 2];
                }
            }
        }
    }
    match v.find(" #") {
        Some(i) => v[..i].trim_end(),
        None => v,
    }
}

fn parse_value(v: &str) -> Value {
    let v = strip_comment(v);
    if v.starts_with('[') && v.ends_with(']') {
        let inner = &v[1..v.len() - 1];
        let items = inner.split(',').map(unquote).filter(|s| !s.is_empty()).collect();
        Value::List(items)
    } else {
        Value::Text(unquote(v))
    }
}

/// check.py `unquote`: drop one pair of quotes that wraps a whole list item.
fn unquote_item(item: &str) -> &str {
    let mut c = item.chars();
    match (c.next(), c.next_back()) {
        (Some(a), Some(b)) if a == b && (a == '"' || a == '\'') => &item[1..item.len() - 1],
        _ => item,
    }
}

/// `re.sub(r"\s+#.*$", "", v)`: drop a trailing ` # comment`.
fn drop_comment(v: &str) -> &str {
    let mut run = None;
    for (i, c) in v.char_indices() {
        if is_space(c) {
            run.get_or_insert(i);
        } else {
            if c == '#' {
                if let Some(r) = run {
                    return &v[..r];
                }
            }
            run = None;
        }
    }
    v
}

/// The body of `\A---\r?\n(.*?)\r?\n---\s*(?:\r?\n|\Z)` (with `re.S`), or None.
fn check_block(text: &str) -> Option<&str> {
    check_match(text).map(|(block, _)| block)
}

/// The match of check.py's frontmatter regex `\A---\r?\n(.*?)\r?\n---\s*(?:\r?\n|\Z)` (with
/// `re.S`): its group and the end of the whole match.
fn check_match(text: &str) -> Option<(&str, usize)> {
    let rest = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n"))?;
    let offset = text.len() - rest.len();
    // the closing `---` starts a line and is followed by white space up to a line end or the end;
    // the greedy `\s*` then gives back up to its last line break (or keeps the run up to the end)
    let closes = |after: &str| {
        let run = after.char_indices().find(|&(_, c)| !is_space(c)).map_or(after.len(), |(i, _)| i);
        if run == after.len() {
            Some(run)
        } else {
            after[..run].rfind('\n').map(|nl| nl + 1)
        }
    };
    for (i, _) in rest.char_indices().chain(std::iter::once((rest.len(), ' '))) {
        let tail = &rest[i..];
        for nl in ["\r\n---", "\n---"] {
            if let Some(after) = tail.strip_prefix(nl) {
                if let Some(len) = closes(after) {
                    return Some((&rest[..i], offset + i + nl.len() + len));
                }
            }
        }
    }
    None
}

/// What check.py's `re.sub(<frontmatter regex>, "", text, count=1)` leaves: the text after the
/// frontmatter block and the line break that closes it (the whole text when there is no block).
pub fn check_body(text: &str) -> &str {
    check_match(text).map_or(text, |(_, end)| &text[end..])
}

/// `^([A-Za-z_][\w-]*):\s*(.*)$`: the key and the value text of a frontmatter line.
fn check_line(line: &str) -> Option<(&str, &str)> {
    let first = line.chars().next()?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    let end = line
        .char_indices()
        .find(|&(_, c)| !(c.is_alphanumeric() || c == '_' || c == '-'))
        .map_or(line.len(), |(i, _)| i);
    let value = line[end..].strip_prefix(':')?;
    Some((&line[..end], value.trim_start_matches(is_space)))
}

/// check.py's `parse_frontmatter`: None when the text does not open with a `---` block. A line
/// `key: value` at the start of the line; a value that starts with `[` is a list (up to its last
/// `]`, split on commas, each item stripped and unquoted, empty items dropped), a quoted value
/// runs to its closing quote, a plain one loses a trailing ` # comment`. A later key wins.
pub fn parse_check(text: &str) -> Option<Frontmatter> {
    let block = check_block(text)?;
    let mut map = Frontmatter::new();
    for line in splitlines(block) {
        let Some((name, val)) = check_line(line) else {
            continue;
        };
        let val = strip(val);
        let value = if let Some(after) = val.strip_prefix('[') {
            let inner = match val.rfind(']') {
                Some(end) if end > 0 => &val[1..end],
                _ => after,
            };
            Value::List(
                inner.split(',').filter(|x| !strip(x).is_empty()).map(|x| unquote_item(strip(x)).to_string()).collect(),
            )
        } else if let Some(q) = val.chars().next().filter(|c| *c == '"' || *c == '\'') {
            let body = &val[1..];
            Value::Text(body.find(q).map_or(body, |end| &body[..end]).to_string())
        } else {
            Value::Text(strip(drop_comment(val)).to_string())
        };
        map.insert(name.to_string(), value);
    }
    Some(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flat_and_lists() {
        let doc = "---\ntitle: \"A paper\"\ntags: [flash, pfas]\nempty: []\n---\nbody\n";
        let (fm, body) = parse(doc);
        assert_eq!(fm["title"], Value::Text("A paper".into()));
        assert_eq!(fm["tags"], Value::List(vec!["flash".into(), "pfas".into()]));
        assert_eq!(fm["empty"], Value::List(vec![]));
        assert_eq!(body, "body\n");
    }

    #[test]
    fn strips_inline_comments() {
        let doc = "---\nyear: 2020   # December\njournal: \"ES&T\"   # 54(7)\ntags: [a, b] # x\n---\n";
        let (fm, _) = parse(doc);
        assert_eq!(fm["year"], Value::Text("2020".into()));
        assert_eq!(fm["journal"], Value::Text("ES&T".into()));
        assert_eq!(fm["tags"], Value::List(vec!["a".into(), "b".into()]));
    }

    #[test]
    fn quotes_comments_and_inline_lists() {
        // ported from the deleted JS core test (mobile/core frontmatter.js)
        let (fm, body) = parse("---\ntitle: \"A: b\"   # c\ntags: [x, \"y\"]\n---\nrest\n");
        assert_eq!(fm["title"], Value::Text("A: b".into()));
        assert_eq!(fm["tags"], Value::List(vec!["x".into(), "y".into()]));
        assert_eq!(body, "rest\n");
    }

    #[test]
    fn no_frontmatter() {
        let (fm, body) = parse("just text\n");
        assert!(fm.is_empty());
        assert_eq!(body, "just text\n");
    }

    #[test]
    fn check_body_is_what_the_regex_leaves() {
        // the results of Python 3.14's re.sub(<the regex>, "", text, count=1, flags=re.S)
        for (text, body) in [
            ("---\nstatus: open\n---\nbody\n", "body\n"),
            ("---\na: b\n---  \n\n  body", "  body"),
            ("---\na: b\n--- \t ", ""),
            ("---\r\na: b\r\n---\r\nbody", "body"),
            ("---\na: b\n---x\nbody\n", "---\na: b\n---x\nbody\n"),
            ("no block\n", "no block\n"),
            ("---\na: b\n---\n \n \nlast", "last"),
        ] {
            assert_eq!(check_body(text), body, "{text:?}");
        }
    }

    #[test]
    fn check_reads_as_check_py() {
        let fm = parse_check("---\nkey: Cui_2020  # note\nauthors: [Cui J., \"Doe, J.\", '', ]\ntitle: \"A: b\" rest\nyear: '2020\n  indented: x\n---  \nbody").unwrap();
        assert_eq!(fm["key"], Value::Text("Cui_2020".into()));
        // commas split even inside quotes; an item of two quotes is an empty name
        assert_eq!(fm["authors"], Value::List(vec!["Cui J.".into(), "\"Doe".into(), "J.\"".into(), "".into()]));
        assert_eq!(fm["title"], Value::Text("A: b".into()));
        assert_eq!(fm["year"], Value::Text("2020".into()));
        assert!(!fm.contains_key("indented"));
        // a list runs to its last `]`; a list without one runs to the end
        let fm = parse_check("---\r\na: [x] # see [1]\r\nb: [y, z\r\n---\r\n").unwrap();
        assert_eq!(fm["a"], Value::List(vec!["x] # see [1".into()]));
        assert_eq!(fm["b"], Value::List(vec!["y".into(), "z".into()]));
        // no block: a BOM, an empty block, a closer followed by text, no closer
        for text in ["\u{feff}---\nkey: A\n---\n", "---\n---\n", "---\nkey: A\n---x\n", "---\nkey: A\n", "key: A\n"] {
            assert_eq!(parse_check(text), None, "{text:?}");
        }
        assert_eq!(parse_check("---\n\n---").unwrap(), Frontmatter::new());
        assert_eq!(parse_check("---\nkey: A\n---x\n---\n").unwrap()["key"], Value::Text("A".into()));
    }
}
