//! `literarthur review extract|resolve|search`: the citation helper of the `/review-draft` skill.
//!
//! - `extract <draft.md>` prints the `[@...]` citations of a draft as JSON: `raw`, `key`, `record`,
//!   `suffix`, `line`, `sentence`. Citations inside fenced or inline code are ignored.
//! - `resolve <draft.md>` adds, for each citation, `folder`, `card` (the paper folder and the path
//!   of its card.md; null for an unknown key), `page` and `page_text` (a `PDF p. N` suffix and the
//!   `.lite.md` text of that page), `record_data` (the record: id, type, the type's text field,
//!   page, quantities `k`/`g`/`energy`, conditions, verified, note) and `errors` (malformed
//!   citation, unknown key, unknown record, missing page).
//! - `search <terms...> [--limit N]` prints `{"terms", "records", "cards"}`: candidates for a claim
//!   by case-insensitive substring match, each list ranked by the number of terms matched, then
//!   by id / key, and capped at `--limit` (default 20). A record hit has `id`, `paper`, `type`,
//!   `text`, `verified` and `matched`; a card hit `key`, `folder`, `title`, `matched` and `lines`
//!   (the card lines that hold a term, with 1-based numbers). The records are read from the
//!   papers' `records.yaml` files, the source `records.sqlite` is generated from (`check` keeps
//!   the two equal).
//!
//! The output is what `tools/base/review.py` printed (`json.dumps(indent=2, ensure_ascii=False)`),
//! byte for byte. The citation grammar is the core's (`citation_ref`).

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

use literarthur_core::citation_ref::{self, Suffix};
use literarthur_core::frontmatter::{self, Value as Fm};
use literarthur_core::pytext::{self, splitlines, strip, universal_newlines};
use literarthur_core::records::{self, Doc, Record, Scalar, Value};

const PAPERS_DIR: &str = "papers";
const TEXT_FIELDS: [&str; 4] = ["reaction", "species", "particle", "statement"];
const QUANTITY_FIELDS: [&str; 3] = ["k", "g", "energy"];
const CONDITION_FIELDS: [&str; 9] = ["dose", "dose_rate", "dpp", "pulse_length", "frequency", "o2", "ph", "temperature", "time"];

/// A JSON value, written the way Python's `json.dumps(indent=2, ensure_ascii=False)` does.
#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    /// A number, already formatted.
    Num(String),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    fn str(s: impl Into<String>) -> Json {
        Json::Str(s.into())
    }

    fn opt(s: Option<&str>) -> Json {
        s.map_or(Json::Null, Json::str)
    }

    /// The text of the document (no trailing line break).
    pub fn dump(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, 0);
        out
    }

    fn write(&self, out: &mut String, depth: usize) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Json::Num(n) => out.push_str(n),
            Json::Str(s) => write_str(out, s),
            Json::Arr(items) if items.is_empty() => out.push_str("[]"),
            Json::Obj(items) if items.is_empty() => out.push_str("{}"),
            Json::Arr(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    out.push_str(if i == 0 { "\n" } else { ",\n" });
                    out.push_str(&"  ".repeat(depth + 1));
                    item.write(out, depth + 1);
                }
                out.push('\n');
                out.push_str(&"  ".repeat(depth));
                out.push(']');
            }
            Json::Obj(items) => {
                out.push('{');
                for (i, (k, v)) in items.iter().enumerate() {
                    out.push_str(if i == 0 { "\n" } else { ",\n" });
                    out.push_str(&"  ".repeat(depth + 1));
                    write_str(out, k);
                    out.push_str(": ");
                    v.write(out, depth + 1);
                }
                out.push('\n');
                out.push_str(&"  ".repeat(depth));
                out.push('}');
            }
        }
    }
}

fn write_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Python's `repr(float)`.
fn py_float(f: f64) -> String {
    if f.is_nan() {
        return "NaN".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    let sci = format!("{:e}", f.abs());
    let (mant, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let sign = if f.is_sign_negative() { "-" } else { "" };
    if (-4..16).contains(&exp) {
        if exp >= 0 {
            let e = exp as usize;
            if digits.len() <= e + 1 {
                format!("{sign}{digits}{}.0", "0".repeat(e + 1 - digits.len()))
            } else {
                format!("{sign}{}.{}", &digits[..e + 1], &digits[e + 1..])
            }
        } else {
            format!("{sign}0.{}{digits}", "0".repeat((-exp - 1) as usize))
        }
    } else {
        let m = if digits.len() > 1 { format!("{}.{}", &digits[..1], &digits[1..]) } else { digits };
        format!("{sign}{m}e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs())
    }
}

fn scalar_json(s: &Scalar) -> Json {
    match s {
        Scalar::Int(i) => Json::Num(i.clone()),
        Scalar::Float(f) => Json::Num(py_float(*f)),
        Scalar::Text(t) => Json::str(t.as_str()),
    }
}

fn value_json(v: &Value) -> Json {
    match v {
        Value::Scalar(s) => scalar_json(s),
        Value::Map(m) => Json::Obj(m.iter().map(|(k, s)| (k.clone(), scalar_json(s))).collect()),
    }
}

fn opt_value(v: Option<&Value>) -> Json {
    v.map_or(Json::Null, value_json)
}

/// The public view of a parsed record (see the module doc).
fn record_data(rec: &Record) -> Json {
    let present = |names: &[&str]| -> Json {
        Json::Obj(names.iter().filter_map(|f| rec.get(f).map(|v| (f.to_string(), value_json(v)))).collect())
    };
    let mut data = vec![("id".to_string(), opt_value(rec.get("id"))), ("type".to_string(), opt_value(rec.get("type"))), ("page".to_string(), opt_value(rec.get("page")))];
    for f in TEXT_FIELDS {
        if let Some(v) = rec.get(f) {
            data.push((f.to_string(), value_json(v)));
        }
    }
    data.push(("quantities".into(), present(&QUANTITY_FIELDS)));
    data.push(("conditions".into(), present(&CONDITION_FIELDS)));
    data.push(("verified".into(), opt_value(rec.get("verified"))));
    if let Some(v) = rec.get("note") {
        data.push(("note".into(), value_json(v)));
    }
    Json::Obj(data)
}

/// `path` as `pathlib` writes it: no `.` parts, the platform's separator.
fn normalised(path: &Path) -> PathBuf {
    let p: PathBuf = path.components().filter(|c| !matches!(c, Component::CurDir)).collect();
    if p.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        p
    }
}

/// A text file as `Path.read_text()` reads it: UTF-8, line breaks as `\n`.
fn read_text(path: &Path) -> Option<String> {
    std::fs::read(path).ok().map(|b| universal_newlines(&String::from_utf8_lossy(&b)))
}

/// The folder names of the papers of the base at `root` (those with a card.md), sorted.
fn card_folders(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(root.join(PAPERS_DIR))
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| e.path().join("card.md").is_file())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

fn fm_text(v: Option<&Fm>) -> Option<&str> {
    match v {
        Some(Fm::Text(t)) => Some(t),
        _ => None,
    }
}

/// `{card key: paper folder name}` of the base at `root`; a key given twice keeps the last folder.
fn cards_by_key(root: &Path) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for folder in card_folders(root) {
        let Some(text) = read_text(&root.join(PAPERS_DIR).join(&folder).join("card.md")) else { continue };
        let (fm, _) = frontmatter::parse(&text);
        if let Some(key) = fm_text(fm.get("key")).filter(|k| !k.is_empty()) {
            out.insert(key.to_string(), folder);
        }
    }
    out
}

fn load_doc(root: &Path, folder: &str) -> Doc {
    let path = root.join(PAPERS_DIR).join(folder).join("records.yaml");
    match std::fs::read(&path) {
        Ok(b) => records::parse(&String::from_utf8_lossy(&b)).0,
        Err(_) => Doc::default(),
    }
}

/// The citations of a draft, as JSON entries (`extract`).
fn extract_entries(text: &str) -> Vec<Vec<(String, Json)>> {
    citation_ref::extract(text)
        .into_iter()
        .map(|f| {
            let c = f.parsed.as_ref();
            vec![
                ("raw".to_string(), Json::str(f.raw.as_str())),
                ("key".into(), Json::opt(c.map(|c| c.key.as_str()))),
                ("record".into(), Json::opt(c.and_then(|c| c.record.as_deref()))),
                ("suffix".into(), Json::opt(c.and_then(|c| c.suffix()))),
                ("line".into(), Json::Num(f.line.to_string())),
                ("sentence".into(), Json::str(f.sentence)),
            ]
        })
        .collect()
}

/// `extract`: the citations of a draft.
pub fn extract(text: &str) -> Json {
    Json::Arr(extract_entries(&universal_newlines(text)).into_iter().map(Json::Obj).collect())
}

/// `resolve`: the citations of a draft with their sources in the base at `root`.
pub fn resolve(text: &str, root: &Path) -> Json {
    let text = universal_newlines(text);
    let cards = cards_by_key(root);
    let mut loaded: HashMap<String, Doc> = HashMap::new();
    let mut out = Vec::new();
    for (found, mut entry) in citation_ref::extract(&text).into_iter().zip(extract_entries(&text)) {
        let mut errors: Vec<String> = Vec::new();
        let (mut folder, mut card, mut page, mut page_text, mut record) = (Json::Null, Json::Null, Json::Null, Json::Null, Json::Null);
        match &found.parsed {
            None => errors.push(format!("malformed citation '{}'", found.raw)),
            Some(c) => match cards.get(&c.key) {
                None => errors.push(format!("unknown key '{}'", c.key)),
                Some(name) => {
                    folder = Json::str(name.as_str());
                    let dir = root.join(PAPERS_DIR).join(name);
                    card = Json::str(normalised(&dir.join("card.md")).display().to_string());
                    if let Some(rec) = &c.record {
                        let doc = loaded.entry(c.key.clone()).or_insert_with(|| load_doc(root, name));
                        match doc.find(&format!("{}#{rec}", c.key)) {
                            None => errors.push(format!("unknown record {}#{rec}", c.key)),
                            Some(r) => record = record_data(r),
                        }
                    } else if let Some(Suffix::Pdf { page: n }) = c.suffix().filter(|s| !s.is_empty()).map(citation_ref::classify) {
                        page = Json::Num(n.to_string());
                        let lite_name = format!("{name}.lite.md");
                        let lite = dir.join(&lite_name);
                        let body = if lite.is_file() { read_text(&lite).and_then(|t| citation_ref::page_text(&t, n)) } else { None };
                        match body {
                            Some(t) => page_text = Json::Str(t),
                            None => errors.push(format!("missing page: no '<!-- page {n} -->' marker in {lite_name}")),
                        }
                    }
                }
            },
        }
        entry.push(("folder".into(), folder));
        entry.push(("card".into(), card));
        entry.push(("page".into(), page));
        entry.push(("page_text".into(), page_text));
        entry.push(("record_data".into(), record));
        entry.push(("errors".into(), Json::Arr(errors.into_iter().map(Json::Str).collect())));
        out.push(Json::Obj(entry));
    }
    Json::Arr(out)
}

/// How many of the `terms` the lower-cased `text` holds (a repeated term counts each time).
fn matched(terms: &[String], text: &str) -> usize {
    let low = text.to_lowercase();
    terms.iter().filter(|t| low.contains(t.as_str())).count()
}

struct RecordHit {
    id: String,
    paper: String,
    kind: String,
    text: String,
    verified: bool,
    matched: usize,
}

/// `<Key>#<type>-<N>`: the type of an ID.
fn id_type(id: &str) -> Option<&str> {
    let (key, rest) = id.split_once('#')?;
    if key.is_empty() || key.contains(pytext::is_space) {
        return None;
    }
    let (kind, num) = rest.rsplit_once('-')?;
    let ok_kind = !kind.is_empty() && kind.bytes().all(|b| b.is_ascii_lowercase());
    let ok_num = !num.starts_with('0') && !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit());
    (ok_kind && ok_num).then_some(kind)
}

fn search_records(terms: &[String], root: &Path) -> Vec<RecordHit> {
    let mut out = Vec::new();
    let mut papers: Vec<(String, String)> = cards_by_key(root).into_iter().collect();
    papers.sort();
    for (key, folder) in papers {
        let path = root.join(PAPERS_DIR).join(&folder).join("records.yaml");
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let (doc, errors) = records::parse(&String::from_utf8_lossy(&bytes));
        if !errors.is_empty() {
            continue;
        }
        for rec in doc.records() {
            let Some(id) = rec.id() else { continue };
            let Some(kind) = id_type(id) else { continue };
            let text = TEXT_FIELDS.iter().filter_map(|f| rec.text(f)).find(|t| !t.is_empty()).unwrap_or("");
            let note = rec.text("note").unwrap_or("");
            let m = matched(terms, &format!("{id} {text} {note}"));
            if m > 0 {
                let verified = rec.get("verified").and_then(|v| v.entry("date")).is_some();
                out.push(RecordHit { id: id.to_string(), paper: key.clone(), kind: kind.to_string(), text: text.to_string(), verified, matched: m });
            }
        }
    }
    out
}

struct CardHit {
    key: Option<String>,
    folder: String,
    title: Json,
    matched: usize,
    lines: Vec<(usize, String)>,
}

fn search_cards(terms: &[String], root: &Path) -> Vec<CardHit> {
    let mut out = Vec::new();
    for folder in card_folders(root) {
        let Some(text) = read_text(&root.join(PAPERS_DIR).join(&folder).join("card.md")) else { continue };
        let m = matched(terms, &text);
        if m == 0 {
            continue;
        }
        let (fm, _) = frontmatter::parse(&text);
        let title = match fm.get("title") {
            Some(Fm::Text(t)) => Json::str(t.as_str()),
            Some(Fm::List(l)) => Json::Arr(l.iter().map(|s| Json::str(s.as_str())).collect()),
            None => Json::Null,
        };
        let lines = splitlines(&text)
            .into_iter()
            .enumerate()
            .filter(|(_, ln)| matched(terms, ln) > 0)
            .map(|(i, ln)| (i + 1, strip(ln).to_string()))
            .collect();
        out.push(CardHit { key: fm_text(fm.get("key")).map(String::from), folder, title, matched: m, lines });
    }
    out
}

/// `search`: candidate records and cards for `terms`, ranked by terms matched, capped at `limit`.
pub fn search(terms: &[String], root: &Path, limit: usize) -> Json {
    let terms: Vec<String> = terms.iter().map(|t| t.to_lowercase()).collect();
    let mut recs = search_records(&terms, root);
    recs.sort_by(|a, b| b.matched.cmp(&a.matched).then_with(|| a.id.cmp(&b.id)));
    let mut cards = search_cards(&terms, root);
    cards.sort_by(|a, b| b.matched.cmp(&a.matched).then_with(|| a.key.as_deref().unwrap_or("").cmp(b.key.as_deref().unwrap_or(""))));
    let records = recs
        .into_iter()
        .take(limit)
        .map(|r| {
            Json::Obj(vec![
                ("id".into(), Json::Str(r.id)),
                ("paper".into(), Json::Str(r.paper)),
                ("type".into(), Json::Str(r.kind)),
                ("text".into(), Json::Str(r.text)),
                ("verified".into(), Json::Bool(r.verified)),
                ("matched".into(), Json::Num(r.matched.to_string())),
            ])
        })
        .collect();
    let cards = cards
        .into_iter()
        .take(limit)
        .map(|c| {
            let lines = c
                .lines
                .into_iter()
                .map(|(n, t)| Json::Obj(vec![("line".into(), Json::Num(n.to_string())), ("text".into(), Json::Str(t))]))
                .collect();
            Json::Obj(vec![
                ("key".into(), c.key.map_or(Json::Null, Json::Str)),
                ("folder".into(), Json::Str(c.folder)),
                ("title".into(), c.title),
                ("matched".into(), Json::Num(c.matched.to_string())),
                ("lines".into(), Json::Arr(lines)),
            ])
        })
        .collect();
    Json::Obj(vec![
        ("terms".into(), Json::Arr(terms.into_iter().map(Json::Str).collect())),
        ("records".into(), Json::Arr(records)),
        ("cards".into(), Json::Arr(cards)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_print_like_python() {
        for (f, want) in [
            (1.5, "1.5"),
            (7.0, "7.0"),
            (1.9e10, "19000000000.0"),
            (0.0, "0.0"),
            (-0.5, "-0.5"),
            (1e16, "1e+16"),
            (1.5e16, "1.5e+16"),
            (123456789012345680.0, "1.2345678901234568e+17"),
            (1e-4, "0.0001"),
            (1.5e-5, "1.5e-05"),
            (0.00123, "0.00123"),
            (1e15, "1000000000000000.0"),
            (1234.5678, "1234.5678"),
            (2.7, "2.7"),
        ] {
            assert_eq!(py_float(f), want, "{f}");
        }
    }

    #[test]
    fn json_layout_is_pythons() {
        let j = Json::Obj(vec![
            ("a".into(), Json::Arr(vec![])),
            ("b".into(), Json::Obj(vec![])),
            ("c".into(), Json::Arr(vec![Json::Num("1".into()), Json::Str("x\"é\u{1}\t".into()), Json::Null, Json::Bool(true)])),
        ]);
        assert_eq!(j.dump(), "{\n  \"a\": [],\n  \"b\": {},\n  \"c\": [\n    1,\n    \"x\\\"é\\u0001\\t\",\n    null,\n    true\n  ]\n}");
    }
}
