//! `merlit dedup records|match-text|match-identity|stored-copies`: the duplicate checks of the
//! base (rules: `merlit_core::dedup`), as JSON for outside callers; `merlit ingest scan` and
//! `merlit ocr` call the same functions in-process. Every answer is one JSON line.
//!
//! - `records [--papers DIR]`: the cards of the base as `[{key, folder, title, doi}]`.
//! - `match-text`: standard input `{"pages": [...], "records": [...]}` (the text of a PDF's first
//!   pages, page 1 first); answers `{"first_doi", "hits"}`.
//! - `match-identity`: standard input `{"doi", "titles": [...], "records": [...]}`; answers `{"hits"}`.
//! - `stored-copies PDF...`: `{pdf: paper folder}` for the PDFs with a byte-identical file in the
//!   `papers/<folder>/not_to_use/` of the Data root (only stored files of the same size are read).
//!
//! A hit is a record plus `reason` and `description` (the line the scan prints). The text layer of a
//! PDF is read by `crate::pdftext` (the core has no PDF reader).

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use merlit_core::dedup::{self, Record};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

const PAPERS_DIR: &str = "papers";

/// Sorted as Python's `sorted(Path)` does: case-insensitively on Windows.
fn sort_key(p: &Path) -> String {
    let s = p.to_string_lossy().into_owned();
    if cfg!(windows) {
        s.to_lowercase()
    } else {
        s
    }
}

pub fn record_json(r: &Record) -> Value {
    json!({"key": r.key, "folder": r.folder, "title": r.title, "doi": r.doi})
}

fn record_of(v: &Value) -> Result<Record, String> {
    let text = |name: &str| v.get(name).and_then(Value::as_str).map(String::from);
    Ok(Record {
        key: text("key"),
        folder: text("folder").ok_or("a record needs a folder")?,
        title: text("title").unwrap_or_default(),
        doi: text("doi"),
    })
}

fn records_of(input: &Value) -> Result<Vec<Record>, String> {
    input.get("records").and_then(Value::as_array).map_or(Ok(Vec::new()), |a| a.iter().map(record_of).collect())
}

fn strings_of(input: &Value, name: &str) -> Result<Vec<String>, String> {
    match input.get(name) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(a)) => {
            a.iter().map(|s| s.as_str().map(String::from).ok_or(format!("`{name}` holds a non-string"))).collect()
        }
        Some(_) => Err(format!("`{name}` must be a list of strings")),
    }
}

fn hits_json(hits: &[(Record, &str)]) -> Value {
    Value::Array(
        hits.iter()
            .map(|(r, why)| {
                let mut v = record_json(r);
                v["reason"] = json!(why);
                v["description"] = json!(dedup::describe(r, why));
                v
            })
            .collect(),
    )
}

/// One Record per card of a `papers/` folder, in folder order (a card with no title gives none).
pub fn base_records(papers: &Path) -> Vec<Record> {
    let mut cards: Vec<PathBuf> = std::fs::read_dir(papers)
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path().join("card.md")).filter(|p| p.is_file()).collect())
        .unwrap_or_default();
    cards.sort_by_key(|p| sort_key(p));
    cards
        .iter()
        .filter_map(|card| {
            let bytes = std::fs::read(card).ok()?;
            let folder = card.parent()?.file_name()?.to_string_lossy().into_owned();
            dedup::card_record(&String::from_utf8_lossy(&bytes), &folder)
        })
        .collect()
}

pub fn records(papers: &Path) -> Value {
    Value::Array(base_records(papers).iter().map(record_json).collect())
}

pub fn match_text(input: &str) -> Result<Value, String> {
    let input: Value = serde_json::from_str(input).map_err(|e| format!("standard input is not JSON: {e}"))?;
    let pages = strings_of(&input, "pages")?;
    let hits = dedup::match_text(&pages, &records_of(&input)?);
    Ok(json!({"first_doi": dedup::first_doi(&pages), "hits": hits_json(&hits)}))
}

pub fn match_identity(input: &str) -> Result<Value, String> {
    let input: Value = serde_json::from_str(input).map_err(|e| format!("standard input is not JSON: {e}"))?;
    let titles = strings_of(&input, "titles")?;
    let hits = dedup::match_identity(input.get("doi").and_then(Value::as_str), &titles, &records_of(&input)?);
    Ok(json!({"hits": hits_json(&hits)}))
}

pub(crate) fn digest(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut block = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut block)?;
        if n == 0 {
            return Ok(hasher.finalize().to_vec());
        }
        hasher.update(&block[..n]);
    }
}

pub(crate) fn io_message(e: &std::io::Error) -> String {
    // The reason alone, as Python's `strerror` has it ("Access is denied", no "(os error 5)").
    let text = e.to_string();
    text.split(" (os error").next().unwrap_or(&text).trim_end_matches('.').to_string()
}

/// `{pdf: paper folder}` for the PDFs with a byte-identical file in a paper's `not_to_use/` under
/// `root`. Only stored files of the same size are read.
pub fn stored_copies(pdfs: &[PathBuf], root: &Path) -> Result<Value, String> {
    let mut sizes: HashMap<u64, Vec<&PathBuf>> = HashMap::new();
    for pdf in pdfs {
        let size = std::fs::metadata(pdf).map_err(|e| io_message(&e))?.len();
        sizes.entry(size).or_default().push(pdf);
    }
    let mut kept: Vec<PathBuf> = Vec::new();
    if let Ok(papers) = std::fs::read_dir(root.join(PAPERS_DIR)) {
        for folder in papers.filter_map(|e| e.ok()).map(|e| e.path().join("not_to_use")) {
            let Ok(files) = std::fs::read_dir(&folder) else { continue };
            kept.extend(files.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| {
                p.is_file()
                    && p.extension()
                        .is_some_and(|x| if cfg!(windows) { x.eq_ignore_ascii_case("pdf") } else { x == "pdf" })
            }));
        }
    }
    kept.sort_by_key(|p| sort_key(p));
    let mut found: Map<String, Value> = Map::new();
    for stored in &kept {
        let size = std::fs::metadata(stored).map_err(|e| io_message(&e))?.len();
        let Some(same_size) = sizes.get(&size) else { continue };
        let want = digest(stored).map_err(|e| io_message(&e))?;
        for pdf in same_size {
            if digest(pdf).map_err(|e| io_message(&e))? == want {
                let folder = stored.parent().and_then(Path::parent).and_then(Path::file_name).unwrap_or_default();
                found.entry(pdf.to_string_lossy().into_owned()).or_insert_with(|| json!(folder.to_string_lossy()));
            }
        }
    }
    Ok(Value::Object(found))
}
