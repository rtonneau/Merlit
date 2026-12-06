//! `literarthur build migrate`: upgrade every `records.yaml` below the current schema
//! (build.py `migrate`, ported). Each file goes through the registered steps
//! (`literarthur_core::records::MIGRATIONS`) and is rewritten canonically, so its comments are
//! lost; a file migrated to the current schema must then pass the schema checks. Nothing is
//! written when one file fails.

use std::io::Write;
use std::path::{Path, PathBuf};

use literarthur_core::records::{self, Step};

use super::{card_folders, card_key, load_records, paper_file};

/// Migrate the `records.yaml` files of `root` to `target` with the steps of `registry` (the
/// command passes `records::MIGRATIONS` and `records::SCHEMA_VERSION`; tests pass their own).
/// Prints `migrated <path> (schema <from> -> <to>)` per file, or `nothing to migrate`; on an error,
/// `ERROR <error>` lines and `nothing migrated`, exit 1.
pub fn run(root: &Path, registry: &[(i64, Step<'_>)], target: i64, out: &mut dyn Write) -> u8 {
    let (mut plan, mut errors): (Vec<(PathBuf, String, i64)>, Vec<String>) = (Vec::new(), Vec::new());
    for folder in card_folders(root) {
        let path = paper_file(root, &folder, records::RECORDS_NAME);
        let Some((doc, errs)) = load_records(root, &folder) else { continue };
        if !errs.is_empty() {
            errors.extend(errs);
            continue;
        }
        let shown = path.display();
        let Some(version) = doc.schema_version else {
            errors.push(format!("{shown}: missing schema_version"));
            continue;
        };
        if version == target {
            continue;
        }
        let text = match records::migrate(&doc, target, registry).and_then(|(new, _)| records::dump(&new)) {
            Ok(text) => text,
            Err(e) => {
                errors.push(format!("{shown}: {e}"));
                continue;
            }
        };
        if target == records::SCHEMA_VERSION {
            let (parsed, mut errs) = records::parse(&text);
            if errs.is_empty() {
                errs = records::validate(&parsed, card_key(root, &folder).as_deref(), None, None);
            }
            errors.extend(errs.iter().map(|e| format!("{shown}: migrated text: {e}")));
        }
        plan.push((path, text, version));
    }
    if !errors.is_empty() {
        for e in errors {
            let _ = writeln!(out, "ERROR {e}");
        }
        let _ = writeln!(out, "nothing migrated");
        return 1;
    }
    for (path, text, version) in &plan {
        if let Err(e) = std::fs::write(path, text) {
            let _ = writeln!(out, "ERROR {}: cannot write it ({e})", path.display());
            return 1;
        }
        let _ = writeln!(out, "migrated {} (schema {version} -> {target})", path.display());
    }
    if plan.is_empty() {
        let _ = writeln!(out, "nothing to migrate");
    }
    0
}
