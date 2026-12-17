//! `merlit digitise`: import WebPlotDigitizer curve points into a paper's records.yaml as
//! digitised records (digitise.py, ported). The check of the digitised records against their files
//! is the base check's (`merlit check`, through `merlit_core::digitise::digitised_errors`).
//!
//! Each export is copied to `papers/<folder>/digitised/<its file name>` (an existing file with other
//! content is refused without `--force`) and every point of its datasets becomes one record appended
//! to the paper's records.yaml, rewritten in canonical form (so its comments are lost); records that
//! already hold the same figure file, dataset text and point are skipped, so an import can be
//! repeated. Nothing is written when anything is wrong. The records and the number formats live in
//! `merlit_core::digitise`. A new record is numbered above the paper's retired IDs too (the
//! `retired:` list of its `figures.yaml`), and `merlit figures import` shares the loading and
//! the validation of the document ([`load_doc`], [`checked_text`]).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use merlit_core::digitise::{self as core, Import, Points};
use merlit_core::records::{self, PlainDoc};

use crate::build::{card_folders, card_key, load_records, paper_file};

/// The options of an import.
pub struct Args {
    /// A paper folder under `papers/`, or its card key.
    pub folder: String,
    pub files: Vec<PathBuf>,
    pub page: i64,
    pub kind: String,
    pub x_name: String,
    pub x_unit: String,
    pub y_unit: String,
    pub figure: Option<String>,
    pub source: String,
    pub datasets: Vec<String>,
    pub species: Option<String>,
    pub reaction: Option<String>,
    pub particle: Option<String>,
    pub note: Option<String>,
    pub snap_x: Vec<f64>,
    pub force: bool,
}

/// Why an import did not happen: a usage error (exit 2) or a refusal (exit 1).
#[derive(Debug)]
pub enum Error {
    Usage(String),
    Failed(String),
}

fn failed<T>(message: impl Into<String>) -> Result<T, Error> {
    Err(Error::Failed(message.into()))
}

/// check.py `paper_by_key`: the folder of `papers/` that `paper` names, as a folder name or a card key.
pub fn paper_by_key(root: &Path, paper: &str) -> Option<String> {
    if root.join("papers").join(paper).is_dir() {
        return Some(paper.to_string());
    }
    card_folders(root).into_iter().find(|f| card_key(root, f).as_deref() == Some(paper))
}

/// `^[^/\\\s.][^/\\\s]*\.(json|csv)$`: a plain file name of a WPD export, without spaces.
fn plain_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".json").or_else(|| name.strip_suffix(".csv")) else {
        return false;
    };
    let bad = |c: char| c == '/' || c == '\\' || c.is_whitespace();
    stem.chars().next().is_some_and(|c| c != '.' && !bad(c)) && !stem.chars().any(bad)
}

/// The paper's records.yaml as a plain document: an empty one when there is no file. Err for a file
/// that does not parse or is not the current schema.
pub fn load_doc(root: &Path, folder: &str) -> Result<PlainDoc, String> {
    match load_records(root, folder) {
        None => Ok(PlainDoc { schema_version: Some(records::SCHEMA_VERSION), records: Vec::new() }),
        Some((_, errors)) if !errors.is_empty() => {
            Err(format!("records.yaml does not parse:\n  {}", errors.join("\n  ")))
        }
        Some((parsed, _)) => match parsed.schema_version {
            Some(v) if v == records::SCHEMA_VERSION => Ok(parsed.plain()),
            other => {
                let v = other.map_or_else(|| "None".to_string(), |v| v.to_string());
                Err(format!("records.yaml is schema {v}: run `merlit build migrate` first"))
            }
        },
    }
}

/// The page markers of the paper's texts: the main text's (None when it has no `.lite.md`) and the
/// supplement's (empty when it has none).
pub fn paper_pages(root: &Path, folder: &str) -> (Option<BTreeSet<i64>>, BTreeSet<i64>) {
    let pages = |name: String| {
        let path = paper_file(root, folder, &name);
        path.is_file().then(|| core::pages_of(&String::from_utf8_lossy(&fs::read(path).unwrap_or_default())))
    };
    (pages(format!("{folder}.lite.md")), pages(format!("{folder}.si.lite.md")).unwrap_or_default())
}

/// The canonical text of `doc` (a paper's records.yaml about to be written), once it is valid for
/// the paper `key` with the page markers of its texts; Err names the invalid records.
pub fn checked_text(root: &Path, folder: &str, key: &str, doc: &PlainDoc) -> Result<String, String> {
    let text = records::dump(doc)?;
    let (parsed, mut errors) = records::parse(&text);
    if errors.is_empty() {
        let (main, si) = paper_pages(root, folder);
        errors = records::validate(&parsed, Some(key), main.as_ref(), Some(&si));
    }
    if errors.is_empty() {
        Ok(text)
    } else {
        Err(format!("the new records are invalid, nothing written:\n  {}", errors.join("\n  ")))
    }
}

/// Import the exports of `a` into the paper; returns `(added, skipped)`.
pub fn run(root: &Path, a: &Args) -> Result<(usize, usize), Error> {
    let Some(folder) = paper_by_key(root, &a.folder) else {
        return Err(Error::Usage(format!("no paper folder or key {} in papers/", a.folder)));
    };
    let Some((_, text_field)) = core::type_fields(&a.kind) else {
        return Err(Error::Usage(format!("--type must be one of {}", core::TYPES.join(", "))));
    };
    let options = [("species", &a.species), ("reaction", &a.reaction), ("particle", &a.particle)];
    if let Some((name, _)) = options.iter().find(|(name, v)| v.is_some() && *name != text_field) {
        return Err(Error::Usage(format!("--{name} does not go with --type {}", a.kind)));
    }
    let text = options.iter().find(|(name, _)| *name == text_field).and_then(|(_, v)| v.as_deref());
    if !records::CONDITIONS.contains(&a.x_name.as_str()) {
        return failed(format!("--x must be one of {}", records::CONDITIONS.join(", ")));
    }
    if a.figure.is_some() && a.files.len() > 1 {
        return failed("--figure names one figure: import one file per call");
    }
    let card = paper_file(root, &folder, "card.md");
    let Some(key) = card_key(root, &folder) else {
        return failed(format!("{}: no card key", card.display()));
    };
    let mut doc = load_doc(root, &folder).map_err(Error::Failed)?;
    let retired = crate::figures::retired(root, &folder, &key).map_err(Error::Failed)?;

    let (mut copies, mut added, mut skipped): (Vec<(PathBuf, Vec<u8>)>, usize, usize) = (Vec::new(), 0, 0);
    for src in &a.files {
        let shown = src.display();
        let raw = fs::read(src).map_err(|e| Error::Failed(format!("{shown}: {e}")))?;
        let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let content =
            String::from_utf8(raw.clone()).map_err(|_| Error::Failed(format!("{shown}: not valid UTF-8 text")))?;
        let mut points: Points =
            core::read_points(&name, &content).map_err(|e| Error::Failed(format!("{shown}: {e}")))?;
        if !a.datasets.is_empty() {
            let missing: Vec<&str> =
                a.datasets.iter().filter(|d| !points.iter().any(|(n, _)| n == *d)).map(String::as_str).collect();
            if !missing.is_empty() {
                let found: Vec<&str> = points.iter().map(|(n, _)| n.as_str()).collect();
                let found = if found.is_empty() { "none".to_string() } else { found.join(", ") };
                return failed(format!(
                    "{shown}: no dataset with points named {} (found: {found})",
                    missing.join(", ")
                ));
            }
            points.retain(|(n, _)| a.datasets.contains(n));
        }
        if points.is_empty() {
            return failed(format!("{shown}: no dataset holds a point"));
        }
        if !plain_name(&name) {
            return failed(format!(
                "{shown}: the file name must be a plain name ending in .json or .csv, without spaces"
            ));
        }
        let target = paper_file(root, &folder, core::DIGITISED_DIR).join(&name);
        let existing = if target.is_file() { fs::read(&target).ok() } else { None };
        match existing {
            Some(old) if old != raw && !a.force => {
                return failed(format!("{} exists with other content (use --force to replace it)", target.display()));
            }
            Some(old) if old == raw => {}
            _ => copies.push((target, raw)),
        }
        let stem = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let import = Import {
            key: &key,
            page: a.page,
            kind: &a.kind,
            x_name: &a.x_name,
            x_unit: &a.x_unit,
            y_unit: &a.y_unit,
            source: &a.source,
            text,
            note: a.note.as_deref(),
            snap_x: &a.snap_x,
            retired: &retired,
        };
        let (n_added, n_skipped) =
            core::append_points(&mut doc, &name, a.figure.as_deref().unwrap_or(&stem), &points, &import);
        added += n_added;
        skipped += n_skipped;
    }
    // validate what would be written, with the page markers of the paper's texts
    let text_out = checked_text(root, &folder, &key, &doc).map_err(Error::Failed)?;
    for (target, raw) in &copies {
        if let Some(dir) = target.parent() {
            fs::create_dir_all(dir).map_err(|e| Error::Failed(format!("{}: {e}", dir.display())))?;
        }
        fs::write(target, raw).map_err(|e| Error::Failed(format!("{}: {e}", target.display())))?;
    }
    let path = paper_file(root, &folder, records::RECORDS_NAME);
    fs::write(&path, text_out).map_err(|e| Error::Failed(format!("{}: {e}", path.display())))?;
    Ok((added, skipped))
}

/// The message `run` prints on success.
pub fn summary(added: usize, skipped: usize) -> String {
    format!(
        "added {added} record(s), skipped {skipped} already present; none is verified (set `verified` by hand after checking the calibration overlay against the PDF figure)"
    )
}
