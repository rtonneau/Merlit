//! Bounded tool results, the server's refusals as error texts, the argument check, and the bits of
//! Python semantics they need (`len` in characters, `repr`, `==`). Every text and limit is
//! dashboard_mcp.py's.

use merlit_core::pytext;

use super::{Fail, ERROR_MAX, R, RESULT_MAX};
use crate::pyjson::Value as V;

/// `len(s)`: characters, not bytes.
pub fn char_len(s: &str) -> usize {
    s.chars().count()
}

/// `s[start:end]` in characters (`end` past the end is the end).
pub fn char_slice(s: &str, start: usize, end: usize) -> &str {
    let mut idx = s.char_indices().map(|(i, _)| i).chain(std::iter::once(s.len()));
    let from = idx.by_ref().nth(start).unwrap_or(s.len());
    if end <= start {
        return &s[from..from];
    }
    let to = idx.nth(end - start - 1).unwrap_or(s.len());
    &s[from..to]
}

/// `type(v).__name__` of the decoded value.
pub fn pytype(v: &V) -> &'static str {
    match v {
        V::Null => "NoneType",
        V::Bool(_) => "bool",
        V::Int(_) => "int",
        V::Float(_) => "float",
        V::Str(_) => "str",
        V::Arr(_) => "list",
        V::Obj(_) => "dict",
    }
}

/// `repr(v)`, as a message shows it.
pub fn py_repr(v: &V) -> String {
    match v {
        V::Str(s) => pytext::repr_str(s),
        V::Arr(items) => format!("[{}]", items.iter().map(py_repr).collect::<Vec<_>>().join(", ")),
        V::Obj(items) => format!(
            "{{{}}}",
            items
                .iter()
                .map(|(k, v)| format!("{}: {}", pytext::repr_str(k), py_repr(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        other => other.to_string(),
    }
}

/// `str(v)`, as a message shows it.
pub fn py_str(v: &V) -> String {
    match v {
        V::Arr(_) | V::Obj(_) => py_repr(v),
        other => other.to_string(),
    }
}

/// Python's `==` on decoded values (`1 == 1.0 == True`; dicts whatever their order).
pub fn py_eq(a: &V, b: &V) -> bool {
    let num = |v: &V| match v {
        V::Bool(x) => Some(f64::from(u8::from(*x))),
        V::Int(i) => Some(*i as f64),
        V::Float(f) => Some(*f),
        _ => None,
    };
    match (a, b) {
        (V::Int(x), V::Int(y)) => x == y,
        (V::Null, V::Null) => true,
        (V::Str(x), V::Str(y)) => x == y,
        (V::Arr(x), V::Arr(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| py_eq(p, q)),
        (V::Obj(x), V::Obj(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.iter().any(|(k2, v2)| k == k2 && py_eq(v, v2)))
        }
        _ => matches!((num(a), num(b)), (Some(x), Some(y)) if x == y),
    }
}

/// The items of an object (Python's `.get` on it), else the AttributeError Python raised.
pub fn dict(v: &V) -> R<&Vec<(String, V)>> {
    match v {
        V::Obj(items) => Ok(items),
        other => Err(Fail::Bug(format!("'{}' object has no attribute 'get'", pytype(other)))),
    }
}

/// `d.get(key)` of an object (None when missing), else Python's AttributeError.
pub fn get<'a>(v: &'a V, key: &str) -> R<Option<&'a V>> {
    Ok(dict(v)?.iter().find(|(k, _)| k == key).map(|(_, v)| v))
}

/// `d.get(key)` as a value (null when missing).
pub fn get_or_null(v: &V, key: &str) -> R<V> {
    Ok(get(v, key)?.cloned().unwrap_or(V::Null))
}

/// The items of a list to iterate (`d.get(key, [])`), else Python's TypeError.
pub fn list_of(v: Option<&V>) -> R<&[V]> {
    match v {
        None => Ok(&[]),
        Some(V::Arr(items)) => Ok(items),
        Some(other) => Err(Fail::Bug(format!("'{}' object is not iterable", pytype(other)))),
    }
}

/// A text of the answer (`len()` and slicing of it), else Python's TypeError.
pub fn text_of(v: Option<&V>) -> R<String> {
    match v {
        None => Ok(String::new()),
        Some(V::Str(s)) => Ok(s.clone()),
        Some(other) => Err(Fail::Bug(format!("object of type '{}' has no len()", pytype(other)))),
    }
}

/// `text`, cut to `limit` characters with a note saying so.
pub fn cut(text: &str, limit: usize) -> String {
    let n = char_len(text);
    if n <= limit {
        return text.to_string();
    }
    format!("{} [cut: {n} characters in all, the first {limit} shown]", char_slice(text, 0, limit))
}

/// The word the error texts give a status.
fn status_word(status: u16) -> &'static str {
    match status {
        400 | 415 => "bad request",
        403 | 409 | 422 => "refused",
        404 => "not found",
        413 => "too large",
        423 => "paused",
        500 => "failed",
        502 => "the tab failed",
        503 => "not set up",
        504 => "no answer in time",
        _ => "error",
    }
}

/// The error text of an error answer: the server's reason (bounded), with its other fields.
pub fn refusal(status: u16, value: &V) -> String {
    let word = status_word(status);
    if let V::Obj(items) = value {
        if let Some(V::Str(error)) = value.get("error") {
            let mut text = format!("The Dashboard answered {status} ({word}): {}", cut(error, ERROR_MAX));
            let extra: Vec<(String, V)> = items.iter().filter(|(k, _)| k != "error").cloned().collect();
            if !extra.is_empty() {
                text.push('\n');
                text.push_str(&render(&V::Obj(extra), 2 * ERROR_MAX));
            }
            return text;
        }
    }
    if let V::Str(s) = value {
        if !pytext::strip(s).is_empty() {
            return format!("The Dashboard answered {status} ({word}): {}", cut(pytext::strip(s), ERROR_MAX));
        }
    }
    format!("The Dashboard answered {status} ({word}).")
}

/// `value` with its lists cut to `max_items` and its texts to `max_str`, each cut noted.
pub fn shrink(value: &V, max_items: usize, max_str: usize, path: &str, notes: &mut Vec<String>) -> V {
    match value {
        V::Str(s) => {
            let n = char_len(s);
            if n > max_str {
                notes.push(format!(
                    "{}: {n} characters, the first {max_str} shown",
                    if path.is_empty() { "text" } else { path }
                ));
                return V::Str(char_slice(s, 0, max_str).to_string());
            }
            value.clone()
        }
        V::Arr(items) => {
            let mut items = &items[..];
            if items.len() > max_items {
                notes.push(format!(
                    "{}: {} items, the first {max_items} shown",
                    if path.is_empty() { "list" } else { path },
                    items.len()
                ));
                items = &items[..max_items];
            }
            V::Arr(
                items
                    .iter()
                    .enumerate()
                    .map(|(i, v)| shrink(v, max_items, max_str, &format!("{path}[{i}]"), notes))
                    .collect(),
            )
        }
        V::Obj(items) => V::Obj(
            items
                .iter()
                .map(|(k, v)| {
                    let p = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
                    (k.clone(), shrink(v, max_items, max_str, &p, notes))
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

/// The cutting levels of `render`: (most list items, most characters of a text).
const LEVELS: [Option<(usize, usize)>; 5] =
    [None, Some((500, 20_000)), Some((100, 4_000)), Some((30, 1_000)), Some((10, 300))];

/// `{"truncated": note, **v}` (after a dict's own `truncated`, which says what its page left out), or
/// `{"truncated": note, "value": v}`.
fn with_note(note: String, mut v: V) -> V {
    let own = v.get("truncated").and_then(V::as_str).map(|own| format!("{own}. {note}"));
    if let Some(both) = own {
        v.set("truncated", V::Str(both));
    }
    let mut out = V::Obj(vec![("truncated".into(), V::Str(note))]);
    match v {
        V::Obj(items) => {
            for (k, val) in items {
                out.set(&k, val);
            }
        }
        other => out.set("value", other),
    }
    out
}

/// `value` as JSON text (`indent=1`) of at most `limit` characters. Lists and strings are cut, more
/// and more, until it fits; what was cut is said in a `truncated` entry.
pub fn render(value: &V, limit: usize) -> String {
    let mut text = String::new();
    let mut len = 0;
    for level in LEVELS {
        let mut notes = Vec::new();
        let mut v = match level {
            None => value.clone(),
            Some((items, chars)) => shrink(value, items, chars, "", &mut notes),
        };
        if !notes.is_empty() {
            let mut shown: Vec<String> = notes.iter().take(20).cloned().collect();
            if notes.len() > 20 {
                shown.push(format!("... and {} more cut", notes.len() - 20));
            }
            let note = format!(
                "The answer was cut to stay small: {}. Ask for less (filters, offset, limit).",
                shown.join("; ")
            );
            v = with_note(note, v);
        }
        text = v.dumps_indent_n(1);
        len = char_len(&text);
        if len <= limit {
            return text;
        }
    }
    let tail =
        |shown: usize| format!("\n[truncated: the answer has {len} characters, the first {shown} shown; ask for less]");
    let shown = limit.saturating_sub(char_len(&tail(limit)));
    let whole = format!("{}{}", char_slice(&text, 0, shown), tail(shown));
    char_slice(&whole, 0, limit).to_string()
}

/// A text content item.
fn item(text: String) -> V {
    V::obj([("type", V::str("text")), ("text", V::Str(text))])
}

/// A result: `value` as JSON, then `texts` (each already bounded by its tool), within RESULT_MAX.
pub fn ok(value: &V, texts: &[String]) -> V {
    let used: usize = texts.iter().map(|t| char_len(t)).sum();
    let mut content = vec![item(render(value, RESULT_MAX.saturating_sub(used)))];
    content.extend(texts.iter().cloned().map(item));
    V::obj([("content", V::Arr(content))])
}

/// An error result; its text is bounded (it may hold a server's error text and extra fields).
pub fn failed(message: &str) -> V {
    V::obj([("content", V::Arr(vec![item(cut(message, 3 * ERROR_MAX))])), ("isError", V::Bool(true))])
}

/// One page of `rows`, cut by whole rows until it fits, so that `shown` and `next_offset` say what
/// was really sent and following `next_offset` skips no row. `extra` holds other entries; its lists
/// are kept short here, so that `render` has no reason to shorten the rows.
pub fn paged(rows: &[V], offset: usize, limit: usize, name: &str, extra: Vec<(String, V)>) -> V {
    let mut notes = Vec::new();
    let extra = shrink(&V::Obj(extra), 20, 300, "", &mut notes);
    let page = &rows[offset.min(rows.len())..offset.saturating_add(limit).min(rows.len()).max(offset.min(rows.len()))];
    let envelope = |n: usize| {
        let end = offset + n;
        let mut v = V::obj([
            ("total", V::Int(rows.len() as i128)),
            ("offset", V::Int(offset as i128)),
            ("shown", V::Int(n as i128)),
            ("next_offset", if end < rows.len() { V::Int(end as i128) } else { V::Null }),
        ]);
        let mut cuts = notes.clone();
        if n < page.len() {
            cuts.insert(0, format!("only {n} of the {} rows asked for fit; call again with offset {end}", page.len()));
        }
        if !cuts.is_empty() {
            let shown: Vec<String> = cuts.into_iter().take(20).collect();
            v.set("truncated", V::Str(format!("The answer was cut to stay small: {}", shown.join("; "))));
        }
        v.set(name, V::Arr(page[..n].to_vec()));
        if let V::Obj(items) = &extra {
            for (k, val) in items {
                v.set(k, val.clone());
            }
        }
        v
    };
    let (mut low, mut high) = (page.len().min(1), page.len());
    while low < high {
        let mid = (low + high).div_ceil(2);
        if char_len(&envelope(mid).dumps_indent_n(1)) <= RESULT_MAX {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    // A single row too large by itself has its texts cut by `render`, and still counts as one row.
    ok(&envelope(low), &[])
}

/// Err when `value` does not follow `schema` (the subset the tools use).
pub fn check(schema: &V, value: &V, path: &str) -> R<()> {
    let refuse = |msg: String| Err(Fail::Refused(msg));
    let kind = schema.get("type").and_then(V::as_str).unwrap_or("");
    match kind {
        "integer" if !matches!(value, V::Int(_)) => return refuse(format!("{path}: want a whole number")),
        "string" if !matches!(value, V::Str(_)) => return refuse(format!("{path}: want a string")),
        "object" if !matches!(value, V::Obj(_)) => return refuse(format!("{path}: want an object")),
        "array" if !matches!(value, V::Arr(_)) => return refuse(format!("{path}: want an array")),
        "boolean" if !matches!(value, V::Bool(_)) => return refuse(format!("{path}: want a boolean")),
        _ => {}
    }
    if let Some(V::Arr(choices)) = schema.get("enum") {
        if !choices.iter().any(|c| py_eq(c, value)) {
            let names: Vec<String> = choices.iter().map(V::dumps).collect();
            return refuse(format!("{path}: one of {}", names.join(", ")));
        }
    }
    let bound = |key: &str| schema.get(key).and_then(V::as_int);
    if let (Some(min), V::Int(v)) = (bound("minimum"), value) {
        if *v < min {
            return refuse(format!("{path}: at least {min}"));
        }
    }
    if let (Some(max), V::Int(v)) = (bound("maximum"), value) {
        if *v > max {
            return refuse(format!("{path}: at most {max}"));
        }
    }
    if let V::Str(s) = value {
        if (char_len(s) as i128) < bound("minLength").unwrap_or(0) {
            return refuse(format!("{path}: may not be empty"));
        }
    }
    if let V::Arr(items) = value {
        let min = bound("minItems").unwrap_or(0);
        if (items.len() as i128) < min {
            return refuse(format!("{path}: give at least {min}"));
        }
        let none = V::Obj(Vec::new());
        let item_schema = schema.get("items").unwrap_or(&none);
        for (i, item) in items.iter().enumerate() {
            check(item_schema, item, &format!("{path}[{i}]"))?;
        }
    }
    if let (V::Obj(fields), Some(V::Obj(props))) = (value, schema.get("properties")) {
        let closed = matches!(schema.get("additionalProperties"), Some(V::Bool(false)));
        for (k, _) in fields {
            if closed && !props.iter().any(|(p, _)| p == k) {
                let known: Vec<&str> = props.iter().map(|(p, _)| p.as_str()).collect();
                let known = if known.is_empty() { "none".to_string() } else { known.join(", ") };
                return refuse(format!("{path}: unknown field {} (known: {known})", pytext::repr_str(k)));
            }
        }
        for k in schema.get("required").and_then(V::as_arr).into_iter().flatten().filter_map(V::as_str) {
            if !fields.iter().any(|(f, _)| f == k) {
                return refuse(format!("{path}: {} is required", pytext::repr_str(k)));
            }
        }
        for (k, v) in fields {
            if let Some((_, sub)) = props.iter().find(|(p, _)| p == k) {
                let sub_path = if path == "arguments" { k.clone() } else { format!("{path}.{k}") };
                check(sub, v, &sub_path)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_keeps_small_answers_whole_and_cuts_big_ones() {
        let small = V::parse(r#"{"a": [1, 2], "b": "x"}"#).unwrap();
        assert_eq!(V::parse(&render(&small, RESULT_MAX)).unwrap(), small);
        let rows = (0..2000).map(|_| V::obj([("t", V::Str("y".repeat(3000)))])).collect();
        let big = render(&V::obj([("rows", V::Arr(rows))]), 20_000);
        assert!(char_len(&big) <= 20_000 && big.contains("The answer was cut"));
        let hard = render(&V::Str("z".repeat(50)), 40);
        assert!(char_len(&hard) <= 40);
    }

    #[test]
    fn a_page_whose_one_row_is_cut_says_both() {
        let big = V::obj([("papers", V::Arr((0..9000).map(|i| V::Str(format!("paper {i}"))).collect()))]);
        let page = paged(&[big, V::obj([("papers", V::Arr(vec![]))])], 0, 10, "collections", Vec::new());
        let text =
            page.get("content").and_then(V::as_arr).unwrap()[0].get("text").and_then(V::as_str).unwrap().to_string();
        assert!(char_len(&text) <= RESULT_MAX);
        let note = V::parse(&text).unwrap().get("truncated").and_then(V::as_str).unwrap().to_string();
        assert!(note.contains("only 1 of the 2 rows") && note.contains("collections[0].papers: 9000 items"), "{note}");
    }

    #[test]
    fn slices_count_characters() {
        assert_eq!(char_slice("aéb€c", 1, 4), "éb€");
        assert_eq!(char_slice("abc", 5, 9), "");
        assert_eq!(char_slice("abc", 1, 1), "");
        assert_eq!(cut("éééé", 2), "éé [cut: 4 characters in all, the first 2 shown]");
    }

    #[test]
    fn equality_is_pythons() {
        let p = |t: &str| V::parse(t).unwrap();
        assert!(py_eq(&p("2099"), &p("2099.0")) && py_eq(&p("true"), &p("1")) && !py_eq(&p("\"1\""), &p("1")));
        assert!(py_eq(&p(r#"{"a": 1, "b": 2}"#), &p(r#"{"b": 2, "a": 1}"#)));
    }
}
