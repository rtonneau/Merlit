//! A paper's `figures.yaml`, the Figure list (ADR 0015): the OCR images an agent tagged as
//! digitisable plots, and one `digitised` block per Digitisation of each. This module is the spec:
//! the strict YAML subset ([`parse`]), the schema checks ([`validate`]), the canonical writer
//! ([`dump`]) and the checks against the paper's files ([`file_errors`]). It is pure: it reads
//! files only through a [`FileSource`]; the commands that write the file live in the CLI.
//!
//! Layout of a file (comments with `#`, blank lines are free):
//!
//! ```yaml
//! schema_version: 1
//! screened: 2026-12-10                      # optional: the date the paper's figures were screened
//! retired: ["Gao_2020#gvalue-4"]            # optional: record IDs a re-import removed
//! figures:
//!   - id: img-3.jpeg                        # the OCR image, assets/img-3.jpeg
//!     source: main                          # optional: main (default) | si
//!     page: 5                               # PDF page index, as in <!-- page N -->
//!     name: "Fig. 3"
//!     kind: line                            # line | scatter | bar | other
//!     panels: ["a", "b"]                    # optional: short labels
//!     hint: gvalue                          # gvalue | rate | beam | amount | none
//!     digitised:                            # optional: one block per Digitisation
//!       - panel: "a"                        # optional: one of panels
//!         export: "fig-3a.json"             # the WPD export, in digitised/ (.json or .csv)
//!         overlay: "fig-3a.overlay.png"
//!         figure_json: "fig-3a.figure.json"
//!         image: "fig-3a.png"
//!         method: auto                      # auto | manual
//!         by: "claude"
//!         tool: "digiplot 1.0.0"
//!         date: 2026-12-10
//!         x: {quantity: "dose", unit: "Gy"}
//!         y: {quantity: "g", unit: "molecules/100 eV"}
//!         conditions:                       # optional: records.yaml conditions, each a quantity
//!           o2: {value: 21, unit: "%"}
//!         note: "read-off about 2 %"        # optional
//!         records: ["Gao_2020#gvalue-1"]    # the records the block produced (may be [])
//!         verified: {date: 2026-12-11}      # optional: a human compared the overlay with the page
//! ```
//!
//! # The YAML subset
//!
//! The scalars are those of [`crate::records`] (a number, a plain, 'single-quoted' or
//! "double-quoted" string; write backslashes and LaTeX in single quotes). The structure is
//! indentation: `key: value` lines, a `key:` line followed by a deeper block map
//! (`conditions`) or by `- ` items (`figures`, `digitised`; each item a map whose keys share the
//! column of the first one), a one-level flow map `{a: 1, b: "t"}` (`x`, `y`, a quantity,
//! `verified`) and a flow list of scalars `["a", "b"]` or `[]` (`retired`, `panels`, `records`).
//! Block maps nest at most as the layout above shows; anchors, multi-line strings and tabs are
//! errors with their line number.
//!
//! # Schema v1
//!
//! Top level: `schema_version: 1` (required), `figures:` (required, a list or `[]`), `screened:`
//! (optional date `YYYY-MM-DD`), `retired:` (optional list of record IDs). No other key.
//!
//! `retired` holds the IDs of records a re-import removed, so their numbers are never reused (an
//! ID is never reused: see [`crate::records`]). An ID is `<Key>#<type>-<N>` as in records.yaml and
//! may not also be listed by a block.
//!
//! A figure: `id` (required, `img-N.jpeg`, the OCR image id; the supplement's images are
//! `si-img-N.jpeg`, as `assets/` names them; unique in the file), `source` (`main` default or `si`:
//! which text `page` belongs to), `page` (required, integer >= 1), `name` (required, non-empty),
//! `kind` (required), `panels` (optional, non-empty texts, no duplicate), `hint` (required: the
//! record type the y axis could feed, or `none`) and `digitised` (optional list of blocks).
//!
//! A block: `export`, `overlay`, `figure_json` and `image` (required, file names without
//! directory part, in the paper's `digitised/` folder; `export` ends in `.json` or `.csv`),
//! `method`, `by`, `tool` (non-empty), `date` (required), `x` and `y` (`{quantity, unit}`: the
//! quantity is non-empty text, the unit text, "" for a ratio), `records` (required list of record
//! IDs, none listed twice in the file), and optional `panel` (must be one of the figure's
//! `panels`), `conditions` (keys among the conditions of records.yaml, each a quantity
//! `{value, unit}`), `note` (non-empty text) and `verified` (`{date: YYYY-MM-DD}`).
//!
//! The base check ([`file_errors`]) also needs the image under `assets/`, the `page` among the
//! page markers of the paper's text, the four files of each block under `digitised/`, and every
//! listed record in records.yaml with a `figure.file` equal to the block's `export`. A digitised
//! record that no block lists (a legacy import) stays valid.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::OnceLock;

use regex::Regex;

use crate::digitise::DIGITISED_DIR;
use crate::pytext::{head, lstrip, rstrip, splitlines, strip};
use crate::records::{self, plain_get, PlainDoc, Scalar, Value, CONDITIONS, SOURCES, TYPES};
use crate::source::FileSource;

/// The schema version this module reads and writes.
pub const SCHEMA_VERSION: i64 = 1;
/// A paper's Figure list, next to its card.md.
pub const FIGURES_NAME: &str = "figures.yaml";
pub const KINDS: [&str; 4] = ["line", "scatter", "bar", "other"];
pub const HINTS: [&str; 5] = ["gvalue", "rate", "beam", "amount", "none"];
pub const METHODS: [&str; 2] = ["auto", "manual"];

const TOP_KEYS: [&str; 4] = ["schema_version", "screened", "retired", "figures"];
const FIGURE_KEYS: [&str; 8] = ["id", "source", "page", "name", "kind", "panels", "hint", "digitised"];
const BLOCK_KEYS: [&str; 15] = [
    "panel",
    "export",
    "overlay",
    "figure_json",
    "image",
    "method",
    "by",
    "tool",
    "date",
    "x",
    "y",
    "conditions",
    "note",
    "records",
    "verified",
];

// ---- the model ----

/// A quantity `{value, unit}` of a condition.
#[derive(Debug, Clone, PartialEq)]
pub struct Quantity {
    pub value: Scalar,
    pub unit: String,
}

/// What an axis measures: `{quantity, unit}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Axis {
    pub quantity: String,
    pub unit: String,
}

/// One Digitisation of a figure (a `digitised` block).
#[derive(Debug, Clone, PartialEq)]
pub struct Digitisation {
    pub panel: Option<String>,
    pub export: String,
    pub overlay: String,
    pub figure_json: String,
    pub image: String,
    /// `auto` or `manual`.
    pub method: String,
    pub by: String,
    pub tool: String,
    pub date: String,
    pub x: Axis,
    pub y: Axis,
    /// The conditions, in the order of [`CONDITIONS`] when written.
    pub conditions: Vec<(String, Quantity)>,
    pub note: Option<String>,
    pub records: Vec<String>,
    pub verified: Option<String>,
}

/// One digitisable figure.
#[derive(Debug, Clone, PartialEq)]
pub struct Figure {
    /// The OCR image id (`img-3.jpeg`, `si-img-3.jpeg`).
    pub id: String,
    /// `main` or `si`.
    pub source: String,
    pub page: i64,
    pub name: String,
    /// One of [`KINDS`].
    pub kind: String,
    pub panels: Vec<String>,
    /// One of [`HINTS`].
    pub hint: String,
    pub digitised: Vec<Digitisation>,
}

/// A valid Figure list.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FigureList {
    pub screened: Option<String>,
    pub retired: Vec<String>,
    pub figures: Vec<Figure>,
}

// ---- the parsed tree ----

/// A value of the tree.
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    /// A scalar or a one-level flow map.
    Value(Value),
    /// A flow list of scalars.
    List(Vec<Scalar>),
    /// A block map.
    Map(Map),
    /// A block list of maps (`- ` items).
    Seq(Vec<Map>),
}

/// A block map: its fields in file order, each with its line.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Map {
    pub line: usize,
    fields: Vec<(String, Node, usize)>,
}

impl Map {
    pub fn get(&self, key: &str) -> Option<&Node> {
        self.fields.iter().find(|(k, _, _)| k == key).map(|(_, n, _)| n)
    }

    /// The line of a field (the map's own line when it is absent).
    pub fn line_of(&self, key: &str) -> usize {
        self.fields.iter().find(|(k, _, _)| k == key).map_or(self.line, |(_, _, l)| *l)
    }
}

/// A parsed `figures.yaml`: syntax only, see [`validate`] for the schema.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Doc {
    pub top: Map,
}

struct Tok<'a> {
    line: usize,
    indent: usize,
    dash: bool,
    /// For a `- ` item, the column of the text after the dash.
    col: usize,
    body: &'a str,
}

struct Parser<'a> {
    toks: Vec<Tok<'a>>,
    pos: usize,
    errors: Vec<String>,
}

/// A flow list `[a, "b"]` of scalars (a trailing comment is allowed).
fn flow_list(text: &str) -> Result<Vec<Scalar>, String> {
    let c: Vec<char> = text.chars().collect();
    let mut items = Vec::new();
    let mut i = 1;
    loop {
        i = records::skip_spaces(&c, i);
        if c.get(i) == Some(&']') && items.is_empty() {
            i += 1;
            break;
        }
        if matches!(c.get(i), Some('"' | '\'')) {
            let (s, end) = records::quoted(&c, i)?;
            items.push(Scalar::Text(s));
            i = end;
        } else {
            let mut j = i;
            while j < c.len() && c[j] != ',' && c[j] != ']' {
                j += 1;
            }
            if j >= c.len() {
                return Err("flow list not closed with ']'".into());
            }
            let item: String = c[i..j].iter().collect();
            items.push(records::plain(&item)?);
            i = j;
        }
        i = records::skip_spaces(&c, i);
        match c.get(i) {
            Some(',') => i += 1,
            Some(']') => {
                i += 1;
                break;
            }
            None => return Err("flow list not closed with ']'".into()),
            Some(_) => return Err("expected ',' or ']' in the flow list".into()),
        }
    }
    let rest: String = c[i..].iter().collect();
    let rest = strip(&rest);
    if !rest.is_empty() && !rest.starts_with('#') {
        return Err("trailing text after the flow list".into());
    }
    Ok(items)
}

impl<'a> Parser<'a> {
    fn new(text: &'a str, errors: &mut Vec<String>) -> Parser<'a> {
        let mut toks = Vec::new();
        for (idx, raw) in splitlines(text).into_iter().enumerate() {
            let line = idx + 1;
            let indent = raw.len() - lstrip(raw).len();
            if raw[..indent].contains('\t') {
                errors.push(format!("line {line}: tab in the indentation"));
                continue;
            }
            let raw = rstrip(raw);
            let body = lstrip(raw);
            if body.is_empty() || body.starts_with('#') {
                continue;
            }
            if body.starts_with("- ") || body == "-" {
                let rest = lstrip(&body[1..]);
                if rest.is_empty() {
                    errors.push(format!("line {line}: empty '- ' item (write '- <key>: <value>')"));
                    continue;
                }
                toks.push(Tok { line, indent, dash: true, col: indent + body.len() - rest.len(), body: rest });
            } else {
                toks.push(Tok { line, indent, dash: false, col: indent, body });
            }
        }
        Parser { toks, pos: 0, errors: Vec::new() }
    }

    /// Skip the tokens nested deeper than `indent`.
    fn skip_deeper(&mut self, indent: usize) {
        while self.toks.get(self.pos).is_some_and(|t| t.indent > indent) {
            self.pos += 1;
        }
    }

    /// The block map whose keys sit at `indent`.
    fn map(&mut self, indent: usize) -> Map {
        let mut m = Map { line: self.toks.get(self.pos).map_or(1, |t| t.line), fields: Vec::new() };
        while let Some(t) = self.toks.get(self.pos) {
            let (line, tindent, dash, body) = (t.line, t.indent, t.dash, t.body);
            if tindent < indent {
                break;
            }
            self.pos += 1;
            if tindent > indent || dash {
                let what = if dash { "'- ' item" } else { "indentation" };
                self.errors.push(format!("line {line}: unexpected {what}"));
                self.skip_deeper(indent);
                continue;
            }
            let Some((key, value)) = records::key_value(body) else {
                self.errors.push(format!("line {line}: expected '<key>: <value>', got '{}'", head(body, 40)));
                self.skip_deeper(indent);
                continue;
            };
            if m.get(key).is_some() {
                self.errors.push(format!("line {line}: '{key}' given twice"));
                self.skip_deeper(indent);
                continue;
            }
            let node = if value.is_empty() || value.starts_with('#') {
                match self.toks.get(self.pos).map(|n| (n.indent, n.dash)) {
                    Some((deeper, true)) if deeper > indent => Node::Seq(self.seq(deeper)),
                    Some((deeper, false)) if deeper > indent => Node::Map(self.map(deeper)),
                    _ => {
                        self.errors.push(format!("line {line}: {key}: missing value"));
                        continue;
                    }
                }
            } else {
                let parsed = if value.starts_with('[') {
                    flow_list(value).map(Node::List)
                } else {
                    records::scalar(value).map(Node::Value)
                };
                match parsed {
                    Ok(n) => n,
                    Err(e) => {
                        self.errors.push(format!("line {line}: {key}: {e}"));
                        continue;
                    }
                }
            };
            m.fields.push((key.to_string(), node, line));
        }
        m
    }

    /// The `- ` items at `indent`, each a map.
    fn seq(&mut self, indent: usize) -> Vec<Map> {
        let mut items = Vec::new();
        while let Some(t) = self.toks.get(self.pos) {
            if t.indent != indent || !t.dash {
                break;
            }
            let col = t.col;
            let t = &mut self.toks[self.pos];
            t.indent = col;
            t.dash = false;
            items.push(self.map(col));
        }
        items
    }
}

/// Parse a `figures.yaml` text: the tree and its `line N: ...` errors (syntax only).
pub fn parse(text: &str) -> (Doc, Vec<String>) {
    let mut errors = Vec::new();
    let mut parser = Parser::new(text, &mut errors);
    let top = parser.map(0);
    errors.extend(parser.errors);
    errors.sort_by_key(|e| {
        e.strip_prefix("line ").and_then(|r| r.split(':').next()).and_then(|n| n.parse::<usize>().ok()).unwrap_or(0)
    });
    (Doc { top }, errors)
}

// ---- the schema checks ----

fn bad(errors: &mut Vec<String>, line: usize, message: impl AsRef<str>) {
    errors.push(format!("line {line}: {}", message.as_ref()));
}

fn text_of(node: &Node) -> Option<&str> {
    match node {
        Node::Value(Value::Scalar(Scalar::Text(t))) => Some(t),
        _ => None,
    }
}

fn unknown_keys(m: &Map, allowed: &[&str], errors: &mut Vec<String>) {
    for (k, _, line) in &m.fields {
        if !allowed.contains(&k.as_str()) {
            let mut want = allowed.to_vec();
            want.sort_unstable();
            bad(errors, *line, format!("unknown key '{k}' (want {})", want.join(", ")));
        }
    }
}

/// A non-empty text field; `None` (with an error when `required`) when it is absent or wrong.
fn text_field(m: &Map, key: &str, required: bool, errors: &mut Vec<String>) -> Option<String> {
    match m.get(key) {
        None => {
            if required {
                bad(errors, m.line, format!("missing '{key}'"));
            }
            None
        }
        Some(n) => match text_of(n).filter(|t| !strip(t).is_empty()) {
            Some(t) => Some(t.to_string()),
            None => {
                bad(errors, m.line_of(key), format!("{key} must be non-empty text"));
                None
            }
        },
    }
}

/// A field that names one of `allowed`; `default` stands in when it is absent and not required.
fn enum_field(m: &Map, key: &str, allowed: &[&str], default: Option<&str>, errors: &mut Vec<String>) -> String {
    match m.get(key) {
        None => {
            if default.is_none() {
                bad(errors, m.line, format!("missing '{key}' (want {})", allowed.join(", ")));
            }
            default.unwrap_or_default().to_string()
        }
        Some(n) => match text_of(n).filter(|t| allowed.contains(t)) {
            Some(t) => t.to_string(),
            None => {
                bad(errors, m.line_of(key), format!("bad {key} (want {})", allowed.join(", ")));
                String::new()
            }
        },
    }
}

/// A file name of `digitised/`: no directory part, not hidden, ending in one of `exts` (any when empty).
fn file_field(m: &Map, key: &str, exts: &[&str], errors: &mut Vec<String>) -> String {
    let Some(f) = text_field(m, key, true, errors) else { return String::new() };
    if f.starts_with('.') || f.contains(['/', '\\']) || (!exts.is_empty() && !exts.iter().any(|e| f.ends_with(e))) {
        let want = if exts.is_empty() { String::new() } else { format!(", ending in {}", exts.join(" or ")) };
        bad(errors, m.line_of(key), format!("{key} must be a file name of {DIGITISED_DIR}/ (no directory part{want})"));
        return String::new();
    }
    f
}

fn date_field(m: &Map, key: &str, required: bool, errors: &mut Vec<String>) -> Option<String> {
    match m.get(key) {
        None => {
            if required {
                bad(errors, m.line, format!("missing '{key}'"));
            }
            None
        }
        Some(n) => match text_of(n).filter(|d| records::real_date(d)) {
            Some(d) => Some(d.to_string()),
            None => {
                bad(errors, m.line_of(key), format!("{key} must be a real date written YYYY-MM-DD"));
                None
            }
        },
    }
}

/// A flow list of texts (`retired`, `panels`, `records`); an absent optional list is empty.
fn text_list(m: &Map, key: &str, required: bool, errors: &mut Vec<String>) -> Vec<(String, usize)> {
    let line = m.line_of(key);
    match m.get(key) {
        None => {
            if required {
                bad(errors, m.line, format!("missing '{key}' (write {key}: [] for none)"));
            }
            Vec::new()
        }
        Some(Node::List(items)) => {
            let mut out = Vec::new();
            for s in items {
                match s {
                    Scalar::Text(t) if !strip(t).is_empty() => out.push((t.clone(), line)),
                    _ => bad(errors, line, format!("{key} must hold non-empty texts (quote them)")),
                }
            }
            out
        }
        Some(_) => {
            bad(errors, line, format!("{key} must be a list [\"a\", \"b\"]"));
            Vec::new()
        }
    }
}

/// A record ID of the paper (`<Key>#<type>-<N>`), as records.yaml writes it.
fn record_id(id: &str, line: usize, key: Option<&str>, errors: &mut Vec<String>) {
    match records::split_id(id) {
        None => bad(
            errors,
            line,
            format!("bad record id '{id}' (want <Key>#<type>-<N>, N a positive integer without leading zeros)"),
        ),
        Some((id_key, id_type, _)) => {
            if let Some(k) = key.filter(|k| *k != id_key) {
                bad(errors, line, format!("record id '{id}' does not start with the card key '{k}'"));
            }
            if !TYPES.contains(&id_type) {
                bad(errors, line, format!("record id '{id}' has an unknown type '{id_type}'"));
            }
        }
    }
}

fn axis(m: &Map, key: &str, errors: &mut Vec<String>) -> Axis {
    let none = Axis { quantity: String::new(), unit: String::new() };
    let Some(n) = m.get(key) else {
        bad(errors, m.line, format!("missing '{key}' (want {{quantity: \"dose\", unit: \"Gy\"}})"));
        return none;
    };
    let line = m.line_of(key);
    let v = match n {
        Node::Value(v @ Value::Map(_)) => v,
        _ => {
            bad(errors, line, format!("{key} must be {{quantity: <text>, unit: <text>}}"));
            return none;
        }
    };
    let Value::Map(entries) = v else { return none };
    if let Some((k, _)) = entries.iter().find(|(k, _)| k != "quantity" && k != "unit") {
        bad(errors, line, format!("{key}: unknown key '{k}' (want quantity, unit)"));
        return none;
    }
    match (v.entry("quantity"), v.entry("unit")) {
        (Some(Scalar::Text(q)), Some(Scalar::Text(u))) if !strip(q).is_empty() => {
            Axis { quantity: q.clone(), unit: u.clone() }
        }
        _ => {
            bad(errors, line, format!("{key} needs a non-empty text quantity and a text unit (\"\" for a ratio)"));
            none
        }
    }
}

fn conditions(m: &Map, errors: &mut Vec<String>) -> Vec<(String, Quantity)> {
    let line = m.line_of("conditions");
    let c = match m.get("conditions") {
        None => return Vec::new(),
        Some(Node::Map(c)) => c,
        Some(_) => {
            bad(errors, line, "conditions must be a block of '<condition>: {value: <number>, unit: <text>}' lines");
            return Vec::new();
        }
    };
    unknown_keys(c, &CONDITIONS, errors);
    let mut out = Vec::new();
    for name in CONDITIONS {
        let Some(n) = c.get(name) else { continue };
        let line = c.line_of(name);
        match n {
            Node::Value(v) => match records::quantity_error(v) {
                Some(message) => bad(errors, line, format!("{name}: {message}")),
                None => {
                    if let (Some(value), Some(Scalar::Text(unit))) = (v.entry("value"), v.entry("unit")) {
                        out.push((name.to_string(), Quantity { value: value.clone(), unit: unit.clone() }));
                    }
                }
            },
            _ => bad(errors, line, format!("{name}: must be a quantity {{value: <number>, unit: <text>}}")),
        }
    }
    out
}

fn verified(m: &Map, errors: &mut Vec<String>) -> Option<String> {
    let n = m.get("verified")?;
    let line = m.line_of("verified");
    match n {
        Node::Value(v @ Value::Map(entries)) if entries.len() == 1 && v.entry("date").is_some() => {
            match v.entry("date") {
                Some(Scalar::Text(d)) if records::real_date(d) => Some(d.clone()),
                _ => {
                    bad(errors, line, "verified date must be a real date written YYYY-MM-DD");
                    None
                }
            }
        }
        _ => {
            bad(errors, line, "verified must be {date: YYYY-MM-DD}");
            None
        }
    }
}

fn block(
    m: &Map,
    panels: &[String],
    key: Option<&str>,
    listed: &mut HashMap<String, usize>,
    errors: &mut Vec<String>,
) -> Digitisation {
    unknown_keys(m, &BLOCK_KEYS, errors);
    let panel = text_field(m, "panel", false, errors);
    if let Some(p) = panel.as_ref().filter(|p| !panels.contains(p)) {
        bad(errors, m.line_of("panel"), format!("panel '{p}' is not in the figure's panels"));
    }
    let export = file_field(m, "export", &[".json", ".csv"], errors);
    let overlay = file_field(m, "overlay", &[], errors);
    let figure_json = file_field(m, "figure_json", &[], errors);
    let image = file_field(m, "image", &[], errors);
    let method = enum_field(m, "method", &METHODS, None, errors);
    let by = text_field(m, "by", true, errors).unwrap_or_default();
    let tool = text_field(m, "tool", true, errors).unwrap_or_default();
    let date = date_field(m, "date", true, errors).unwrap_or_default();
    let (x, y) = (axis(m, "x", errors), axis(m, "y", errors));
    let conditions = conditions(m, errors);
    let note = text_field(m, "note", false, errors);
    let mut records = Vec::new();
    for (id, line) in text_list(m, "records", true, errors) {
        record_id(&id, line, key, errors);
        if let Some(first) = listed.get(&id) {
            bad(errors, line, format!("record '{id}' is listed twice (first on line {first})"));
        } else {
            listed.insert(id.clone(), line);
        }
        records.push(id);
    }
    let verified = verified(m, errors);
    Digitisation {
        panel,
        export,
        overlay,
        figure_json,
        image,
        method,
        by,
        tool,
        date,
        x,
        y,
        conditions,
        note,
        records,
        verified,
    }
}

fn image_id_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(si-)?img-\d+\.[a-z]+\z").expect("a valid regex"))
}

fn figure(
    m: &Map,
    key: Option<&str>,
    ids: &mut HashMap<String, usize>,
    listed: &mut HashMap<String, usize>,
    errors: &mut Vec<String>,
) -> Figure {
    unknown_keys(m, &FIGURE_KEYS, errors);
    let id = text_field(m, "id", true, errors).unwrap_or_default();
    if !id.is_empty() {
        if !image_id_re().is_match(&id) {
            bad(
                errors,
                m.line_of("id"),
                format!("bad id '{id}' (want the OCR image id: img-N.jpeg, si-img-N.jpeg for the supplement)"),
            );
        }
        match ids.get(&id) {
            Some(first) => bad(errors, m.line_of("id"), format!("duplicate id '{id}' (first on line {first})")),
            None => {
                ids.insert(id.clone(), m.line_of("id"));
            }
        }
    }
    let source = enum_field(m, "source", &SOURCES, Some("main"), errors);
    let page = match m.get("page") {
        None => {
            bad(errors, m.line, "missing 'page' (the PDF page index of the figure)");
            0
        }
        Some(Node::Value(Value::Scalar(Scalar::Int(d)))) if !d.starts_with('-') && d != "0" => {
            d.parse().unwrap_or_else(|_| {
                bad(errors, m.line_of("page"), "page is too large");
                0
            })
        }
        Some(_) => {
            bad(errors, m.line_of("page"), "page must be a PDF page index, an integer >= 1");
            0
        }
    };
    let name = text_field(m, "name", true, errors).unwrap_or_default();
    let kind = enum_field(m, "kind", &KINDS, None, errors);
    let mut panels = Vec::new();
    for (p, line) in text_list(m, "panels", false, errors) {
        if panels.contains(&p) {
            bad(errors, line, format!("panel '{p}' is listed twice"));
        }
        panels.push(p);
    }
    let hint = enum_field(m, "hint", &HINTS, None, errors);
    let digitised = match m.get("digitised") {
        None => Vec::new(),
        Some(Node::Seq(blocks)) => blocks.iter().map(|b| block(b, &panels, key, listed, errors)).collect(),
        Some(_) => {
            bad(errors, m.line_of("digitised"), "digitised must be a list of '- ' blocks");
            Vec::new()
        }
    };
    Figure { id, source, page, name, kind, panels, hint, digitised }
}

/// The schema errors of a parsed `figures.yaml` (see [`parse`]), each `line N: ...`, or the valid
/// list. `key` is the paper's card key (record IDs must start with it; None skips that check).
pub fn validate(doc: &Doc, key: Option<&str>) -> Result<FigureList, Vec<String>> {
    let top = &doc.top;
    let mut errors = Vec::new();
    unknown_keys(top, &TOP_KEYS, &mut errors);
    match top.get("schema_version") {
        None => errors.push(format!("line 1: missing 'schema_version' (want schema_version: {SCHEMA_VERSION})")),
        Some(Node::Value(Value::Scalar(Scalar::Int(d)))) => {
            if d.parse() != Ok(SCHEMA_VERSION) {
                bad(
                    &mut errors,
                    top.line_of("schema_version"),
                    format!("unsupported schema_version {d} (this tool reads only {SCHEMA_VERSION})"),
                );
            }
        }
        Some(_) => bad(&mut errors, top.line_of("schema_version"), "schema_version must be an integer"),
    }
    let screened = date_field(top, "screened", false, &mut errors);
    let mut retired = Vec::new();
    for (id, line) in text_list(top, "retired", false, &mut errors) {
        record_id(&id, line, key, &mut errors);
        if retired.contains(&id) {
            bad(&mut errors, line, format!("record '{id}' is retired twice"));
        }
        retired.push(id);
    }
    let (mut ids, mut listed) = (HashMap::new(), HashMap::new());
    let mut figures = Vec::new();
    match top.get("figures") {
        None => errors.push("line 1: missing 'figures:' list (write 'figures: []' for none)".into()),
        Some(Node::List(items)) if items.is_empty() => {}
        Some(Node::Seq(items)) => {
            figures = items.iter().map(|m| figure(m, key, &mut ids, &mut listed, &mut errors)).collect()
        }
        Some(_) => bad(&mut errors, top.line_of("figures"), "figures must be a list of '- ' items (or [])"),
    }
    for id in &retired {
        if let Some(line) = listed.get(id) {
            bad(&mut errors, *line, format!("record '{id}' is both listed by a block and retired"));
        }
    }
    errors.sort_by_key(|e| {
        e.strip_prefix("line ").and_then(|r| r.split(':').next()).and_then(|n| n.parse::<usize>().ok()).unwrap_or(0)
    });
    if errors.is_empty() {
        Ok(FigureList { screened, retired, figures })
    } else {
        Err(errors)
    }
}

/// [`parse`] then [`validate`]: the valid list, or every error.
pub fn load(text: &str, key: Option<&str>) -> Result<FigureList, Vec<String>> {
    let (doc, mut errors) = parse(text);
    if !errors.is_empty() {
        return Err(errors);
    }
    validate(&doc, key).map_err(|e| {
        errors.extend(e);
        errors
    })
}

// ---- the canonical writer ----

fn q(s: &str) -> String {
    records::scalar_text(&Scalar::Text(s.to_string()), None)
}

fn date(d: &str) -> String {
    records::scalar_text(&Scalar::Text(d.to_string()), Some("date"))
}

fn list(items: &[String]) -> String {
    format!("[{}]", items.iter().map(|s| q(s)).collect::<Vec<_>>().join(", "))
}

fn axis_text(a: &Axis) -> String {
    format!("{{quantity: {}, unit: {}}}", q(&a.quantity), q(&a.unit))
}

/// A line of an item: single-line `key: text`, or `key:` with a nested block of lines.
enum Body {
    Inline(String),
    Block(Vec<(String, String)>),
}

/// Write one `- ` item whose first key sits at `indent + 2`.
fn item(out: &mut String, indent: usize, entries: Vec<(&str, Body)>) {
    for (i, (k, body)) in entries.into_iter().enumerate() {
        let pad = " ".repeat(indent);
        out.push_str(&pad);
        out.push_str(if i == 0 { "- " } else { "  " });
        match body {
            Body::Inline(t) => out.push_str(&format!("{k}: {t}\n")),
            Body::Block(lines) => {
                out.push_str(&format!("{k}:\n"));
                for (ck, ct) in lines {
                    out.push_str(&format!("{pad}    {ck}: {ct}\n"));
                }
            }
        }
    }
}

/// The canonical text of a Figure list: `schema_version`, `screened`, `retired`, `figures`, each
/// figure's keys in the order of the spec (`source` only when `si`, `panels` and `digitised` only
/// when not empty), each block's keys in the order of the spec (`conditions` in the order of the
/// conditions of records.yaml), strings double-quoted, dates bare, no comments and no blank
/// lines. `parse(dump(l))` holds the same list, and dumping that again gives the same text.
pub fn dump(list_: &FigureList) -> String {
    let mut out = format!("schema_version: {SCHEMA_VERSION}\n");
    if let Some(s) = &list_.screened {
        out.push_str(&format!("screened: {}\n", date(s)));
    }
    if !list_.retired.is_empty() {
        out.push_str(&format!("retired: {}\n", list(&list_.retired)));
    }
    if list_.figures.is_empty() {
        out.push_str("figures: []\n");
        return out;
    }
    out.push_str("figures:\n");
    for f in &list_.figures {
        let mut entries = vec![("id", Body::Inline(q(&f.id)))];
        if f.source != "main" {
            entries.push(("source", Body::Inline(f.source.clone())));
        }
        entries.push(("page", Body::Inline(f.page.to_string())));
        entries.push(("name", Body::Inline(q(&f.name))));
        entries.push(("kind", Body::Inline(f.kind.clone())));
        if !f.panels.is_empty() {
            entries.push(("panels", Body::Inline(list(&f.panels))));
        }
        entries.push(("hint", Body::Inline(f.hint.clone())));
        item(&mut out, 2, entries);
        if f.digitised.is_empty() {
            continue;
        }
        out.push_str("    digitised:\n");
        for b in &f.digitised {
            let mut e: Vec<(&str, Body)> = Vec::new();
            if let Some(p) = &b.panel {
                e.push(("panel", Body::Inline(q(p))));
            }
            e.push(("export", Body::Inline(q(&b.export))));
            e.push(("overlay", Body::Inline(q(&b.overlay))));
            e.push(("figure_json", Body::Inline(q(&b.figure_json))));
            e.push(("image", Body::Inline(q(&b.image))));
            e.push(("method", Body::Inline(b.method.clone())));
            e.push(("by", Body::Inline(q(&b.by))));
            e.push(("tool", Body::Inline(q(&b.tool))));
            e.push(("date", Body::Inline(date(&b.date))));
            e.push(("x", Body::Inline(axis_text(&b.x))));
            e.push(("y", Body::Inline(axis_text(&b.y))));
            let mut conds = Vec::new();
            for name in CONDITIONS {
                if let Some((_, c)) = b.conditions.iter().find(|(k, _)| k == name) {
                    let v = Value::Map(vec![
                        ("value".into(), c.value.clone()),
                        ("unit".into(), Scalar::Text(c.unit.clone())),
                    ]);
                    conds.push((name.to_string(), records::value_text(&v)));
                }
            }
            if !conds.is_empty() {
                e.push(("conditions", Body::Block(conds)));
            }
            if let Some(n) = &b.note {
                e.push(("note", Body::Inline(q(n))));
            }
            e.push(("records", Body::Inline(list(&b.records))));
            if let Some(v) = &b.verified {
                e.push(("verified", Body::Inline(format!("{{date: {}}}", date(v)))));
            }
            item(&mut out, 6, e);
        }
    }
    out
}

// ---- updating the list ----

/// Put `block` into the figure `id` of `list`, in place of its block of the same panel (at the end
/// when it has none); returns the block it replaced. The records of the replaced block that `block`
/// does not list are retired, so their numbers are never reused. Err for an `id` not in the list.
pub fn set_digitisation(list: &mut FigureList, id: &str, block: Digitisation) -> Result<Option<Digitisation>, String> {
    let figure =
        list.figures.iter_mut().find(|f| f.id == id).ok_or_else(|| format!("no figure {id:?} in {FIGURES_NAME}"))?;
    let old = match figure.digitised.iter().position(|b| b.panel == block.panel) {
        Some(i) => Some(std::mem::replace(&mut figure.digitised[i], block.clone())),
        None => {
            figure.digitised.push(block.clone());
            None
        }
    };
    for id in old.iter().flat_map(|o| &o.records) {
        if !block.records.contains(id) && !list.retired.contains(id) {
            list.retired.push(id.clone());
        }
    }
    Ok(old)
}

/// Mark the Digitisation of figure `id` (panel `panel`) verified on `date`, the day a human compared
/// its Overlay with the figure's PDF page: `verified: {date}` on the block and
/// `verified: {date, page}` (the figure's page) on each record the block lists in `doc`, replacing
/// a mark a record had. Returns the IDs marked. Nothing changes on an Err: no such figure or block,
/// a block already verified, or a listed record that `doc` lacks.
pub fn mark_verified(
    list: &mut FigureList,
    doc: &mut PlainDoc,
    id: &str,
    panel: Option<&str>,
    date: &str,
) -> Result<Vec<String>, String> {
    let figure =
        list.figures.iter_mut().find(|f| f.id == id).ok_or_else(|| format!("no figure {id:?} in {FIGURES_NAME}"))?;
    let page = figure.page;
    let shown = panel.map_or_else(|| id.to_string(), |p| format!("{id} panel {p:?}"));
    let block = figure
        .digitised
        .iter_mut()
        .find(|b| b.panel.as_deref() == panel)
        .ok_or_else(|| format!("{shown} has no Digitisation to verify"))?;
    if let Some(on) = &block.verified {
        return Err(format!("the Digitisation of {shown} is verified already ({on})"));
    }
    let position = |rid: &String| {
        doc.records.iter().position(|r| plain_get(r, "id").and_then(Value::as_text) == Some(rid.as_str()))
    };
    let at: Vec<usize> = block
        .records
        .iter()
        .map(|rid| position(rid).ok_or_else(|| format!("record {rid} of {shown} is not in {}", records::RECORDS_NAME)))
        .collect::<Result<_, _>>()?;
    let mark =
        Value::Map(vec![("date".into(), Scalar::Text(date.into())), ("page".into(), Scalar::Int(page.to_string()))]);
    for i in at {
        let rec = &mut doc.records[i];
        match rec.iter_mut().find(|(k, _)| k == "verified") {
            Some((_, v)) => *v = mark.clone(),
            None => rec.push(("verified".into(), mark.clone())),
        }
    }
    block.verified = Some(date.to_string());
    Ok(block.records.clone())
}

/// The figures (and panels) of `list` that have no Digitisation: one (figure, panel) per figure
/// without panels that has no block, per panel with no block of that panel.
pub fn undigitised(list: &FigureList) -> Vec<(&Figure, Option<&str>)> {
    let mut out = Vec::new();
    for f in &list.figures {
        if f.panels.is_empty() {
            if f.digitised.is_empty() {
                out.push((f, None));
            }
        } else {
            out.extend(
                f.panels
                    .iter()
                    .filter(|p| !f.digitised.iter().any(|b| b.panel.as_deref() == Some(p.as_str())))
                    .map(|p| (f, Some(p.as_str()))),
            );
        }
    }
    out
}

/// What stands in the way of dropping the records of `old` (a re-import replaces them): a message
/// for each record that is `verified` in `doc` or that a page cites (`cited` maps a record ID to
/// the pages that cite it), and one when the block itself is verified. Empty when nothing does.
pub fn retire_blockers(old: &Digitisation, doc: &PlainDoc, cited: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(date) = &old.verified {
        out.push(format!("the block of {} is verified ({date})", old.export));
    }
    for id in &old.records {
        let record = doc.records.iter().find(|r| plain_get(r, "id").and_then(Value::as_text) == Some(id.as_str()));
        if record.is_some_and(|r| plain_get(r, "verified").is_some()) {
            out.push(format!("record {id} is verified"));
        }
        if let Some(pages) = cited.get(id) {
            out.push(format!("record {id} is cited by {}", pages.join(", ")));
        }
    }
    out
}

// ---- the checks against the paper's files ----

/// Messages for a valid Figure list of `papers/<folder>` that disagree with the paper's files: a
/// figure whose image is not under `assets/` or whose page has no marker (`pages` the markers of
/// the `.lite.md`, `si_pages` those of the SI text; `pages` None skips the main check), a block
/// whose file is not under `digitised/`, and a listed record that is not in `records` with a
/// `figure.file` equal to the block's export (`records` None skips that check).
pub fn file_errors(
    src: &dyn FileSource,
    folder: &str,
    list: &FigureList,
    records: Option<&records::Doc>,
    pages: Option<&BTreeSet<i64>>,
    si_pages: &BTreeSet<i64>,
) -> Vec<String> {
    let mut out = Vec::new();
    let dir = format!("papers/{folder}");
    for f in &list.figures {
        let image = format!("{dir}/assets/{}", f.id);
        if !src.is_file(&image) {
            out.push(format!("figure {}: missing image assets/{}", f.id, f.id));
        }
        let (markers, text) = if f.source == "si" { (Some(si_pages), "SI text") } else { (pages, ".lite.md") };
        if markers.is_some_and(|p| !p.contains(&f.page)) {
            out.push(format!(
                "figure {}: page {} has no '<!-- page {} -->' marker in the {text}",
                f.id, f.page, f.page
            ));
        }
        for b in &f.digitised {
            for file in [&b.export, &b.overlay, &b.figure_json, &b.image] {
                if !src.is_file(&format!("{dir}/{DIGITISED_DIR}/{file}")) {
                    out.push(format!("figure {}: missing file {DIGITISED_DIR}/{file}", f.id));
                }
            }
            let Some(records) = records else { continue };
            for id in &b.records {
                let file =
                    records.find(id).map(|r| r.get("figure").and_then(|v| v.entry("file")).map(records::scalar_str));
                match file {
                    None => out.push(format!(
                        "figure {}: record {id} of {} is not in {}",
                        f.id,
                        b.export,
                        records::RECORDS_NAME
                    )),
                    Some(Some(file)) if file == b.export => {}
                    Some(file) => {
                        let found = file.map_or_else(|| "no figure".to_string(), |x| format!("figure file {x}"));
                        out.push(format!(
                            "figure {}: record {id} has {found}, not the export {} of its block",
                            f.id, b.export
                        ));
                    }
                }
            }
        }
    }
    out
}

// ---- the images of a paper ----

/// One OCR image of a paper, as `merlit figures list` shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageInfo {
    /// The image file under `assets/` (`img-3.jpeg`, `si-img-3.jpeg`).
    pub id: String,
    pub si: bool,
    /// The PDF page index, of the main or the SI text.
    pub page: i64,
    pub caption: Option<String>,
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The id as `assets/` names it: the supplement's images carry the `si-` prefix.
fn asset_id(id: &str, si: bool) -> String {
    if si && !id.starts_with(crate::lite::SI_IMAGE_PREFIX) {
        format!("{}{id}", crate::lite::SI_IMAGE_PREFIX)
    } else {
        id.to_string()
    }
}

/// The images of an OCR response (`ocr.json`, or `ocr.si.json` with `si`), in page order, each with
/// the text of the `caption` block nearest to it on its page (None when the page has none).
pub fn ocr_images(ocr: &serde_json::Value, si: bool) -> Vec<ImageInfo> {
    let mut out = Vec::new();
    let pages = ocr["pages"].as_array().map_or(&[][..], Vec::as_slice);
    for (position, page) in pages.iter().enumerate() {
        let index = page["index"].as_i64().unwrap_or(position as i64);
        let blocks = page["blocks"].as_array().map_or(&[][..], Vec::as_slice);
        let span = |b: &serde_json::Value| {
            (b["top_left_y"].as_f64().unwrap_or(0.0), b["bottom_right_y"].as_f64().unwrap_or(0.0))
        };
        for image in page["images"].as_array().map_or(&[][..], Vec::as_slice) {
            let Some(id) = image["id"].as_str().filter(|i| !i.is_empty()) else { continue };
            // the box of the image: its own, else that of its `image` block
            let own = blocks.iter().find(|b| b["type"] == "image" && b["image_id"] == id);
            let (top, bottom) = span(if image["top_left_y"].is_number() { image } else { own.unwrap_or(image) });
            let gap = |b: &serde_json::Value| {
                let (t, u) = span(b);
                (t - bottom).max(top - u).max(0.0)
            };
            let caption = blocks
                .iter()
                .filter(|b| b["type"] == "caption" && b["content"].as_str().is_some_and(|c| !c.trim().is_empty()))
                .min_by(|a, b| gap(a).total_cmp(&gap(b)))
                .and_then(|b| b["content"].as_str())
                .map(one_line);
            out.push(ImageInfo { id: asset_id(id, si), si, page: index + 1, caption });
        }
    }
    out
}

fn caption_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^(supplementary\s+)?fig(ure|\.)?\s*S?\d").expect("caption"))
}

fn image_link_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^!\[[^\]]*\]\(assets/([^)\s]+)\)$").expect("image link"))
}

/// The images a `.lite.md` (or `.si.lite.md` with `si`) links, in text order, each with its page and
/// a caption: the paragraph before or after the image that starts like one ("Fig. 3", "Figure 2."),
/// else the paragraph after it (None when that is another image or the page's end).
pub fn lite_images(text: &str, si: bool) -> Vec<ImageInfo> {
    let marker = Regex::new(r"^<!-- page (\d+) -->$").expect("marker");
    let mut out = Vec::new();
    let mut page = 0;
    // the paragraphs of the current page
    let mut paras: Vec<String> = Vec::new();
    let flush = |page: i64, paras: &mut Vec<String>, out: &mut Vec<ImageInfo>| {
        for (i, p) in paras.iter().enumerate() {
            let Some(c) = image_link_re().captures(p) else { continue };
            let near = |j: Option<usize>| j.and_then(|j| paras.get(j)).filter(|t| !image_link_re().is_match(t));
            let caption = [i.checked_sub(1), Some(i + 1)]
                .into_iter()
                .find_map(|j| near(j).filter(|t| caption_re().is_match(t)))
                .or_else(|| near(Some(i + 1)))
                .map(|t| one_line(t));
            out.push(ImageInfo { id: asset_id(&c[1], si), si, page, caption });
        }
        paras.clear();
    };
    for para in text.split("\n\n") {
        let para = para.trim();
        if let Some(c) = marker.captures(para) {
            flush(page, &mut paras, &mut out);
            page = c[1].parse().unwrap_or(0);
        } else if !para.is_empty() {
            paras.push(para.to_string());
        }
    }
    flush(page, &mut paras, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::MemSource;

    const FULL: &str = r#"schema_version: 1
screened: 2026-12-10
retired: ["Test_2099#gvalue-4", "Test_2099#gvalue-5"]
figures:
  - id: "img-3.jpeg"
    page: 5
    name: "Fig. 3"
    kind: line
    panels: ["a", "b"]
    hint: gvalue
    digitised:
      - panel: "a"
        export: "fig-3a.json"
        overlay: "fig-3a.overlay.png"
        figure_json: "fig-3a.figure.json"
        image: "fig-3a.png"
        method: auto
        by: "claude"
        tool: "digiplot 1.0.0"
        date: 2026-12-10
        x: {quantity: "dose", unit: "Gy"}
        y: {quantity: "g", unit: "molecules/100 eV"}
        conditions:
          dose_rate: {value: 1000.0, unit: "Gy/s"}
          o2: {value: 21, unit: "%"}
        note: "read-off about 2 %"
        records: ["Test_2099#gvalue-1", "Test_2099#gvalue-2"]
        verified: {date: 2026-12-11}
      - export: "fig-3b.csv"
        overlay: "fig-3b.overlay.png"
        figure_json: "fig-3b.figure.json"
        image: "fig-3b.png"
        method: manual
        by: "rtonneau"
        tool: "digiplot 1.0.0"
        date: 2026-12-12
        x: {quantity: "time", unit: ""}
        y: {quantity: "g", unit: "u"}
        records: []
  - id: "si-img-0.jpeg"
    source: si
    page: 2
    name: "Fig. S1"
    kind: bar
    hint: none
"#;

    fn first(r: Result<FigureList, Vec<String>>) -> String {
        r.expect_err("an error").join("\n")
    }

    /// `FULL` with `old` (which must be there) replaced by `new`.
    fn with(old: &str, new: &str) -> String {
        assert!(FULL.contains(old), "{old:?} not in FULL");
        FULL.replacen(old, new, 1)
    }

    #[test]
    fn canonical_text_round_trips_byte_for_byte() {
        let list = load(FULL, Some("Test_2099")).unwrap();
        assert_eq!(list.figures.len(), 2);
        assert_eq!(list.figures[0].digitised[0].conditions.len(), 2);
        assert_eq!(list.figures[1].source, "si");
        assert_eq!(dump(&list), FULL);
        let again = dump(&list);
        assert_eq!(dump(&load(&again, None).unwrap()), again);
        assert_eq!(load(&again, None).unwrap(), list);
    }

    #[test]
    fn an_empty_list_round_trips() {
        let text = "schema_version: 1\nfigures: []\n";
        assert_eq!(dump(&load(text, None).unwrap()), text);
        let screened = "schema_version: 1\nscreened: 2026-12-10\nfigures: []\n";
        assert_eq!(dump(&load(screened, None).unwrap()), screened);
    }

    #[test]
    fn comments_blank_lines_and_plain_scalars_are_read() {
        let text = "# a comment\nschema_version: 1   # v1\n\nfigures:\n  - id: img-0.jpeg\n    page: 1\n    name: Fig. 1\n    kind: line\n    hint: none\n    panels: [a, b]  # two\n";
        let list = load(text, None).unwrap();
        assert_eq!(list.figures[0].panels, ["a", "b"]);
        assert_eq!(list.figures[0].name, "Fig. 1");
    }

    // scenario: figure-digitisation/Syntax errors carry their line
    #[test]
    fn syntax_errors_carry_their_line() {
        for (text, needle) in [
            ("schema_version: 1\nfigures: []\n\tkey: 1\n", "line 3: tab in the indentation"),
            ("schema_version: 1\nschema_version: 1\nfigures: []\n", "line 2: 'schema_version' given twice"),
            ("schema_version: 1\nfigures:\n", "line 2: figures: missing value"),
            ("schema_version: 1\nfigures: []\n  extra: 1\n", "line 3: unexpected indentation"),
            ("schema_version: 1\nfigures: []\nwhat\n", "line 3: expected '<key>: <value>'"),
            ("schema_version: 1\nfigures:\n  -\n", "line 3: empty '- ' item"),
            ("schema_version: 1\nfigures: []\nretired: [\"a\"\n", "line 3: retired: flow list not closed"),
            ("schema_version: 1\nfigures: []\nscreened: |\n", "line 3: screened: unsupported YAML syntax"),
        ] {
            let (_, errors) = parse(text);
            assert!(errors.iter().any(|e| e.contains(needle)), "{needle}: {errors:?}");
        }
    }

    // scenario: figure-digitisation/Top level is checked
    #[test]
    fn the_top_level_is_checked() {
        for (text, needle) in [
            ("figures: []\n", "missing 'schema_version'"),
            ("schema_version: 2\nfigures: []\n", "unsupported schema_version 2"),
            ("schema_version: one\nfigures: []\n", "schema_version must be an integer"),
            ("schema_version: 1\n", "missing 'figures:' list"),
            ("schema_version: 1\nfigures: []\nextra: 1\n", "unknown key 'extra'"),
            ("schema_version: 1\nfigures: 3\n", "figures must be a list"),
            ("schema_version: 1\nfigures: []\nscreened: 2026-13-01\n", "screened must be a real date"),
            ("schema_version: 1\nfigures: []\nscreened: yesterday\n", "screened must be a real date"),
            ("schema_version: 1\nfigures: []\nretired: [\"x\"]\n", "bad record id 'x'"),
            ("schema_version: 1\nfigures: []\nretired: [\"A_1#gvalue-1\", \"A_1#gvalue-1\"]\n", "retired twice"),
            ("schema_version: 1\nfigures: []\nretired: [3]\n", "retired must hold non-empty texts"),
            (
                "schema_version: 1\nfigures: []\nretired: [\"Other_1#gvalue-1\"]\n",
                "does not start with the card key 'A_1'",
            ),
            ("schema_version: 1\nfigures: []\nretired: [\"A_1#bogus-1\"]\n", "unknown type 'bogus'"),
        ] {
            let e = first(load(text, Some("A_1")));
            assert!(e.contains(needle), "{needle}: {e}");
        }
    }

    // scenario: figure-digitisation/Figure is checked
    #[test]
    fn a_figure_is_checked() {
        for (old, new, needle) in [
            (
                "    kind: line\n    panels: [\"a\", \"b\"]",
                "    kind: pie\n    panels: [\"a\", \"b\"]",
                "bad kind (want line, scatter, bar, other)",
            ),
            ("    hint: gvalue\n", "    hint: gvalues\n", "bad hint (want gvalue, rate, beam, amount, none)"),
            ("    source: si\n", "    source: both\n", "bad source (want main, si)"),
            ("    page: 5\n", "    page: 0\n", "page must be a PDF page index"),
            ("    page: 5\n", "    page: five\n", "page must be a PDF page index"),
            ("    page: 5\n", "", "missing 'page'"),
            ("    name: \"Fig. 3\"\n", "", "missing 'name'"),
            ("    name: \"Fig. 3\"\n", "    name: \"\"\n", "name must be non-empty text"),
            ("    panels: [\"a\", \"b\"]\n", "    panels: [\"a\", \"a\"]\n", "panel 'a' is listed twice"),
            ("    panels: [\"a\", \"b\"]\n", "    panels: a\n", "panels must be a list"),
            ("    hint: gvalue\n", "    hint: gvalue\n    colour: red\n", "unknown key 'colour'"),
            ("  - id: \"img-3.jpeg\"\n", "  - id: \"fig3.jpeg\"\n", "bad id 'fig3.jpeg'"),
            ("  - id: \"si-img-0.jpeg\"\n", "  - id: \"img-3.jpeg\"\n", "duplicate id 'img-3.jpeg'"),
            ("  - id: \"si-img-0.jpeg\"\n    source: si\n", "  - source: si\n", "missing 'id'"),
        ] {
            let e = first(load(&with(old, new), None));
            assert!(e.contains(needle), "{needle}: {e}");
        }
    }

    // scenario: figure-digitisation/Block is checked
    #[test]
    fn a_block_is_checked() {
        for (old, new, needle) in [
            ("panel: \"a\"\n", "panel: \"c\"\n", "panel 'c' is not in the figure's panels"),
            ("method: auto", "method: robot", "bad method (want auto, manual)"),
            (
                "export: \"fig-3a.json\"",
                "export: \"fig-3a.txt\"",
                "export must be a file name of digitised/ (no directory part, ending in .json or .csv)",
            ),
            ("export: \"fig-3a.json\"", "export: \"sub/fig-3a.json\"", "export must be a file name"),
            ("overlay: \"fig-3a.overlay.png\"", "overlay: \"..\\\\x.png\"", "overlay must be a file name"),
            ("        image: \"fig-3a.png\"\n", "", "missing 'image'"),
            ("        by: \"claude\"\n", "", "missing 'by'"),
            (
                "        tool: \"digiplot 1.0.0\"\n        date: 2026-12-10\n",
                "        tool: \"digiplot 1.0.0\"\n        date: 2026-02-30\n",
                "date must be a real date",
            ),
            ("        date: 2026-12-10\n        x:", "        x:", "missing 'date'"),
            (
                "x: {quantity: \"dose\", unit: \"Gy\"}",
                "x: {quantity: \"dose\"}",
                "x needs a non-empty text quantity and a text unit",
            ),
            (
                "x: {quantity: \"dose\", unit: \"Gy\"}",
                "x: {quantity: \"dose\", unit: \"Gy\", extra: 1}",
                "x: unknown key 'extra'",
            ),
            ("y: {quantity: \"g\", unit: \"molecules/100 eV\"}", "y: 5", "y must be {quantity"),
            ("o2: {value: 21, unit: \"%\"}", "o2: {value: high, unit: \"%\"}", "o2: value must be a number"),
            ("o2: {value: 21, unit: \"%\"}", "oxygen: {value: 21, unit: \"%\"}", "unknown key 'oxygen'"),
            ("        records: [\"Test_2099#gvalue-1\", \"Test_2099#gvalue-2\"]\n", "", "missing 'records'"),
            ("\"Test_2099#gvalue-2\"]", "\"Test_2099#gvalue-1\"]", "record 'Test_2099#gvalue-1' is listed twice"),
            ("\"Test_2099#gvalue-2\"]", "\"Test_2099#gvalue-4\"]", "both listed by a block and retired"),
            (
                "verified: {date: 2026-12-11}",
                "verified: {date: 2026-12-11, page: 1}",
                "verified must be {date: YYYY-MM-DD}",
            ),
            ("verified: {date: 2026-12-11}", "verified: {date: soon}", "verified date must be a real date"),
            ("note: \"read-off about 2 %\"", "note: \"\"", "note must be non-empty text"),
            (
                "        note: \"read-off about 2 %\"\n",
                "        note: \"a\"\n        note: \"b\"\n",
                "'note' given twice",
            ),
        ] {
            let e = first(load(&with(old, new), None));
            assert!(e.contains(needle), "{needle}: {e}");
        }
    }

    // scenario: figure-digitisation/Panel must be listed by the figure
    #[test]
    fn a_panel_needs_the_figure_to_list_it() {
        let text = with("    panels: [\"a\", \"b\"]\n", "");
        assert!(first(load(&text, None)).contains("panel 'a' is not in the figure's panels"));
        // a block with no panel is the whole figure
        assert!(load(&with("      - panel: \"a\"\n        export:", "      - export:"), None).is_ok());
    }

    // scenario: figure-digitisation/Records start with the card key
    #[test]
    fn records_must_start_with_the_card_key() {
        assert!(first(load(FULL, Some("Other_1"))).contains("does not start with the card key 'Other_1'"));
    }

    fn block_with(records: &[&str]) -> Digitisation {
        let mut block = load(FULL, None).unwrap().figures[0].digitised[0].clone();
        block.records = records.iter().map(|s| s.to_string()).collect();
        block
    }

    #[test]
    fn a_block_replaces_the_one_of_its_panel_and_retires_the_ids_it_drops() {
        let mut list = load(FULL, Some("Test_2099")).unwrap();
        // panel a: its two records leave, the new block lists a kept one and a new one
        let new = block_with(&["Test_2099#gvalue-2", "Test_2099#gvalue-7"]);
        let old = set_digitisation(&mut list, "img-3.jpeg", new.clone()).unwrap().unwrap();
        assert_eq!(old.records, ["Test_2099#gvalue-1", "Test_2099#gvalue-2"]);
        assert_eq!(list.retired, ["Test_2099#gvalue-4", "Test_2099#gvalue-5", "Test_2099#gvalue-1"]);
        assert_eq!(list.figures[0].digitised.len(), 2);
        assert_eq!(list.figures[0].digitised[0], new);
        // a block for a panel with none is added, retiring nothing
        let mut other = block_with(&[]);
        other.panel = Some("b".into());
        assert_eq!(set_digitisation(&mut list, "img-3.jpeg", other).unwrap(), None);
        assert_eq!((list.figures[0].digitised.len(), list.retired.len()), (3, 3));
        // the result is a valid list
        assert!(load(&dump(&list), Some("Test_2099")).is_ok());
        assert!(set_digitisation(&mut list, "img-9.jpeg", block_with(&[]))
            .unwrap_err()
            .contains("no figure \"img-9.jpeg\""));
    }

    #[test]
    fn mark_verified_sets_the_block_and_its_records_only() {
        let mut list = load(FULL, Some("Test_2099")).unwrap();
        // panel b has no records and is not verified; panel a is verified already
        let mut doc = records::parse(RECORDS).0.plain();
        let before = (list.clone(), doc.clone());
        assert!(mark_verified(&mut list, &mut doc, "img-3.jpeg", Some("a"), "2026-12-12")
            .unwrap_err()
            .contains("verified already (2026-12-11)"));
        assert!(mark_verified(&mut list, &mut doc, "img-3.jpeg", Some("c"), "2026-12-12")
            .unwrap_err()
            .contains("no Digitisation to verify"));
        assert!(mark_verified(&mut list, &mut doc, "img-9.jpeg", None, "2026-12-12")
            .unwrap_err()
            .contains("no figure"));
        assert_eq!((list.clone(), doc.clone()), before, "an error changes nothing");

        list.figures[0].digitised[0].verified = None;
        // a record the doc lacks: refused, nothing marked
        let mut short = PlainDoc { records: doc.records[..1].to_vec(), ..doc.clone() };
        assert!(mark_verified(&mut list, &mut short, "img-3.jpeg", Some("a"), "2026-12-12")
            .unwrap_err()
            .contains("Test_2099#gvalue-2 of img-3.jpeg panel \"a\" is not in records.yaml"));
        assert!(
            short.records[0].iter().all(|(k, _)| k != "verified") && list.figures[0].digitised[0].verified.is_none()
        );

        let ids = mark_verified(&mut list, &mut doc, "img-3.jpeg", Some("a"), "2026-12-12").unwrap();
        assert_eq!(ids, ["Test_2099#gvalue-1", "Test_2099#gvalue-2"]);
        assert_eq!(list.figures[0].digitised[0].verified.as_deref(), Some("2026-12-12"));
        assert_eq!(list.figures[0].digitised[1].verified, None);
        for r in &doc.records {
            assert_eq!(
                plain_get(r, "verified"),
                Some(&Value::Map(vec![
                    ("date".into(), Scalar::Text("2026-12-12".into())),
                    ("page".into(), Scalar::Int("5".into()))
                ]))
            );
        }
        // both files stay valid, and a re-mark is refused
        assert!(load(&dump(&list), Some("Test_2099")).is_ok());
        let text = records::dump(&doc).unwrap();
        assert!(text.contains("verified: {date: 2026-12-12, page: 5}"), "{text}");
        assert!(mark_verified(&mut list, &mut doc, "img-3.jpeg", Some("a"), "2026-12-13").is_err());
    }

    #[test]
    fn verified_and_cited_records_block_a_retirement() {
        let old = block_with(&["Test_2099#gvalue-1", "Test_2099#gvalue-2"]);
        let doc = records::parse(RECORDS).0.plain();
        let mut cited = BTreeMap::new();
        assert_eq!(retire_blockers(&old, &doc, &cited), ["the block of fig-3a.json is verified (2026-12-11)"]);
        let mut plain = old.clone();
        plain.verified = None;
        assert!(retire_blockers(&plain, &doc, &cited).is_empty());
        cited
            .insert("Test_2099#gvalue-2".to_string(), vec!["synthesis/a.md".to_string(), "synthesis/b.md".to_string()]);
        assert_eq!(
            retire_blockers(&plain, &doc, &cited),
            ["record Test_2099#gvalue-2 is cited by synthesis/a.md, synthesis/b.md"]
        );
        let verified = RECORDS.replacen(
            "    g: {value: 2.7, unit: u}\n",
            "    g: {value: 2.7, unit: u}\n    verified: {date: 2026-12-11, page: 5}\n",
            1,
        );
        let doc = records::parse(&verified).0.plain();
        assert_eq!(retire_blockers(&plain, &doc, &BTreeMap::new()), ["record Test_2099#gvalue-1 is verified"]);
    }

    fn base(figures: &str, records: Option<&str>, files: &[&str]) -> (MemSource, FigureList, Option<records::Doc>) {
        let list = load(figures, Some("Test_2099")).unwrap();
        let mut src = MemSource::default();
        for f in files {
            src.insert(&format!("papers/p/{f}"), b"x".to_vec());
        }
        let doc = records.map(|t| {
            let (doc, errors) = records::parse(t);
            assert!(errors.is_empty(), "{errors:?}");
            doc
        });
        (src, list, doc)
    }

    const RECORDS: &str = "schema_version: 2\nrecords:\n  - id: Test_2099#gvalue-1\n    type: gvalue\n    page: 5\n    figure: {name: \"Fig. 3\", file: \"fig-3a.json\"}\n    species: OH\n    g: {value: 2.7, unit: u}\n    dose: {value: 1, unit: Gy}\n  - id: Test_2099#gvalue-2\n    type: gvalue\n    page: 5\n    figure: {name: \"Fig. 3\", file: \"fig-3a.json\"}\n    species: OH\n    g: {value: 2.8, unit: u}\n    dose: {value: 2, unit: Gy}\n";
    const FILES: [&str; 6] = [
        "assets/img-3.jpeg",
        "assets/si-img-0.jpeg",
        "digitised/fig-3a.json",
        "digitised/fig-3a.overlay.png",
        "digitised/fig-3a.figure.json",
        "digitised/fig-3a.png",
    ];

    fn all_files() -> Vec<&'static str> {
        let mut f = FILES.to_vec();
        f.extend([
            "digitised/fig-3b.csv",
            "digitised/fig-3b.overlay.png",
            "digitised/fig-3b.figure.json",
            "digitised/fig-3b.png",
        ]);
        f
    }

    fn file_check(
        src: &MemSource,
        list: &FigureList,
        doc: Option<&records::Doc>,
        pages: &[i64],
        si: &[i64],
    ) -> Vec<String> {
        let pages: BTreeSet<i64> = pages.iter().copied().collect();
        let si: BTreeSet<i64> = si.iter().copied().collect();
        file_errors(src, "p", list, doc, Some(&pages), &si)
    }

    // scenario: figure-digitisation/Good list passes
    #[test]
    fn the_files_of_a_good_list_pass() {
        let (src, list, doc) = base(FULL, Some(RECORDS), &all_files());
        assert_eq!(file_check(&src, &list, doc.as_ref(), &[1, 5], &[2]), Vec::<String>::new());
    }

    // scenario: figure-digitisation/Image, page and files are required
    #[test]
    fn missing_files_and_pages_are_reported() {
        let (src, list, doc) = base(FULL, Some(RECORDS), &FILES);
        let e = file_check(&src, &list, doc.as_ref(), &[1, 2], &[1]).join("\n");
        assert!(e.contains("figure img-3.jpeg: page 5 has no '<!-- page 5 -->' marker in the .lite.md"), "{e}");
        assert!(e.contains("figure si-img-0.jpeg: page 2 has no '<!-- page 2 -->' marker in the SI text"), "{e}");
        assert!(e.contains("figure img-3.jpeg: missing file digitised/fig-3b.csv"), "{e}");
        assert!(e.contains("figure img-3.jpeg: missing file digitised/fig-3b.figure.json"), "{e}");
        let (src, list, doc) = base(FULL, Some(RECORDS), &all_files()[2..]);
        let e = file_check(&src, &list, doc.as_ref(), &[5], &[2]).join("\n");
        assert!(e.contains("figure img-3.jpeg: missing image assets/img-3.jpeg"), "{e}");
        assert!(e.contains("figure si-img-0.jpeg: missing image assets/si-img-0.jpeg"), "{e}");
    }

    // scenario: figure-digitisation/Listed records match the export
    #[test]
    fn listed_records_must_be_digitised_from_the_export() {
        let (src, list, _) = base(FULL, Some(RECORDS), &all_files());
        let missing = RECORDS.replace("Test_2099#gvalue-2", "Test_2099#gvalue-9");
        let (_, _, doc2) = base(FULL, Some(&missing), &[]);
        let e = file_check(&src, &list, doc2.as_ref(), &[5], &[2]).join("\n");
        assert!(e.contains("record Test_2099#gvalue-2 of fig-3a.json is not in records.yaml"), "{e}");
        let other = RECORDS.replacen("fig-3a.json", "fig-9.json", 1);
        let (_, _, doc3) = base(FULL, Some(&other), &[]);
        let e = file_check(&src, &list, doc3.as_ref(), &[5], &[2]).join("\n");
        assert!(e.contains("record Test_2099#gvalue-1 has figure file fig-9.json, not the export fig-3a.json"), "{e}");
        let plain = RECORDS.replacen("    figure: {name: \"Fig. 3\", file: \"fig-3a.json\"}\n", "", 1);
        let (_, _, doc4) = base(FULL, Some(&plain), &[]);
        let e = file_check(&src, &list, doc4.as_ref(), &[5], &[2]).join("\n");
        assert!(e.contains("record Test_2099#gvalue-1 has no figure, not the export fig-3a.json"), "{e}");
        // no records.yaml at all: every listed record is missing; an unusable one is skipped
        let (src, list, _) = base(FULL, None, &all_files());
        let empty = records::Doc::default();
        assert_eq!(file_check(&src, &list, Some(&empty), &[5], &[2]).len(), 2);
        assert!(file_check(&src, &list, None, &[5], &[2]).is_empty());
    }

    #[test]
    fn ocr_images_take_the_nearest_caption_and_prefix_the_supplement() {
        let ocr: serde_json::Value = serde_json::from_str(
            r#"{"pages": [{"index": 1, "images": [{"id": "img-0.jpeg", "top_left_y": 158, "bottom_right_y": 370}, {"id": "img-1.jpeg", "top_left_y": 566, "bottom_right_y": 921}],
              "blocks": [{"type": "caption", "content": "Figure 1.  A", "top_left_y": 102, "bottom_right_y": 155},
                         {"type": "caption", "content": "Figure 2. B", "top_left_y": 510, "bottom_right_y": 562}]},
              {"index": 2, "images": [{"id": "img-2.jpeg", "top_left_y": 1, "bottom_right_y": 2}], "blocks": []}]}"#,
        )
        .unwrap();
        let found = ocr_images(&ocr, false);
        assert_eq!(
            found.iter().map(|i| (i.id.as_str(), i.page, i.caption.as_deref())).collect::<Vec<_>>(),
            [("img-0.jpeg", 2, Some("Figure 1. A")), ("img-1.jpeg", 2, Some("Figure 2. B")), ("img-2.jpeg", 3, None)]
        );
        assert_eq!(ocr_images(&ocr, true)[0].id, "si-img-0.jpeg");
    }

    #[test]
    fn lite_images_prefer_a_figure_paragraph_before_or_after() {
        let text = "<!-- page 1 -->\n\nbody\n\n![a](assets/img-0.jpeg)\n\nFig. 1. After.\n\n<!-- page 3 -->\n\nFigure 2. Before.\n\n![b](assets/img-1.jpeg)\n\nplain\n\n![c](assets/img-2.jpeg)\n";
        let found = lite_images(text, false);
        assert_eq!(
            found.iter().map(|i| (i.id.as_str(), i.page, i.caption.as_deref())).collect::<Vec<_>>(),
            [
                ("img-0.jpeg", 1, Some("Fig. 1. After.")),
                ("img-1.jpeg", 3, Some("Figure 2. Before.")),
                ("img-2.jpeg", 3, None)
            ]
        );
    }

    #[test]
    fn undigitised_lists_the_figures_and_panels_with_no_block() {
        // FULL: img-3 has panels a (digitised) and b (not); si-img-0 has no panels and no block
        let list = load(FULL, Some("Test_2099")).unwrap();
        let ids = |l: &FigureList| {
            undigitised(l).into_iter().map(|(f, p)| (f.id.clone(), p.map(str::to_string))).collect::<Vec<_>>()
        };
        assert_eq!(
            ids(&list),
            [("img-3.jpeg".to_string(), Some("b".to_string())), ("si-img-0.jpeg".to_string(), None)]
        );
        let mut all = list.clone();
        let block = all.figures[0].digitised[0].clone();
        all.figures[0].digitised.push(Digitisation { panel: Some("b".into()), ..block.clone() });
        all.figures[1].digitised.push(block);
        assert!(undigitised(&all).is_empty());
    }
}
