//! `literarthur build lite`: rebuild a paper's `.lite.md` (and its supplement's `.si.lite.md`) from
//! its raw OCR response, then apply its `corrections.yaml`. Ported from `tools/base/build.py lite`;
//! the text, the corrections and the rebuild decision are the core's (`literarthur_core::{lite,
//! corrections}`). The check of a paper's corrections is the base check's (`literarthur check`,
//! `literarthur_core::check`).
//!
//! The OCR response is `papers/<folder>/assets/ocr.json` (`ocr.si.json` for the SI). A paper's SI text is
//! rebuilt when it has one or an SI OCR response, and reported on its own line (`<folder> (SI)`).

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

use literarthur_core::corrections::{self, Correction};
use literarthur_core::lite::{self, Status};
use serde_json::Value;

/// The paper folder `root/papers/<folder>`, spelt as Python's `Path` spelt it in the messages: `.`
/// components dropped, separators the platform's.
pub fn paper_dir(root: &Path, folder: &str) -> PathBuf {
    let base: PathBuf = root.components().filter(|c| *c != Component::CurDir).collect();
    base.join("papers").join(folder)
}

/// The folder's `assets/ocr.json` (`assets/ocr.si.json` for the SI); None when it does not exist.
/// A Batch's Staging copy leaves the file out: it is then read from the source Data root
/// (`LITERARTHUR_SOURCE_DATA`), never written there.
pub fn ocr_json_path(root: &Path, folder: &str, si: bool) -> Option<PathBuf> {
    let path = paper_dir(root, folder).join("assets").join(lite::ocr_name(si));
    if path.is_file() {
        return Some(path);
    }
    let rel = Path::new("papers").join(folder).join("assets").join(lite::ocr_name(si));
    crate::dataroot::source_data().map(|source| source.join(rel)).filter(|p| p.is_file())
}

/// The paper has a supplement: an SI text, or an SI OCR response.
pub fn has_si(root: &Path, folder: &str) -> bool {
    paper_dir(root, folder).join(lite::lite_name(folder, true)).is_file() || ocr_json_path(root, folder, true).is_some()
}

fn read_text(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    String::from_utf8(bytes).map_err(|_| format!("{}: not UTF-8 text", path.display()))
}

/// The rebuilt text of an OCR response file before corrections, and the converter's warnings.
pub fn raw_lite(path: &Path, si: bool) -> Result<(String, Vec<String>), String> {
    let doc: Value = serde_json::from_str(&read_text(path)?).map_err(|e| format!("{}: not valid JSON ({e})", path.display()))?;
    lite::lite_text(&doc, si).map_err(|e| format!("{}: {e}", path.display()))
}

/// The paper's corrections (all of them, main and SI), or the errors of its `corrections.yaml`, each
/// prefixed with the file's path; no file is no correction. Err for a file that does not read.
pub fn load_corrections(root: &Path, folder: &str) -> Result<Result<Vec<Correction>, Vec<String>>, String> {
    let path = paper_dir(root, folder).join(corrections::NAME);
    if !path.is_file() {
        return Ok(Ok(Vec::new()));
    }
    let (entries, errors) = corrections::parse(&read_text(&path)?);
    if errors.is_empty() {
        Ok(Ok(entries))
    } else {
        Ok(Err(errors.iter().map(|e| format!("{}: {e}", path.display())).collect()))
    }
}

/// Rebuild one text of a paper (its SI text when `si`); writes it when the decision says so.
/// Returns the status and the lines printed under it; Err when a file does not read or write, or
/// the OCR response is not one.
pub fn rebuild_lite(root: &Path, folder: &str, force: bool, si: bool) -> Result<(Status, Vec<String>), String> {
    let Some(source) = ocr_json_path(root, folder, si) else {
        let ocr = lite::ocr_name(si);
        return Ok((Status::Skipped, vec![format!("no assets/{ocr}")]));
    };
    let (raw, warnings) = raw_lite(&source, si)?;
    let corrections = load_corrections(root, folder)?.map(|all| corrections::of_source(&all, si));
    let entries = corrections.as_ref().map(Vec::as_slice).map_err(Vec::as_slice);
    let path = paper_dir(root, folder).join(lite::lite_name(folder, si));
    let current = match path.is_file().then(|| read_text(&path)) {
        None => None,
        Some(Ok(text)) => Some(text),
        Some(Err(e)) => {
            // build.py read the text only once the corrections had applied: their problems first
            let blocked = lite::rebuild(Some(""), &raw, &warnings, entries, si, force);
            return if blocked.status == Status::Corrections { Ok((blocked.status, blocked.details)) } else { Err(e) };
        }
    };
    let done = lite::rebuild(current.as_deref(), &raw, &warnings, entries, si, force);
    if let Some(text) = &done.write {
        fs::write(&path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    }
    Ok((done.status, done.details))
}

/// What `literarthur build lite` rebuilds: one paper folder, or every folder with a card.
pub enum Target {
    Folder(String),
    All,
}

/// The folders of `root/papers` that hold a `card.md`, sorted by name.
fn all_folders(root: &Path) -> Result<Vec<String>, String> {
    let papers = paper_dir(root, "");
    let entries = fs::read_dir(&papers).map_err(|e| format!("cannot list {}: {e}", papers.display()))?;
    let mut out: Vec<String> = entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|f| papers.join(f).join("card.md").is_file())
        .collect();
    out.sort();
    Ok(out)
}

/// `literarthur build lite`: one line per text (`<status> <folder>[ (SI)]`, then its details
/// indented), then the counts. Exit 1 when a text differs, is skipped or has corrections that do not
/// apply, or on an error (printed on `err`; the run stops there); 0 otherwise.
pub fn run(root: &Path, target: &Target, force: bool, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let folders = match target {
        Target::Folder(f) => vec![f.clone()],
        Target::All => match all_folders(root) {
            Ok(f) => f,
            Err(e) => {
                let _ = writeln!(err, "error: {e}");
                return 1;
            }
        },
    };
    let mut counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    for folder in &folders {
        for si in [false, true] {
            if si && !has_si(root, folder) {
                continue;
            }
            let (status, details) = match rebuild_lite(root, folder, force, si) {
                Ok(done) => done,
                Err(e) => {
                    let _ = writeln!(err, "error: {e}");
                    return 1;
                }
            };
            *counts.entry(status.as_str()).or_default() += 1;
            let _ = writeln!(out, "{:9} {folder}{}", status.as_str(), if si { " (SI)" } else { "" });
            for line in details {
                let _ = writeln!(out, "          {line}");
            }
        }
    }
    let summary: Vec<String> = counts.iter().map(|(s, n)| format!("{n} {s}")).collect();
    let _ = writeln!(out, "{} ({} papers)", summary.join(", "), folders.len());
    let failed = ["differs", "skipped", "corrections"].iter().any(|s| counts.contains_key(s));
    u8::from(failed)
}
