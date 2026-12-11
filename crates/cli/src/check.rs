//! `literarthur check`: the base check (the core's `literarthur_core::check`, formerly
//! `tools/base/check.py`) on the repository on disk, with the records database at hand.
//!
//! Output, as check.py printed it: a `WARNING <warning>` line per warning (only without `--paper`
//! and `--added-since`), an `ERROR <message>` line per error, then `FAILED: N problem(s) in M papers`
//! (exit 1) or `OK: M papers checked` (exit 0). `--paper FOLDER|KEY` keeps the errors of that one
//! paper folder (M is 1; exit 2 with `error: no paper folder or key ...` when nothing matches);
//! `--added-since YYYY-MM-DD` keeps the errors of the papers whose card `added:` is on or after
//! that date (with none, `FAILED: no paper was added since DATE`, exit 1). `--json` prints the result
//! as one JSON object instead: `{"papers": M, "errors": [{"message", "paper", "kind"}], "warnings":
//! [...]}` (same exit codes; the `error:` and `no paper was added` lines stay text).
//!
//! Messages name files by the resolved root path, as check.py's `Path(root).resolve()` did.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};

use literarthur_core::check::{self, Env, Failure, Paths, PAPERS_DIR};
use literarthur_core::frontmatter;
use literarthur_core::source::FileSource;

use crate::build::db;
use crate::source::DiskSource;

/// The value clap gives `--paper` written without one (check.py's own message is printed then).
pub const NO_VALUE: &str = "\u{0}";

/// The options of `literarthur check`.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// `--paper FOLDER|KEY`
    pub paper: Option<String>,
    /// `--added-since YYYY-MM-DD`
    pub added_since: Option<String>,
    /// `--json`
    pub json: bool,
}

/// This machine's name and the records database of the base on disk under `root`.
pub struct DiskEnv<'a> {
    root: &'a Path,
}

impl<'a> DiskEnv<'a> {
    pub fn new(root: &'a Path) -> DiskEnv<'a> {
        DiskEnv { root }
    }
}

impl Env for DiskEnv<'_> {
    fn machine_name(&self) -> String {
        crate::settings::machine_name()
    }

    fn fresh_records_sql(&self) -> Option<String> {
        db::build(self.root).ok().map(|d| d.sql)
    }

    fn sqlite_dump(&self, data: &[u8]) -> Result<String, String> {
        db::sqlite_dump(data)
    }
}

/// The root as Python's `Path(root).resolve()` spelt it: absolute, links resolved, without the
/// `\\?\` prefix of a Windows canonical path.
pub fn resolved_root(root: &Path) -> PathBuf {
    match std::fs::canonicalize(root) {
        Ok(p) => {
            let s = p.to_string_lossy();
            if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
                PathBuf::from(format!(r"\\{unc}"))
            } else if let Some(local) = s.strip_prefix(r"\\?\") {
                PathBuf::from(local)
            } else {
                p
            }
        }
        Err(_) => std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf()),
    }
}

/// The [`Paths`] of a resolved root on this platform.
pub fn paths_of(root: &Path) -> Paths {
    Paths::new(root.to_string_lossy(), std::path::MAIN_SEPARATOR, cfg!(windows))
}

/// The check of the base under `root` (resolved first): every error, the paper count, the warnings.
pub fn check(root: &Path) -> check::Report {
    check_from(root, crate::dataroot::source_data().as_deref())
}

/// [`check`] on a Batch's Staging copy: the OCR responses its copy leaves out (`papers/*/assets/ocr*.json`) are read from `source`, the Data root it was made from.
pub fn check_from(root: &Path, source: Option<&Path>) -> check::Report {
    let root = resolved_root(root);
    check::check(&DiskSource::new(&root).with_ocr_from(source), &DiskEnv::new(&root), &paths_of(&root))
}

/// The paper folders whose card `added:` date is on or after `date`.
fn added_since(src: &DiskSource, paths: &Paths, date: &str) -> BTreeSet<String> {
    check::card_folders(src, paths)
        .into_iter()
        .filter(|f| {
            let text = src.read_text(&format!("{PAPERS_DIR}/{f}/card.md")).unwrap_or_default().replace("\r\n", "\n");
            let added = frontmatter::parse_check(&text).and_then(|fm| fm.get("added").cloned());
            matches!(added, Some(frontmatter::Value::Text(a)) if a.as_str() >= date)
        })
        .collect()
}

/// The result as `--json` prints it.
pub fn json_text(papers: usize, errors: &[Failure], warnings: &[String]) -> String {
    serde_json::json!({ "papers": papers, "errors": errors, "warnings": warnings }).to_string()
}

/// `literarthur check`: prints as check.py did and returns its exit code (0 clean, 1 errors, 2 a
/// bad option value).
pub fn run(root: &Path, o: &Options, out: &mut dyn Write) -> u8 {
    if o.added_since.is_some() && o.paper.is_some() {
        let _ = writeln!(out, "error: --added-since and --paper cannot be combined");
        return 2;
    }
    if let Some(date) = o.added_since.as_deref().filter(|d| !check::valid_date(d)) {
        let _ = writeln!(out, "error: --added-since needs a date YYYY-MM-DD, not {date}");
        return 2;
    }
    if o.paper.as_deref() == Some(NO_VALUE) {
        let _ = writeln!(out, "error: --paper needs a folder name");
        return 2;
    }
    let root = resolved_root(root);
    let source = crate::dataroot::source_data();
    let (src, paths) = (DiskSource::new(&root).with_ocr_from(source.as_deref()), paths_of(&root));
    let report = check::check(&src, &DiskEnv::new(&root), &paths);
    let (mut errors, mut papers, mut warnings) = (report.errors, report.papers, report.warnings);
    if let Some(paper) = &o.paper {
        let Some(folder) = check::paper_by_key(&src, &paths, paper) else {
            let _ = writeln!(out, "error: no paper folder or key {paper} in {PAPERS_DIR}/");
            return 2;
        };
        errors.retain(|e| e.paper.as_deref() == Some(folder.as_str()));
        papers = 1;
        warnings.clear();
    }
    if let Some(date) = &o.added_since {
        let new = added_since(&src, &paths, date);
        if new.is_empty() {
            let _ = writeln!(out, "FAILED: no paper was added since {date}");
            return 1;
        }
        errors.retain(|e| e.paper.as_ref().is_some_and(|p| new.contains(p)));
        papers = new.len();
        warnings.clear();
    }
    if o.json {
        let _ = writeln!(out, "{}", json_text(papers, &errors, &warnings));
        return u8::from(!errors.is_empty());
    }
    for w in &warnings {
        let _ = writeln!(out, "WARNING {w}");
    }
    for e in &errors {
        let _ = writeln!(out, "ERROR {e}");
    }
    if errors.is_empty() {
        let _ = writeln!(out, "OK: {papers} papers checked");
        0
    } else {
        let _ = writeln!(out, "FAILED: {} problem(s) in {papers} papers", errors.len());
        1
    }
}
