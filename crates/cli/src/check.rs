//! `literarthur check`: the base check (the core's `literarthur_core::check`, formerly
//! `tools/base/check.py`) on the repository on disk, with git and the records database at hand.
//!
//! Output, as check.py printed it: a `WARNING <warning>` line per warning (only without `--paper`
//! and `--new`), an `ERROR <message>` line per error, then `FAILED: N problem(s) in M papers`
//! (exit 1) or `OK: M papers checked` (exit 0). `--paper FOLDER|KEY` keeps the errors of that one
//! paper folder (M is 1; exit 2 with `error: no paper folder or key ...` when nothing matches);
//! `--new[=REV]` keeps the errors of the paper folders absent from git revision REV (default
//! HEAD; with none, `FAILED: no paper folder is new since REV`, exit 1). `--json` prints the result
//! as one JSON object instead: `{"papers": M, "errors": [{"message", "paper", "kind"}], "warnings":
//! [...]}` (same exit codes; the `error:` and `no paper folder is new` lines stay text).
//!
//! Messages name files by the resolved root path, as check.py's `Path(root).resolve()` did.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use literarthur_core::check::{self, Env, Failure, Paths, PAPERS_DIR};

use crate::build::db;
use crate::source::DiskSource;

/// The value clap gives `--paper` written without one (check.py's own message is printed then).
pub const NO_VALUE: &str = "\u{0}";

/// The options of `literarthur check`.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// `--paper FOLDER|KEY`
    pub paper: Option<String>,
    /// `--new[=REV]`
    pub new: Option<String>,
    /// `--json`
    pub json: bool,
}

/// git and the records database of the base on disk under `root`.
pub struct DiskEnv<'a> {
    root: &'a Path,
}

impl<'a> DiskEnv<'a> {
    pub fn new(root: &'a Path) -> DiskEnv<'a> {
        DiskEnv { root }
    }
}

impl Env for DiskEnv<'_> {
    fn tracked_files(&self) -> Vec<String> {
        let out = Command::new("git").arg("-C").arg(self.root).args(["ls-files", "-z", "--full-name", "."]).output();
        match out {
            Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).split('\0').filter(|p| !p.is_empty()).map(str::to_string).collect(),
            _ => Vec::new(),
        }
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

/// check.py `tracked_papers`: the folder names under papers/ at git revision `rev`; None when git
/// cannot tell.
fn tracked_papers(root: &Path, rev: &str) -> Option<BTreeSet<String>> {
    if rev.starts_with('-') {
        return None; // never handed to git as an option
    }
    let out = Command::new("git").arg("-C").arg(root).args(["ls-tree", "-d", "--name-only", "-z", rev, &format!("{PAPERS_DIR}/")]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).split('\0').filter(|n| !n.is_empty()).map(|n| n.rsplit('/').next().unwrap_or(n).to_string()).collect())
}

/// check.py `present_papers`: the paper folders holding a tracked or non-ignored file (a folder
/// left with only ignored files does not count); the folders on disk when git is unavailable.
fn present_papers(root: &Path) -> BTreeSet<String> {
    let out = Command::new("git").arg("-C").arg(root).args(["ls-files", "-co", "--exclude-standard", "-z", &format!("{PAPERS_DIR}/")]).output();
    match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .split('\0')
            .filter_map(|path| {
                let parts: Vec<&str> = path.split('/').collect();
                (parts.len() >= 3 && parts[0] == PAPERS_DIR).then(|| parts[1].to_string())
            })
            .collect(),
        _ => std::fs::read_dir(root.join(PAPERS_DIR))
            .map(|entries| entries.flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default(),
    }
}

/// The result as `--json` prints it.
pub fn json_text(papers: usize, errors: &[Failure], warnings: &[String]) -> String {
    serde_json::json!({ "papers": papers, "errors": errors, "warnings": warnings }).to_string()
}

/// `literarthur check`: prints as check.py did and returns its exit code (0 clean, 1 errors, 2 a
/// bad option value).
pub fn run(root: &Path, o: &Options, out: &mut dyn Write) -> u8 {
    if o.new.is_some() && o.paper.is_some() {
        let _ = writeln!(out, "error: --new and --paper cannot be combined");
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
    if let Some(rev) = &o.new {
        let Some(known) = tracked_papers(&root, rev) else {
            let _ = writeln!(out, "error: cannot list {PAPERS_DIR}/ at git revision {rev}");
            return 2;
        };
        let new: BTreeSet<String> = present_papers(&root).into_iter().filter(|d| !known.contains(d)).collect();
        if new.is_empty() {
            let _ = writeln!(out, "FAILED: no paper folder is new since {rev}");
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
