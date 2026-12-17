//! WebPlotDigitizer (WPD) exports as digitised records (digitise.py, ported).
//!
//! A WPD export is read into points per dataset ([`read_points`]); [`append_points`] turns them
//! into records appended to a plain `records.yaml` document (written by the canonical writer
//! `records::dump`); [`digitised_errors`] checks the digitised records of a paper (those with a
//! `figure`) against their files under `digitised/`. The command (`merlit digitise`) does the
//! file I/O around them; `merlit check` runs [`digitised_errors`] on every paper (the
//! `records` kind).
//!
//! A record's number is never reused: [`append_points`] numbers a new record above the highest of
//! its type among the records of the document and the IDs the paper's `figures.yaml` lists as
//! `retired:` ([`Import::retired`]), so a re-import whose retired records held the highest numbers
//! does not take them again.
//!
//! The WPD JSON subset read (nothing else of the format is interpreted):
//!
//! ```text
//! { "axesColl":    [ {...} ],                          calibration exists: at least one axes
//!   "datasetColl": [ { "name": "OH",
//!                      "data": [ { "value": [x, y] },  the calibrated point: 2 finite numbers
//!                                ... ] } ] }
//! ```
//!
//! A file without a non-empty `axesColl` is refused (its points would be raw pixels, not values), as
//! is a dataset with a point whose `value` is not two finite numbers. A dataset with no points is
//! skipped. A CSV export is WPD's layout for several datasets: a first row of dataset names, each
//! above its X column with an empty cell above Y, a second row `X,Y,X,Y,...`, then the points; a
//! dataset with fewer points leaves its cells empty below them. It carries no calibration.
//!
//! Differences from digitise.py, all in message text: invalid JSON reports serde_json's reason, not
//! Python's; a digitised file that is not UTF-8 reads "not valid UTF-8 text".

use std::collections::HashMap;

use serde_json::Value as Json;

use crate::citation_ref::marker_pages;
use crate::records::{self, scalar_str, PlainDoc, PlainRecord, Scalar, Value, CONDITIONS};
use crate::source::FileSource;

/// The folder of a paper that holds its WPD exports.
pub const DIGITISED_DIR: &str = "digitised";
/// Relative tolerance of a record value against its file's point (the import copies the numbers).
pub const REL_TOL: f64 = 1e-6;
/// A digitised x may sit this fraction of the file's x range away from its point: room for `--snap-x`.
pub const SNAP_FRACTION: f64 = 0.01;

/// A number of an export: JSON keeps an integer an integer (`10`, written back as `10`), a CSV cell
/// is always a float (`10.0`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Num {
    Int(i128),
    Float(f64),
}

impl Num {
    pub fn value(self) -> f64 {
        match self {
            Num::Int(i) => i as f64,
            Num::Float(f) => f,
        }
    }

    fn scalar(self) -> Scalar {
        match self {
            Num::Int(i) => Scalar::Int(i.to_string()),
            Num::Float(f) => Scalar::Float(f),
        }
    }
}

/// The points `(x, y)` of each dataset that has some, in the file's order.
pub type Points = Vec<(String, Vec<(Num, Num)>)>;

/// `(the quantity holding the y value, the text field)` of a record type that can be digitised.
pub fn type_fields(kind: &str) -> Option<(&'static str, &'static str)> {
    Some(match kind {
        "gvalue" => ("g", "species"),
        "rate" => ("k", "reaction"),
        "beam" => ("energy", "particle"),
        "amount" => ("amount", "species"),
        _ => return None,
    })
}

/// The digitisable record types, in the order of the CLI's help.
pub const TYPES: [&str; 4] = ["amount", "beam", "gvalue", "rate"];

fn number(v: &Json) -> Option<Num> {
    let n = match v {
        Json::Number(n) => n,
        _ => return None,
    };
    if let Some(i) = n.as_i64() {
        return Some(Num::Int(i.into()));
    }
    if let Some(u) = n.as_u64() {
        return Some(Num::Int(u.into()));
    }
    n.as_f64().filter(|f| f.is_finite()).map(Num::Float)
}

/// The points of a WPD JSON export (the subset in the module docs), datasets without points left
/// out. Err for invalid JSON, a file without axis calibration or a malformed point.
pub fn read_wpd(text: &str) -> Result<Points, String> {
    let doc: Json = serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
    let Json::Object(doc) = doc else {
        return Err("not a WebPlotDigitizer export (the top level is not an object)".into());
    };
    match doc.get("axesColl") {
        Some(Json::Array(a)) if !a.is_empty() => {}
        _ => {
            return Err("no axis calibration (empty or missing axesColl): the points would be pixels, not values".into())
        }
    }
    let Some(Json::Array(datasets)) = doc.get("datasetColl") else {
        return Err("no datasetColl list".into());
    };
    let mut out: Points = Vec::new();
    let mut names: Vec<&str> = Vec::new();
    for (i, ds) in datasets.iter().enumerate() {
        let name = ds.get("name").and_then(Json::as_str).filter(|n| !n.trim().is_empty());
        let Some(name) = name else {
            return Err(format!("datasetColl[{i}] has no name"));
        };
        if names.contains(&name) {
            return Err(format!("two datasets are named '{name}'"));
        }
        names.push(name);
        let Some(Json::Array(data)) = ds.get("data") else {
            return Err(format!("dataset '{name}' has no data list"));
        };
        let mut points = Vec::new();
        for (j, p) in data.iter().enumerate() {
            let pair = match p.get("value") {
                Some(Json::Array(v)) if v.len() == 2 => number(&v[0]).zip(number(&v[1])),
                _ => None,
            };
            let Some(pair) = pair else {
                return Err(format!("dataset '{name}', point {j}: value must be two finite numbers [x, y]"));
            };
            points.push(pair);
        }
        if !points.is_empty() {
            out.push((name.to_string(), points));
        }
    }
    Ok(out)
}

/// `csv.reader` (the excel dialect) over a text: rows of cells; a quoted cell may hold the
/// delimiter, line breaks and doubled quotes.
fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let (mut row, mut cell) = (Vec::<String>::new(), String::new());
    let (mut quoted, mut after_quote, mut started) = (false, false, false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        started = true;
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cell.push('"');
                } else {
                    quoted = false;
                    after_quote = true;
                }
            } else {
                cell.push(c);
            }
            continue;
        }
        match c {
            ',' => {
                row.push(std::mem::take(&mut cell));
                after_quote = false;
            }
            '\n' | '\r' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
                after_quote = false;
                started = false;
            }
            '"' if cell.is_empty() && !after_quote => quoted = true,
            c => cell.push(c),
        }
    }
    if started || !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    // csv.reader yields [] for an empty line: the caller drops rows with no text anyway
    rows
}

/// The points of a WPD CSV export of several datasets (the layout in the module docs), datasets
/// without points left out. Err for a malformed file.
pub fn read_wpd_csv(text: &str) -> Result<Points, String> {
    let rows: Vec<Vec<String>> = csv_rows(text.trim_start_matches('\u{feff}'))
        .into_iter()
        .filter(|r| r.iter().any(|c| !c.trim().is_empty()))
        .collect();
    if rows.len() < 2 {
        return Err("a WPD CSV needs a row of dataset names, a row of X,Y headers and the points".into());
    }
    let mut width = rows.iter().map(Vec::len).max().unwrap_or(0);
    let pad = |r: &Vec<String>| {
        let mut r = r.clone();
        r.resize(width, String::new());
        r
    };
    let (names, heads) = (pad(&rows[0]), pad(&rows[1]));
    if width % 2 == 1 {
        if rows.iter().any(|r| r.len() == width && !r[width - 1].trim().is_empty()) {
            return Err("a WPD CSV has two columns (X, Y) per dataset".into());
        }
        width -= 1;
    }
    let mut out: Points = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for c in (0..width).step_by(2) {
        let name = names[c].trim();
        if name.is_empty() || !names[c + 1].trim().is_empty() {
            return Err(format!(
                "column {}: each dataset name sits above its X column, with an empty cell above Y",
                c + 1
            ));
        }
        if (heads[c].trim().to_uppercase(), heads[c + 1].trim().to_uppercase()) != ("X".to_string(), "Y".to_string()) {
            return Err(format!("dataset '{name}': the second row must read X, Y under it"));
        }
        if seen.contains(&name) {
            return Err(format!("two datasets are named '{name}'"));
        }
        seen.push(name);
        let mut points = Vec::new();
        for (i, r) in rows[2..].iter().enumerate() {
            let cell = |k: usize| r.get(k).map_or("", |s| s.trim());
            let cells = (cell(c), cell(c + 1));
            if cells.0.is_empty() && cells.1.is_empty() {
                continue;
            }
            let row = i + 3;
            let (Ok(x), Ok(y)) = (cells.0.parse::<f64>(), cells.1.parse::<f64>()) else {
                return Err(format!("dataset '{name}', row {row}: X and Y must both be numbers"));
            };
            if !(x.is_finite() && y.is_finite()) {
                return Err(format!("dataset '{name}', row {row}: X and Y must be finite"));
            }
            points.push((Num::Float(x), Num::Float(y)));
        }
        if !points.is_empty() {
            out.push((name.to_string(), points));
        }
    }
    Ok(out)
}

/// The points of a digitised file, read by its extension: `.csv` ([`read_wpd_csv`]), else JSON
/// ([`read_wpd`]).
pub fn read_points(name: &str, text: &str) -> Result<Points, String> {
    if name.to_lowercase().ends_with(".csv") {
        read_wpd_csv(text)
    } else {
        read_wpd(text)
    }
}

fn close(a: f64, b: f64) -> bool {
    a == b || (a - b).abs() <= REL_TOL * a.abs().max(b.abs())
}

/// The width of the x values of all datasets.
pub fn x_span(points: &Points) -> f64 {
    let xs: Vec<f64> = points.iter().flat_map(|(_, p)| p.iter().map(|(x, _)| x.value())).collect();
    match (xs.iter().copied().reduce(f64::max), xs.iter().copied().reduce(f64::min)) {
        (Some(hi), Some(lo)) => hi - lo,
        _ => 0.0,
    }
}

/// Does the x of a record match the file's `px`: equal (relative 1e-6), or within [`SNAP_FRACTION`]
/// of the file's x range, where a `--snap-x` import may have moved it.
pub fn x_matches(px: f64, x: f64, points: &Points) -> bool {
    close(px, x) || (px - x).abs() <= SNAP_FRACTION * x_span(points)
}

/// The number of a quantity `{value: .., unit: ..}`.
fn quantity_value(v: Option<&Value>) -> Option<f64> {
    match v?.entry("value")? {
        Scalar::Int(d) => d.parse().ok(),
        Scalar::Float(f) => Some(*f),
        Scalar::Text(_) => None,
    }
}

/// Messages for the digitised records (those with a `figure`) of a validated records document
/// whose file is missing under `papers/<folder>/digitised/`, is not a usable WPD export, or holds
/// no point matching the record's value and one of its conditions. Each reads `line N: <id>: ...`.
pub fn digitised_errors(src: &dyn FileSource, folder: &str, doc: &records::Doc) -> Vec<String> {
    let mut out = Vec::new();
    let mut cache: HashMap<String, Result<Points, String>> = HashMap::new();
    for rec in doc.records() {
        let Some(figure) = rec.get("figure") else { continue };
        let Some(file) =
            figure.entry("file").and_then(|f| if let Scalar::Text(t) = f { Some(t.as_str()) } else { None })
        else {
            continue;
        };
        let line = rec.line_of("figure").unwrap_or(rec.line);
        let where_ = format!("line {line}: {}", rec.id().unwrap_or("record"));
        let data = cache.entry(file.to_string()).or_insert_with(|| {
            let path = format!("papers/{folder}/{DIGITISED_DIR}/{file}");
            if !src.is_file(&path) {
                return Err(format!("missing file {DIGITISED_DIR}/{file}"));
            }
            let read = src
                .read(&path)
                .map_err(|e| e.to_string())
                .and_then(|b| String::from_utf8(b).map_err(|_| "not valid UTF-8 text".to_string()));
            read.and_then(|t| read_points(file, &t)).map_err(|e| format!("{DIGITISED_DIR}/{file}: {e}"))
        });
        let data = match data {
            Ok(d) => d,
            Err(e) => {
                out.push(format!("{where_}: {e}"));
                continue;
            }
        };
        let Some((y_name, _)) = rec.text("type").and_then(type_fields) else {
            out.push(format!(
                "{where_}: a digitised record needs a value to match (rate, gvalue, beam or amount), not {}",
                rec.text("type").unwrap_or("None")
            ));
            continue;
        };
        let Some(y) = quantity_value(rec.get(y_name)) else {
            out.push(format!("{where_}: a digitised record needs its {y_name} value to match"));
            continue;
        };
        let xs: Vec<(f64, String)> = CONDITIONS
            .iter()
            .filter_map(|c| match rec.get(c)?.entry("value") {
                Some(s) => quantity_value(rec.get(c)).map(|v| (v, scalar_str(s))),
                None => None,
            })
            .collect();
        if xs.is_empty() {
            out.push(format!("{where_}: a digitised record needs its x value in a condition (dose, time, dpp, ...)"));
        } else if !data.iter().any(|(_, pts)| {
            pts.iter().any(|(px, py)| close(py.value(), y) && xs.iter().any(|(x, _)| x_matches(px.value(), *x, data)))
        }) {
            let y_text = rec.get(y_name).and_then(|v| v.entry("value")).map(scalar_str).unwrap_or_default();
            let xs_text: Vec<String> = xs.into_iter().map(|(_, t)| t).collect();
            out.push(format!(
                "{where_}: no point of {DIGITISED_DIR}/{file} matches {y_name} {y_text} with a condition of {}",
                xs_text.join(", ")
            ));
        }
    }
    out
}

/// What an import of one file puts into each record.
pub struct Import<'a> {
    /// The paper's card key (the start of every ID).
    pub key: &'a str,
    pub page: i64,
    /// The record type (one of [`TYPES`]).
    pub kind: &'a str,
    /// The condition holding the x value (one of `records::CONDITIONS`).
    pub x_name: &'a str,
    pub x_unit: &'a str,
    pub y_unit: &'a str,
    /// `main` or `si`.
    pub source: &'a str,
    /// The text of the records (default: the dataset's name).
    pub text: Option<&'a str>,
    pub note: Option<&'a str>,
    pub snap_x: &'a [f64],
    /// The IDs of retired records (`figures.yaml` `retired:`): their numbers are never taken again.
    pub retired: &'a [String],
}

/// The highest number of each record type of `key`, among the IDs of `records` and `retired` (the
/// next record of a type is that plus one).
fn top_numbers(records: &[PlainRecord], retired: &[String], key: &str) -> HashMap<String, i64> {
    let mut top: HashMap<String, i64> = HashMap::new();
    let mut count = |id: &str| {
        if let Some((_, kind, n)) = records::split_id(id).filter(|(k, _, _)| *k == key) {
            let n = n.parse::<i64>().unwrap_or(i64::MAX);
            let e = top.entry(kind.to_string()).or_insert(0);
            *e = (*e).max(n);
        }
    };
    for rec in records {
        if let Some(Value::Scalar(Scalar::Text(id))) = records::plain_get(rec, "id") {
            count(id);
        }
    }
    retired.iter().for_each(|id| count(id));
    top
}

fn text_of<'a>(rec: &'a PlainRecord, key: &str) -> Option<&'a str> {
    records::plain_get(rec, key).and_then(Value::as_text)
}

fn same_point(
    rec: &PlainRecord,
    figure: (&str, &str),
    text_field: &str,
    text: &str,
    x: (&str, f64),
    y: (&str, f64),
) -> bool {
    let figure_ok = match records::plain_get(rec, "figure") {
        Some(Value::Map(m)) => {
            m.len() == 2
                && m.iter().any(|(k, v)| k == "name" && *v == Scalar::Text(figure.0.to_string()))
                && m.iter().any(|(k, v)| k == "file" && *v == Scalar::Text(figure.1.to_string()))
        }
        _ => false,
    };
    let value = |name: &str| match records::plain_get(rec, name) {
        Some(v @ Value::Map(_)) => quantity_value(Some(v)),
        _ => None,
    };
    figure_ok
        && text_of(rec, text_field) == Some(text)
        && value(x.0).is_some_and(|v| close(v, x.1))
        && value(y.0).is_some_and(|v| close(v, y.1))
}

/// `format(x, '.<p>g')`: p significant digits, trailing zeros dropped, scientific notation for an
/// exponent below -4 or at least p.
pub fn fmt_g(x: f64, p: usize) -> String {
    let p = p.max(1);
    if x == 0.0 {
        return if x.is_sign_negative() { "-0" } else { "0" }.into();
    }
    let trim = |s: &str| {
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            s.to_string()
        }
    };
    let sci = format!("{:.*e}", p - 1, x);
    let (mant, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    if exp < -4 || exp >= p as i32 {
        format!("{}e{}{:02}", trim(mant), if exp < 0 { '-' } else { '+' }, exp.abs())
    } else {
        trim(&format!("{:.*}", (p as i32 - 1 - exp) as usize, x))
    }
}

fn quantity(value: Scalar, unit: &str) -> Value {
    Value::Map(vec![("value".into(), value), ("unit".into(), Scalar::Text(unit.into()))])
}

/// Append one record per point of `points` (the datasets to import) to `doc`, as the export `file`
/// of the figure `figure_name`; returns `(added, skipped)`. A point already in `doc` (same figure
/// file, text, x and y) is skipped, so an import can be repeated; a new record takes the next free
/// number of its type, above the records of `doc` and the retired IDs of `o`. A point read within [`SNAP_FRACTION`] of the range of x of one of `o.snap_x`
/// is recorded at that value, with a note.
pub fn append_points(doc: &mut PlainDoc, file: &str, figure_name: &str, points: &Points, o: &Import) -> (usize, usize) {
    let (y_name, text_field) = type_fields(o.kind).unwrap_or(("g", "species"));
    let mut numbers = top_numbers(&doc.records, o.retired, o.key);
    let tol = SNAP_FRACTION * x_span(points);
    let (mut added, mut skipped) = (0, 0);
    for (dataset, pts) in points {
        let label = o.text.unwrap_or(dataset);
        for &(x_read, y) in pts {
            // the value of `--snap-x` (a float), else the point as read
            let snapped = o.snap_x.iter().find(|v| (x_read.value() - **v).abs() <= tol);
            let x = snapped.map_or(x_read, |v| Num::Float(*v));
            if doc.records.iter().any(|r| {
                same_point(r, (figure_name, file), text_field, label, (o.x_name, x.value()), (y_name, y.value()))
            }) {
                skipped += 1;
                continue;
            }
            let n = numbers.entry(o.kind.to_string()).or_insert(0);
            *n += 1;
            let mut rec: PlainRecord = vec![
                ("id".into(), Value::Scalar(Scalar::Text(format!("{}#{}-{n}", o.key, o.kind)))),
                ("type".into(), Value::Scalar(Scalar::Text(o.kind.into()))),
                ("page".into(), Value::Scalar(Scalar::Int(o.page.to_string()))),
            ];
            if o.source != "main" {
                rec.push(("source".into(), Value::Scalar(Scalar::Text(o.source.into()))));
            }
            rec.push((
                "figure".into(),
                Value::Map(vec![
                    ("name".into(), Scalar::Text(figure_name.into())),
                    ("file".into(), Scalar::Text(file.into())),
                ]),
            ));
            rec.push((text_field.into(), Value::Scalar(Scalar::Text(label.into()))));
            rec.push((y_name.into(), quantity(y.scalar(), o.y_unit)));
            rec.push((o.x_name.into(), quantity(x.scalar(), o.x_unit)));
            let mut notes: Vec<String> = o.note.map(String::from).into_iter().collect();
            if !close(x.value(), x_read.value()) {
                // float noise (2000.0000000000002) is snapped silently
                notes.push(format!(
                    "{} read as {} {}, snapped to {}",
                    o.x_name,
                    fmt_g(x_read.value(), 4),
                    o.x_unit,
                    fmt_g(x.value(), 6)
                ));
            }
            if !notes.is_empty() {
                rec.push(("note".into(), Value::Scalar(Scalar::Text(notes.join("; ")))));
            }
            doc.records.push(rec);
            added += 1;
        }
    }
    (added, skipped)
}

/// Page numbers of the markers of a `.lite.md` text, for the page check of the new records.
pub fn pages_of(lite: &str) -> std::collections::BTreeSet<i64> {
    marker_pages(lite).into_iter().filter_map(|p| i64::try_from(p).ok()).collect()
}

#[cfg(test)]
#[allow(clippy::approx_constant)] // 2.7183 is a test value, not e
mod tests {
    use super::*;
    use crate::source::MemSource;

    const WPD: &str = r#"{"version": [4, 2], "axesColl": [{"name": "XY"}], "datasetColl": [
      {"name": "OH", "data": [{"x": 1.0, "value": [0, 0.3]}, {"value": [4.2341567, 2.7183]}, {"value": [10, 4.5]}]},
      {"name": "H2O2", "data": [{"value": [2, 1.1]}]},
      {"name": "Unused", "data": []}]}"#;
    const CSV: &str = "PFOS,,PFBS,\nX,Y,X,Y\n-2.6,3853.4,-2.6,53.6\n498.0,1955.3,499.3,63.0\n2000.0,466.6,,\n";

    fn f(x: f64) -> Num {
        Num::Float(x)
    }

    // test_read_wpd_returns_calibrated_points_per_dataset
    #[test]
    fn read_wpd_returns_calibrated_points_per_dataset() {
        let want: Points = vec![
            ("OH".into(), vec![(Num::Int(0), f(0.3)), (f(4.2341567), f(2.7183)), (Num::Int(10), f(4.5))]),
            ("H2O2".into(), vec![(Num::Int(2), f(1.1))]),
        ];
        assert_eq!(read_wpd(WPD).unwrap(), want); // the empty dataset is dropped
    }

    // test_read_wpd_rejects
    #[test]
    fn read_wpd_rejects() {
        for (text, message) in [
            ("{", "not valid JSON"),
            ("[]", "not a WebPlotDigitizer export"),
            (r#"{"datasetColl": []}"#, "no axis calibration"),
            (r#"{"axesColl": [], "datasetColl": []}"#, "no axis calibration"),
            (r#"{"axesColl": [{}]}"#, "no datasetColl"),
            (r#"{"axesColl": [{}], "datasetColl": [{"data": []}]}"#, "has no name"),
            (r#"{"axesColl": [{}], "datasetColl": [{"name": "a", "data": [{"value": [1]}]}]}"#, "two finite numbers"),
            (
                r#"{"axesColl": [{}], "datasetColl": [{"name": "a", "data": [{"value": [1, null]}]}]}"#,
                "two finite numbers",
            ),
            (
                r#"{"axesColl": [{}], "datasetColl": [{"name": "a", "data": []}, {"name": "a", "data": []}]}"#,
                "two datasets are named 'a'",
            ),
        ] {
            let e = read_wpd(text).unwrap_err();
            assert!(e.contains(message), "{text}: {e}");
        }
    }

    // test_read_wpd_csv_returns_points_per_dataset
    #[test]
    fn read_wpd_csv_returns_points_per_dataset() {
        let want: Points = vec![
            ("PFOS".into(), vec![(f(-2.6), f(3853.4)), (f(498.0), f(1955.3)), (f(2000.0), f(466.6))]),
            ("PFBS".into(), vec![(f(-2.6), f(53.6)), (f(499.3), f(63.0))]),
        ];
        assert_eq!(read_wpd_csv(&format!("\u{feff}{CSV}")).unwrap(), want);
        assert_eq!(
            read_wpd_csv("A,,B,,\nX,Y,X,Y,\n1,2,,,\n").unwrap(),
            vec![("A".to_string(), vec![(f(1.0), f(2.0))])]
        ); // trailing comma, empty B
        assert_eq!(read_wpd_csv("A,,B,\r\nX,Y,X,Y\r\n1,2,3,4\r\n").unwrap().len(), 2); // CRLF
        assert_eq!(read_wpd_csv("\"A\",\nX,Y\n1,2\n").unwrap()[0].0, "A"); // a quoted cell
    }

    // test_read_wpd_csv_rejects
    #[test]
    fn read_wpd_csv_rejects() {
        for (text, message) in [
            ("A,\n", "needs a row of dataset names"),
            ("A,B\nX,Y\n1,2\n", "each dataset name sits above its X column"),
            (",,A,\nX,Y,X,Y\n", "each dataset name sits above its X column"),
            ("A,\nY,X\n1,2\n", "must read X, Y"),
            ("A,,A,\nX,Y,X,Y\n", "two datasets are named 'A'"),
            ("A,\nX,Y\n1,\n", "must both be numbers"),
            ("A,\nX,Y\n1,inf\n", "must be finite"),
            ("A,,\nX,Y,\n1,2,3\n", "two columns"),
        ] {
            let e = read_wpd_csv(text).unwrap_err();
            assert!(e.contains(message), "{text:?}: {e}");
        }
    }

    #[test]
    fn read_points_goes_by_the_extension() {
        assert!(read_points("a.csv", CSV).is_ok() && read_points("a.CSV", CSV).is_ok());
        assert!(read_points("a.json", CSV).unwrap_err().contains("not valid JSON"));
    }

    #[test]
    fn fmt_g_is_python_g() {
        for (x, p, want) in [
            (-2.6, 4, "-2.6"),
            (0.0, 4, "0"),
            (498.0, 4, "498"),
            (499.3, 4, "499.3"),
            (4.2341567, 4, "4.234"),
            (2002.6, 4, "2003"),
            (12345.678, 4, "1.235e+04"),
            (0.0001234, 4, "0.0001234"),
            (0.00001234, 4, "1.234e-05"),
            (9.9996, 4, "10"),
            (500.0, 6, "500"),
            (1e6, 6, "1e+06"),
            (123456.0, 6, "123456"),
        ] {
            assert_eq!(fmt_g(x, p), want, "{x} .{p}g");
        }
    }

    fn opts<'a>(kind: &'a str, x_name: &'a str, snap: &'a [f64]) -> Import<'a> {
        Import {
            key: "K_1",
            page: 2,
            kind,
            x_name,
            x_unit: "kGy",
            y_unit: "ng",
            source: "main",
            text: None,
            note: None,
            snap_x: snap,
            retired: &[],
        }
    }

    fn empty() -> PlainDoc {
        PlainDoc { schema_version: Some(2), records: vec![] }
    }

    fn doc_of(d: &PlainDoc) -> records::Doc {
        let text = records::dump(d).unwrap();
        let (doc, errors) = records::parse(&text);
        assert!(errors.is_empty(), "{errors:?}");
        doc
    }

    // test_csv_import_writes_amount_records; test_ids_continue_after_existing_records
    #[test]
    fn import_appends_records_with_the_next_ids() {
        let points = read_wpd_csv(CSV).unwrap();
        let mut doc = empty();
        assert_eq!(append_points(&mut doc, "fig-35.csv", "Fig. 35", &points, &opts("amount", "dose", &[])), (5, 0));
        let text = records::dump(&doc).unwrap();
        assert!(text.starts_with(
            "schema_version: 2\nrecords:\n  - id: \"K_1#amount-1\"\n    type: \"amount\"\n    page: 2\n    figure: {name: \"Fig. 35\", file: \"fig-35.csv\"}\n    species: \"PFOS\"\n    amount: {value: 3853.4, unit: \"ng\"}\n    dose: {value: -2.6, unit: \"kGy\"}\n"
        ), "{text}");
        assert!(!text.contains("note:") && !text.contains("verified"));
        // an existing retired number is never reused; other types and other keys do not count
        let (existing, _) = records::parse(
            "schema_version: 2\nrecords:\n  - id: K_1#amount-7\n    type: amount\n    page: 1\n    species: \"X\"\n    amount: {value: 1, unit: \"u\"}\n  - id: K_1#rate-2\n    type: rate\n    page: 1\n    reaction: \"A + B -> C\"\n    k: {value: 1, unit: \"u\"}\n",
        );
        let mut doc = existing.plain();
        append_points(&mut doc, "fig-35.csv", "Fig. 35", &points, &opts("amount", "dose", &[]));
        let ids: Vec<String> = doc.records.iter().map(|r| text_of(r, "id").unwrap().to_string()).collect();
        assert_eq!(ids[2..], ["K_1#amount-8", "K_1#amount-9", "K_1#amount-10", "K_1#amount-11", "K_1#amount-12"]);
    }

    #[test]
    fn retired_numbers_are_not_taken_again() {
        let points = read_wpd(WPD).unwrap();
        let retired: Vec<String> =
            ["K_1#gvalue-3", "K_1#gvalue-9", "K_1#rate-4", "Other_1#gvalue-20"].map(String::from).to_vec();
        let mut doc = empty();
        let o = Import { retired: &retired, ..opts("gvalue", "dose", &[]) };
        append_points(&mut doc, "fig-1.json", "fig-1", &points, &o);
        let ids: Vec<&str> = doc.records.iter().map(|r| text_of(r, "id").unwrap()).collect();
        // above the retired 9 (not the retired 3, nor the other key's 20, nor the rate's 4)
        assert_eq!(ids, ["K_1#gvalue-10", "K_1#gvalue-11", "K_1#gvalue-12", "K_1#gvalue-13"]);
    }

    // test_import_twice_adds_nothing
    #[test]
    fn import_twice_adds_nothing() {
        let points = read_wpd(WPD).unwrap();
        let mut doc = empty();
        assert_eq!(append_points(&mut doc, "fig-1.json", "fig-1", &points, &opts("gvalue", "dose", &[])), (4, 0));
        let before = records::dump(&doc).unwrap();
        assert_eq!(append_points(&mut doc, "fig-1.json", "fig-1", &points, &opts("gvalue", "dose", &[])), (0, 4));
        assert_eq!(records::dump(&doc).unwrap(), before);
        // another figure is another point
        assert_eq!(append_points(&mut doc, "fig-1.json", "Fig. 2", &points, &opts("gvalue", "dose", &[])).0, 4);
    }

    // test_import_appends_canonical_unverified_records: the values keep their JSON type
    #[test]
    fn json_integers_stay_integers_and_other_types_use_their_own_quantity() {
        let points = read_wpd(WPD).unwrap();
        let mut doc = empty();
        let o = Import { text: Some("A + B -> C"), ..opts("rate", "time", &[]) };
        append_points(&mut doc, "fig-1.json", "fig-1", &vec![points[1].clone()], &o);
        let text = records::dump(&doc).unwrap();
        assert!(
            text.contains(
                "reaction: \"A + B -> C\"\n    k: {value: 1.1, unit: \"ng\"}\n    time: {value: 2, unit: \"kGy\"}\n"
            ),
            "{text}"
        );
        assert!(text.contains("\"K_1#rate-1\""));
    }

    // test_options_figure_dataset_species_source_note
    #[test]
    fn source_note_and_text_are_written() {
        let points = read_wpd(WPD).unwrap();
        let mut doc = empty();
        let o = Import {
            source: "si",
            note: Some("read-off +-2 %"),
            text: Some("OH radical"),
            ..opts("gvalue", "dose", &[])
        };
        append_points(&mut doc, "fig-1.json", "Fig. 35", &vec![points[0].clone()], &o);
        let text = records::dump(&doc).unwrap();
        assert_eq!(text.matches("source: \"si\"").count(), 3);
        assert_eq!(text.matches("species: \"OH radical\"").count(), 3);
        assert_eq!(text.matches("note: \"read-off +-2 %\"").count(), 3);
    }

    // test_snap_x_moves_near_points_and_notes_it
    #[test]
    fn snap_x_moves_near_points_and_notes_it() {
        let points = read_wpd_csv(CSV).unwrap();
        let mut doc = empty();
        let o = Import { note: Some("PA water"), ..opts("amount", "dose", &[0.0, 500.0]) };
        append_points(&mut doc, "fig-35.csv", "Fig. 35", &points, &o);
        let xs: Vec<f64> = doc.records.iter().map(|r| quantity_value(records::plain_get(r, "dose")).unwrap()).collect();
        assert_eq!(xs, [0.0, 500.0, 2000.0, 0.0, 500.0]); // 499.3 is within 1 % of 2002.6
        assert_eq!(text_of(&doc.records[0], "note"), Some("PA water; dose read as -2.6 kGy, snapped to 0"));
        assert_eq!(text_of(&doc.records[2], "note"), Some("PA water"));
        // a snapped value is written as the float given
        assert!(records::dump(&doc).unwrap().contains("dose: {value: 0.0, unit: \"kGy\"}"));
        assert_eq!(append_points(&mut doc, "fig-35.csv", "Fig. 35", &points, &o), (0, 5));
        // repeat: nothing added
    }

    // test_snap_x_leaves_far_points_and_check_rejects_a_far_x
    #[test]
    fn snap_x_leaves_far_points() {
        let points = read_wpd_csv(CSV).unwrap();
        let mut doc = empty();
        append_points(&mut doc, "fig-35.csv", "Fig. 35", &points, &opts("amount", "dose", &[100.0]));
        let xs: Vec<f64> = doc.records.iter().map(|r| quantity_value(records::plain_get(r, "dose")).unwrap()).collect();
        assert_eq!(xs[..2], [-2.6, 498.0]);
    }

    fn base(file: &str, content: &str, doc: &PlainDoc) -> (MemSource, records::Doc) {
        let mut src = MemSource::new();
        src.insert(&format!("papers/P/digitised/{file}"), content);
        (src, doc_of(doc))
    }

    fn imported(file: &str, content: &str, kind: &str, x: &str, only: Option<&str>) -> (MemSource, records::Doc) {
        let mut points = read_points(file, content).unwrap();
        if let Some(o) = only {
            points.retain(|(n, _)| n == o);
        }
        let mut doc = empty();
        append_points(&mut doc, file, "Fig", &points, &opts(kind, x, &[]));
        base(file, content, &doc)
    }

    // test_import_appends_canonical_unverified_records (check part)
    // scenario: figure-digitisation/Imported file checks clean
    #[test]
    fn an_imported_file_checks_clean() {
        let (src, doc) = imported("fig-1.json", WPD, "gvalue", "dose", None);
        assert_eq!(digitised_errors(&src, "P", &doc), Vec::<String>::new());
        let (src, doc) = imported("fig-35.csv", CSV, "amount", "dose", None);
        assert_eq!(digitised_errors(&src, "P", &doc), Vec::<String>::new());
    }

    // test_check_fails_when_the_file_is_missing
    // scenario: figure-digitisation/Missing file is one error per record
    #[test]
    fn check_fails_when_the_file_is_missing() {
        let (_, doc) = imported("fig-1.json", WPD, "gvalue", "dose", None);
        let errors = digitised_errors(&MemSource::new(), "P", &doc);
        assert_eq!(errors.len(), 4);
        assert!(errors.iter().all(|e| e.contains("missing file digitised/fig-1.json")), "{errors:?}");
        assert!(errors[0].starts_with("line 6: K_1#gvalue-1: "), "{errors:?}"); // the line of its `figure`
    }

    // test_check_fails_when_no_point_matches
    // scenario: figure-digitisation/Moved point is reported
    #[test]
    fn check_fails_when_no_point_matches() {
        let (_, doc) = imported("fig-1.json", WPD, "gvalue", "dose", Some("OH"));
        let moved = WPD.replace("[4.2341567, 2.7183]", "[4.2341567, 2.72]").replace("[10, 4.5]", "[10.5, 4.5]");
        let (src, _) = base("fig-1.json", &moved, &empty());
        let errors = digitised_errors(&src, "P", &doc);
        assert_eq!(errors.len(), 2, "{errors:?}"); // y moved; x moved beyond 1 % of the x range
        assert!(
            errors[0].contains("gvalue-2")
                && errors[0]
                    .contains("no point of digitised/fig-1.json matches g 2.7183 with a condition of 4.2341567"),
            "{errors:?}"
        );
        assert!(errors[1].contains("gvalue-3"));
    }

    // test_check_y_tolerance_is_relative_1e_6
    // scenario: figure-digitisation/Tolerance is relative
    #[test]
    fn check_y_tolerance_is_relative_1e_6() {
        let (_, doc) = imported("fig-1.json", WPD, "gvalue", "dose", Some("OH"));
        let tweak = |dx: &str, dy: &str| WPD.replace("[4.2341567, 2.7183]", &format!("[{dx}, {dy}]"));
        let (src, _) = base("fig-1.json", &tweak("4.23415881", "2.71829864"), &empty()); // both moved by 5e-7 relative
        assert_eq!(digitised_errors(&src, "P", &doc), Vec::<String>::new());
        let (src, _) = base("fig-1.json", &tweak("4.2341567", "2.71831359"), &empty()); // y moved by 5e-6 relative
        assert_eq!(digitised_errors(&src, "P", &doc).len(), 1);
    }

    // test_check_fails_on_an_uncalibrated_file
    // scenario: figure-digitisation/Uncalibrated file is reported
    #[test]
    fn check_fails_on_an_uncalibrated_file() {
        let (_, doc) = imported("fig-1.json", WPD, "gvalue", "dose", Some("OH"));
        let (src, _) = base("fig-1.json", &WPD.replace(r#"[{"name": "XY"}]"#, "[]"), &empty());
        let errors = digitised_errors(&src, "P", &doc);
        assert!(!errors.is_empty() && errors.iter().all(|e| e.contains("no axis calibration")), "{errors:?}");
    }

    // test_check_needs_a_value_and_an_x_condition
    #[test]
    fn check_needs_a_value_and_an_x_condition() {
        let mut src = MemSource::new();
        src.insert("papers/P/digitised/fig-1.json", WPD);
        let head = "schema_version: 2\nrecords:\n  - id: K_1#TYPE-1\n    type: TYPE\n    page: 2\n    figure: {name: \"Fig. 1\", file: \"fig-1.json\"}\n";
        let check = |tail: &str, kind: &str| {
            digitised_errors(&src, "P", &records::parse(&(head.replace("TYPE", kind) + tail)).0)
        };
        assert!(check("    statement: \"A claim.\"\n    dose: {value: 2, unit: Gy}\n", "finding")[0]
            .contains("needs a value to match"));
        assert!(check("    species: OH\n    g: {value: 0.3, unit: u}\n", "gvalue")[0]
            .contains("needs its x value in a condition"));
        assert_eq!(
            check("    species: OH\n    g: {value: 0.3, unit: u}\n    dose: {value: 0, unit: Gy}\n", "gvalue"),
            Vec::<String>::new()
        );
        assert!(
            check("    particle: e-\n    dose: {value: 0, unit: Gy}\n", "beam")[0].contains("needs its energy value")
        );
    }

    // test_records_without_figure_are_not_looked_up
    #[test]
    fn records_without_figure_are_not_looked_up() {
        let doc = records::parse("schema_version: 2\nrecords:\n  - id: K_1#finding-1\n    type: finding\n    page: 2\n    statement: \"A claim.\"\n").0;
        assert_eq!(digitised_errors(&MemSource::new(), "P", &doc), Vec::<String>::new());
    }

    // test_snap_x_leaves_far_points_and_check_rejects_a_far_x (check part)
    #[test]
    fn check_rejects_an_x_beyond_the_snap_room() {
        let points = read_wpd_csv(CSV).unwrap();
        let mut doc = empty();
        append_points(&mut doc, "fig-35.csv", "Fig. 35", &points, &opts("amount", "dose", &[100.0]));
        doc.records[1].iter_mut().find(|(k, _)| k == "dose").unwrap().1 = quantity(Scalar::Int("520".into()), "kGy");
        let (src, doc) = base("fig-35.csv", CSV, &doc);
        let errors = digitised_errors(&src, "P", &doc);
        assert!(errors.len() == 1 && errors[0].contains("amount-2"), "{errors:?}");
    }
}
