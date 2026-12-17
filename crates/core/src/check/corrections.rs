//! The corrections check of one paper (check.py `correction_errors`, then `merlit
//! corrections-check`): its `corrections.yaml` unparsable, unmatched, ambiguous or not applied, for
//! the main text and (entries marked `source: si`) the SI text. Exact when the paper has its local
//! OCR response (`assets/ocr.json`, `assets/ocr.si.json`; never a copy elsewhere): the texts must
//! equal the rebuild with the corrections. Without it, a heuristic on the committed text
//! ([`crate::corrections::unchecked_errors`]).

use super::{Failure, Paths, KIND_CORRECTION, KIND_CORRECTION_STALE, PAPERS_DIR};
use crate::corrections::{self, REBUILD_COMMAND};
use crate::lite;
use crate::source::FileSource;

/// A file as UTF-8 text, line breaks untouched (Err names the file).
fn read_strict(src: &dyn FileSource, paths: &Paths, rel: &str) -> Result<String, String> {
    let bytes = src.read(rel).map_err(|e| format!("cannot read {}: {e}", paths.show(rel)))?;
    String::from_utf8(bytes).map_err(|_| format!("{}: not UTF-8 text", paths.show(rel)))
}

/// The findings, as (kind, message); Err when a file does not read or the OCR response is not one.
fn findings(src: &dyn FileSource, paths: &Paths, folder: &str) -> Result<Vec<(&'static str, String)>, String> {
    let dir = format!("{PAPERS_DIR}/{folder}");
    let path = format!("{dir}/{}", corrections::NAME);
    let shown = paths.show(&path);
    let (all, errors) = corrections::parse(&read_strict(src, paths, &path)?);
    if !errors.is_empty() {
        return Ok(errors.iter().map(|e| (KIND_CORRECTION, format!("{shown}: {e}"))).collect());
    }
    let mut found = Vec::new();
    for si in [false, true] {
        let name = lite::lite_name(folder, si);
        let lite_rel = format!("{dir}/{name}");
        let entries = corrections::of_source(&all, si);
        if !src.is_file(&lite_rel) {
            // the main text's absence is reported by the paper check
            if si {
                found.extend(entries.iter().map(|c| {
                    (
                        KIND_CORRECTION,
                        format!(
                            "{shown}: line {}: the entry is marked `source: si` but the paper has no {name}",
                            c.line
                        ),
                    )
                }));
            }
            continue;
        }
        let text = read_strict(src, paths, &lite_rel)?;
        let ocr = format!("{dir}/assets/{}", lite::ocr_name(si));
        if src.is_file(&ocr) {
            // the raw text is at hand: the real test
            let doc: serde_json::Value = serde_json::from_str(&read_strict(src, paths, &ocr)?)
                .map_err(|e| format!("{}: not valid JSON ({e})", paths.show(&ocr)))?;
            let (raw, _) = lite::lite_text(&doc, si).map_err(|e| format!("{}: {e}", paths.show(&ocr)))?;
            let (states, problems) = corrections::apply(&raw, &entries);
            if !problems.is_empty() {
                found.extend(problems.into_iter().map(|m| (KIND_CORRECTION, m)));
            } else if states.last() != Some(&text) {
                found.push((
                    KIND_CORRECTION_STALE,
                    format!(
                        "{}: differs from a rebuild with {}; run `{REBUILD_COMMAND} {folder}` (add --force when it reports a difference, e.g. after retracting a correction)",
                        paths.show(&lite_rel),
                        corrections::NAME
                    ),
                ));
            }
            continue;
        }
        found.extend(
            corrections::unchecked_errors(&text, &entries, &shown, &name, folder, si)
                .into_iter()
                .map(|f| (if f.stale { KIND_CORRECTION_STALE } else { KIND_CORRECTION }, f.message)),
        );
    }
    Ok(found)
}

/// The corrections errors of the paper folder `papers/<folder>` (none without a corrections.yaml).
/// A file that does not read, or an OCR response that is not one, is one `corrections not checked`
/// error.
pub fn correction_errors(src: &dyn FileSource, paths: &Paths, folder: &str) -> Vec<Failure> {
    if !src.is_file(&format!("{PAPERS_DIR}/{folder}/{}", corrections::NAME)) {
        return Vec::new();
    }
    match findings(src, paths, folder) {
        Ok(found) => found.into_iter().map(|(kind, m)| Failure::new(m, Some(folder), kind)).collect(),
        Err(e) => vec![Failure::new(format!("corrections not checked: {e}"), Some(folder), KIND_CORRECTION)],
    }
}
