//! `merlit records validate FILE...` and `merlit records parse [FILE|-]`: a paper's
//! `records.yaml` checked against the schema, or parsed for a script (the batch launcher compares
//! the verified records of a candidate commit with its parent's). Formerly `tools/base/records.py`
//! (its command line and `parse_records`); the parser and the schema are the core's
//! (`merlit_core::records`).

use std::io::{Read, Write};
use std::path::Path;

use merlit_core::pytext::{float_repr, json_str};
use merlit_core::records::{self, Scalar, Value};

/// A file as UTF-8 text; Err is why it does not read.
fn read_text(path: &Path) -> Result<String, String> {
    let bytes = if path == Path::new("-") {
        let mut b = Vec::new();
        std::io::stdin().read_to_end(&mut b).map_err(|e| format!("cannot read standard input ({e})"))?;
        b
    } else {
        std::fs::read(path).map_err(|e| format!("cannot read it ({e})"))?
    };
    String::from_utf8(bytes).map_err(|_| "not UTF-8 text".to_string())
}

/// records.py's command line: every file parsed and validated against the schema (without the card
/// key and the page markers, which `merlit check` adds); an `ERROR <file>: <error>` line per
/// error, nothing for a valid file. Exit 1 when a file has an error, else 0.
pub fn run_validate(files: &[std::path::PathBuf], out: &mut dyn Write) -> u8 {
    let mut status = 0;
    for path in files {
        let name = path.to_string_lossy();
        let errors = match read_text(path) {
            Err(e) => vec![e],
            Ok(text) => {
                let (doc, errors) = records::parse(&text);
                if errors.is_empty() {
                    records::validate(&doc, None, None, None)
                } else {
                    errors
                }
            }
        };
        for e in &errors {
            let _ = writeln!(out, "ERROR {name}: {e}");
        }
        if !errors.is_empty() {
            status = 1;
        }
    }
    status
}

fn scalar_json(s: &Scalar) -> String {
    match s {
        Scalar::Int(digits) => digits.clone(),
        Scalar::Float(f) if f.is_nan() => "NaN".into(),
        Scalar::Float(f) if f.is_infinite() => if *f > 0.0 { "Infinity" } else { "-Infinity" }.into(),
        Scalar::Float(f) => float_repr(*f),
        Scalar::Text(t) => json_str(t),
    }
}

fn value_json(v: &Value) -> String {
    match v {
        Value::Scalar(s) => scalar_json(s),
        Value::Map(entries) => format!(
            "{{{}}}",
            entries.iter().map(|(k, s)| format!("{}: {}", json_str(k), scalar_json(s))).collect::<Vec<_>>().join(", ")
        ),
    }
}

/// The parse of a records.yaml text as one JSON object: `{"errors": [...], "schema_version": N or
/// null, "records": [{"line": N, "fields": [[key, value], ...]}, ...]}`. A value is a string, a
/// number (an integer keeps all its digits) or an object (a flow map). Python's `json.loads` reads
/// it back as records.py's `parse_records` gave it.
pub fn parse_json(text: &str) -> String {
    let (doc, errors) = records::parse(text);
    let errors: Vec<String> = errors.iter().map(|e| json_str(e)).collect();
    let recs: Vec<String> = doc
        .records()
        .iter()
        .map(|r| {
            let fields: Vec<String> =
                r.fields().map(|(k, v)| format!("[{}, {}]", json_str(k), value_json(v))).collect();
            format!("{{\"line\": {}, \"fields\": [{}]}}", r.line, fields.join(", "))
        })
        .collect();
    let version = doc.schema_version.map_or("null".to_string(), |v| v.to_string());
    format!(
        "{{\"errors\": [{}], \"schema_version\": {version}, \"records\": [{}]}}",
        errors.join(", "),
        recs.join(", ")
    )
}

/// `merlit records parse [FILE|-]`: [`parse_json`] of the file (standard input for `-`), exit 0;
/// a file that does not read is an `error:` line on `err`, exit 1.
pub fn run_parse(path: &Path, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    match read_text(path) {
        Ok(text) => {
            let _ = writeln!(out, "{}", parse_json(&text));
            0
        }
        Err(e) => {
            let _ = writeln!(err, "error: {}: {e}", path.display());
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_json_reads_back_as_python_values() {
        let text = "schema_version: 2\nrecords:\n- id: K_2020#rate-1\n  type: rate\n  page: 3\n  k: {value: 1.5e10, unit: M-1 s-1}\n  verified: {date: 2026-01-02, page: 3}\n";
        let got: serde_json::Value = serde_json::from_str(&parse_json(text)).unwrap();
        assert_eq!(got["errors"], serde_json::json!([]));
        assert_eq!(got["schema_version"], 2);
        let fields = &got["records"][0]["fields"];
        assert_eq!(fields[0], serde_json::json!(["id", "K_2020#rate-1"]));
        assert_eq!(fields[2], serde_json::json!(["page", 3]));
        assert_eq!(fields[3], serde_json::json!(["k", {"value": 1.5e10, "unit": "M-1 s-1"}]));
        assert_eq!(fields[4][0], "verified");
        let bad: serde_json::Value = serde_json::from_str(&parse_json("records:\n- id: [x\n")).unwrap();
        assert!(!bad["errors"].as_array().unwrap().is_empty());
    }

    // scenario: records/Validate prints one line for each error
    #[test]
    fn validate_prints_one_line_per_error_and_nothing_for_a_valid_file() {
        let dir = std::env::temp_dir().join(format!("merlit-records-validate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("good.yaml");
        std::fs::write(&good, "schema_version: 2\nrecords: []\n").unwrap();
        let bad = dir.join("bad.yaml");
        std::fs::write(&bad, "schema_version: 1\nrecords: []\n").unwrap();
        let mut out = Vec::new();
        assert_eq!(run_validate(std::slice::from_ref(&good), &mut out), 0);
        assert!(out.is_empty());
        assert_eq!(run_validate(&[good, bad.clone()], &mut out), 1);
        let text = String::from_utf8(out).unwrap();
        assert_eq!(text.lines().count(), 1, "{text}");
        assert!(text.starts_with(&format!("ERROR {}: line 1: unsupported schema_version 1", bad.display())), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
