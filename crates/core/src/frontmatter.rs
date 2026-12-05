//! Minimal frontmatter parser: flat `key: value` lines and inline `[a, b]`
//! lists, as in tasks/README.md. No nesting, no multi-line values.

use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Text(String),
    List(Vec<String>),
}

pub type Frontmatter = BTreeMap<String, Value>;

/// Split `---` delimited frontmatter from a document. Returns the parsed
/// fields and the remaining body; no frontmatter gives an empty map.
pub fn parse(doc: &str) -> (Frontmatter, &str) {
    let mut map = Frontmatter::new();
    let text = doc.strip_prefix('\u{feff}').unwrap_or(doc);
    let Some(rest) = text
        .strip_prefix("---\r\n")
        .or_else(|| text.strip_prefix("---\n"))
    else {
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
        let items = inner
            .split(',')
            .map(unquote)
            .filter(|s| !s.is_empty())
            .collect();
        Value::List(items)
    } else {
        Value::Text(unquote(v))
    }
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
}
