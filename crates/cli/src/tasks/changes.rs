//! The Staging copy of a Batch and the Change sets of its tasks (ADR 0017).
//!
//! `run` copies the Data root into `<state>/staging/<date>/`, outside OneDrive: every file but the
//! PDFs and OCR responses ([`excluded`]), which the tools read from the Data root instead
//! (`MERLIT_SOURCE_DATA`). Next to it it keeps an untouched mirror, `<date>.base`, which is
//! what the Staging copy was when the running task started. After each task the files that differ
//! from the mirror are the task's **Change set**, kept in `<state>/batches/<date>/<task>/`:
//!
//! ```text
//! manifest.json     the task, its outcome and note, and per path: kind, before and after hash
//! before/<path>     the file as it was (for a changed or removed path)
//! after/<path>      the file as the task left it (for a changed or added path)
//! ```
//!
//! A kept task moves the mirror on to what the task left; a failed one is put back (its edits are
//! discarded, only the issue the launcher files for it is its Change set). Accepting copies the
//! `after` files into the Data root, refusing a path whose current hash is not its recorded
//! before-hash; rejecting drops the Change set. Nothing here runs git.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use merlit_core::tasks::{glob_match, valid_date, DB_FILES, GENERATED};

use super::{os_error, Fault};

/// The file of a Change set that says what it holds.
pub const MANIFEST: &str = "manifest.json";

/// The paths a Staging copy leaves out (and so the Change sets never see, except for what a task adds).
pub const EXCLUDED: [&str; 2] = ["papers/*/not_to_use/*.pdf", "papers/*/assets/ocr*.json"];

/// Is `rel` (POSIX-style, below the Data root) left out of a Staging copy?
pub fn excluded(rel: &str) -> bool {
    EXCLUDED.iter().any(|g| glob_match(g, rel))
}

// ---- where things are -------------------------------------------------------------

/// The folder of the Change sets of every batch of the Data root `root`.
pub fn batches_dir(root: &Path) -> PathBuf {
    crate::dataroot::state_path(root, "batches")
}

/// The folder of one batch: a Change set per task, and its report.
pub fn batch_dir(root: &Path, date: &str) -> PathBuf {
    batches_dir(root).join(date)
}

/// The folder of the Staging copies of the Data root `root` (one per batch, named by its date).
pub fn staging_root(root: &Path) -> PathBuf {
    crate::dataroot::state_path(root, "staging")
}

/// The Staging copy of the batch of `date`.
pub fn staging_dir(root: &Path, date: &str) -> PathBuf {
    staging_root(root).join(date)
}

/// What the Staging copy was when the running task started.
pub fn base_dir(root: &Path, date: &str) -> PathBuf {
    staging_root(root).join(format!("{date}.base"))
}

/// The agents' logs of the batch of `date`.
pub fn logs_dir(root: &Path, date: &str) -> PathBuf {
    staging_root(root).join(format!("{date}-logs"))
}

/// The morning report of the batch of `date`.
pub fn report_path(root: &Path, date: &str) -> PathBuf {
    batch_dir(root, date).join("report.md")
}

/// The Change set of `task` in the batch of `date`.
pub fn change_dir(root: &Path, date: &str, task: &str) -> PathBuf {
    batch_dir(root, date).join(task)
}

// ---- files ------------------------------------------------------------------------

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The SHA-256 of a file as hex; None when the file does not exist.
pub fn hash_file(path: &Path) -> io::Result<Option<String>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(hex(&Sha256::digest(&bytes)))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// `dir/rel` with `rel` POSIX-style.
pub(crate) fn join_rel(dir: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(dir.to_path_buf(), |p, part| p.join(part))
}

/// A path of a manifest as the code may use it: relative, `/`-separated, no `.` or `..`.
fn safe_rel(rel: &str) -> bool {
    !rel.is_empty() && !rel.contains('\\') && Path::new(rel).components().all(|c| matches!(c, Component::Normal(_)))
}

/// Bytecode caches are not data: no Change set holds them.
fn is_cache(name: &str) -> bool {
    name == "__pycache__"
}

/// Visit every file and folder under `dir` (`rel`: its path below the top folder; the last argument
/// says it is a folder), skipping bytecode caches and the folder `not_into` (absolute), which a copy
/// of `dir` may be made in.
fn walk(
    dir: &Path,
    rel: &str,
    not_into: Option<&Path>,
    visit: &mut dyn FnMut(&str, &Path, bool) -> io::Result<()>,
) -> io::Result<()> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<io::Result<_>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let rel = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
        if entry.path().is_dir() {
            let inside =
                not_into.is_some_and(|skip| std::path::absolute(entry.path()).is_ok_and(|p| skip.starts_with(p)));
            if !is_cache(&name) && !inside {
                visit(&rel, &entry.path(), true)?;
                walk(&entry.path(), &rel, not_into, visit)?;
            }
        } else {
            visit(&rel, &entry.path(), false)?;
        }
    }
    Ok(())
}

/// The SHA-256 (hex) of every file under `dir`, by POSIX-style relative path.
pub fn snapshot(dir: &Path) -> Result<BTreeMap<String, String>, Fault> {
    let mut found = BTreeMap::new();
    walk(dir, "", None, &mut |rel, path, is_dir| {
        if !is_dir {
            found.insert(rel.to_string(), hash_file(path)?.unwrap_or_default());
        }
        Ok(())
    })
    .map_err(os_error)?;
    Ok(found)
}

/// Copy `from` to `to` (made if need be), leaving out the files `skip` says and the folder `to`
/// sits in, if it is below `from`.
fn copy_tree(from: &Path, to: &Path, skip: &dyn Fn(&str) -> bool) -> Result<(), Fault> {
    let into = std::path::absolute(to).map_err(os_error)?;
    fs::create_dir_all(to).map_err(os_error)?;
    walk(from, "", Some(&into), &mut |rel, path, is_dir| {
        let dest = join_rel(to, rel);
        // every folder is made, also an empty one or one whose files are all left out (`assets/` of a paper with only its OCR response)
        if is_dir {
            return fs::create_dir_all(dest);
        }
        if skip(rel) {
            return Ok(());
        }
        fs::copy(path, dest).map(|_| ())
    })
    .map_err(os_error)
}

/// Make the Staging copy of `root` (and the mirror of it) for the batch of `date`.
pub fn make_staging(root: &Path, date: &str) -> Result<(PathBuf, PathBuf), Fault> {
    let (staging, base) = (staging_dir(root, date), base_dir(root, date));
    // the lock belongs to the Data root, not to its copy
    copy_tree(root, &staging, &|rel| rel == crate::lock::LOCK_FILE || excluded(rel))?;
    copy_tree(&staging, &base, &|_| false)?;
    Ok((staging, base))
}

/// Remove `rel` of `dir`, and the folders it leaves empty (never `dir` itself).
fn remove_file_and_empty_parents(dir: &Path, rel: &str) -> io::Result<()> {
    let path = join_rel(dir, rel);
    match fs::remove_file(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let mut parent = path.parent();
    while let Some(p) = parent.filter(|p| *p != dir && p.starts_with(dir)) {
        if fs::remove_dir(p).is_err() {
            break;
        }
        parent = p.parent();
    }
    Ok(())
}

/// Put `from` at `to` whole: a temporary file next to it, then a rename, so a reader never sees half a file.
fn put_file(from: &Path, to: &Path) -> io::Result<()> {
    let parent = to.parent().expect("a file has a parent");
    fs::create_dir_all(parent)?;
    let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = parent.join(format!(".{name}.accept-tmp"));
    let done = fs::copy(from, &tmp).and_then(|_| fs::rename(&tmp, to));
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done
}

/// Put every path of `paths` in `work` back as `from` has it (a path `from` lacks is removed).
pub fn sync_paths(from: &Path, work: &Path, paths: &[&str]) -> Result<(), Fault> {
    for rel in paths {
        let src = join_rel(from, rel);
        if src.is_file() {
            put_file(&src, &join_rel(work, rel)).map_err(os_error)?;
        } else {
            remove_file_and_empty_parents(work, rel).map_err(os_error)?;
        }
    }
    Ok(())
}

// ---- the Change set ---------------------------------------------------------------

/// One path of a Change set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileChange {
    pub path: String,
    /// `added`, `changed` or `removed`.
    pub kind: String,
    /// The SHA-256 the file had in the Staging copy before the task; None for an added file.
    pub before_hash: Option<String>,
    /// The SHA-256 the task left; None for a removed file.
    pub after_hash: Option<String>,
    /// INDEX.md, library.bib or the records database: accepting regenerates them instead of copying them.
    #[serde(default)]
    pub generated: bool,
}

impl FileChange {
    /// `A`, `M` or `D`, as the guardrail's path rules read a change.
    pub fn letter(&self) -> &'static str {
        match self.kind.as_str() {
            "added" => "A",
            "removed" => "D",
            _ => "M",
        }
    }
}

/// What one task of a batch did, as `manifest.json` holds it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChangeSet {
    pub task: String,
    pub batch: String,
    /// Its place in the batch's order: the Change sets apply in this order.
    pub seq: usize,
    /// `done` (the work passed the guardrail) or `failed` (its edits were dropped; the issue filed for it is kept).
    pub status: String,
    pub note: String,
    pub paper: String,
    pub ocr_pages: u64,
    pub files: Vec<FileChange>,
}

/// The differences between two snapshots, sorted by path.
pub fn diff(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> Vec<FileChange> {
    let generated = |p: &str| GENERATED.iter().chain(DB_FILES.iter()).any(|g| *g == p);
    let mut found = Vec::new();
    for (path, new) in after {
        let kind = match before.get(path) {
            None => "added",
            Some(old) if old != new => "changed",
            Some(_) => continue,
        };
        found.push(FileChange {
            path: path.clone(),
            kind: kind.into(),
            before_hash: before.get(path).cloned(),
            after_hash: Some(new.clone()),
            generated: generated(path),
        });
    }
    for (path, old) in before {
        if !after.contains_key(path) {
            found.push(FileChange {
                path: path.clone(),
                kind: "removed".into(),
                before_hash: Some(old.clone()),
                after_hash: None,
                generated: generated(path),
            });
        }
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found
}

/// Record the Change set `set` (its `before` files from `base`, its `after` files from `work`).
pub fn write_change_set(root: &Path, set: &ChangeSet, base: &Path, work: &Path) -> Result<(), Fault> {
    let dir = change_dir(root, &set.batch, &set.task);
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(os_error)?;
    }
    for f in &set.files {
        if f.kind != "added" {
            put_file(&join_rel(base, &f.path), &join_rel(&dir.join("before"), &f.path)).map_err(os_error)?;
        }
        if f.kind != "removed" {
            put_file(&join_rel(work, &f.path), &join_rel(&dir.join("after"), &f.path)).map_err(os_error)?;
        }
    }
    fs::create_dir_all(&dir).map_err(os_error)?;
    let text = serde_json::to_string_pretty(set).map_err(|e| Fault::error("ValueError", e.to_string()))?;
    fs::write(dir.join(MANIFEST), format!("{text}\n")).map_err(os_error)
}

/// The Change set recorded in the folder `dir`.
pub fn read_change_set(dir: &Path) -> Result<ChangeSet, String> {
    let file = dir.join(MANIFEST);
    let text = fs::read_to_string(&file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    let set: ChangeSet = serde_json::from_str(&text).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    if let Some(bad) = set.files.iter().find(|f| !safe_rel(&f.path)) {
        return Err(format!("{}: the path {:?} is not a path below the Data root", file.display(), bad.path));
    }
    Ok(set)
}

/// The Change sets still held for the batch of `date`, in the batch's order. An unreadable one is an Err.
pub fn batch_sets(root: &Path, date: &str) -> Result<Vec<ChangeSet>, String> {
    let mut sets = Vec::new();
    let Ok(entries) = fs::read_dir(batch_dir(root, date)) else { return Ok(sets) };
    for e in entries.flatten() {
        if e.path().join(MANIFEST).is_file() {
            sets.push(read_change_set(&e.path())?);
        }
    }
    sets.sort_by_key(|s| s.seq);
    Ok(sets)
}

/// The dates of the batches that hold Change sets, newest first.
pub fn batch_dates(root: &Path) -> Vec<String> {
    let mut dates: Vec<String> = fs::read_dir(batches_dir(root))
        .map(|rd| {
            rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| valid_date(n)).collect()
        })
        .unwrap_or_default();
    dates.retain(|d| batch_sets(root, d).map_or(true, |s| !s.is_empty()));
    dates.sort_by(|a, b| b.cmp(a));
    dates
}

/// The stored file of one side of a path of a Change set: as it was (`before`) or as the task left
/// it (`after`). It exists only for a side the path has (an added path has no before). Err: the
/// path is not in the Change set.
pub fn side_path(root: &Path, set: &ChangeSet, path: &str, after: bool) -> Result<PathBuf, String> {
    if !set.files.iter().any(|f| f.path == path) {
        return Err(format!("{path} is not in the Change set of {}", set.task));
    }
    Ok(join_rel(&change_dir(root, &set.batch, &set.task).join(if after { "after" } else { "before" }), path))
}

/// The bytes of one side of a path of a Change set ([`side_path`]); None when that side has no file.
pub fn read_side(root: &Path, set: &ChangeSet, path: &str, after: bool) -> Result<Option<Vec<u8>>, String> {
    let file = side_path(root, set, path, after)?;
    match fs::read(&file) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", file.display())),
    }
}

/// The paths of `sets` (applied in order) whose current file in the Data root is not what the
/// Change set recorded: neither its before-hash nor, when it was copied in an earlier try, its
/// after-hash. Generated files are not checked (accepting regenerates them). A path an earlier
/// set of the list changes is expected to be what that set left.
pub fn conflicts(root: &Path, sets: &[&ChangeSet]) -> Result<Vec<String>, String> {
    let mut expected: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut found = Vec::new();
    for set in sets {
        for f in set.files.iter().filter(|f| !f.generated) {
            let current = match expected.get(&f.path) {
                Some(h) => h.clone(),
                None => hash_file(&join_rel(root, &f.path)).map_err(|e| format!("cannot read {}: {e}", f.path))?,
            };
            if current != f.before_hash && current != f.after_hash && !found.contains(&f.path) {
                found.push(f.path.clone());
            }
            expected.insert(f.path.clone(), f.after_hash.clone());
        }
    }
    Ok(found)
}

/// Copy the files of the Change set `set` into the Data root `root` (its generated files are left to
/// the caller: they are regenerated). Returns how many files it wrote or removed.
pub fn apply(root: &Path, set: &ChangeSet) -> Result<usize, String> {
    let dir = change_dir(root, &set.batch, &set.task);
    let mut n = 0;
    for f in set.files.iter().filter(|f| !f.generated) {
        let target = join_rel(root, &f.path);
        if f.kind == "removed" {
            remove_file_and_empty_parents(root, &f.path)
                .map_err(|e| format!("cannot remove {}: {e}", target.display()))?;
        } else {
            put_file(&join_rel(&dir.join("after"), &f.path), &target)
                .map_err(|e| format!("cannot write {}: {e}", target.display()))?;
        }
        n += 1;
    }
    Ok(n)
}

/// Drop the Change set of `task` (its report stays with the batch).
pub fn drop_change_set(root: &Path, date: &str, task: &str) -> Result<(), String> {
    let dir = change_dir(root, date, task);
    fs::remove_dir_all(&dir).map_err(|e| format!("cannot remove {}: {e}", dir.display()))
}

/// Remove the Staging copy of the batch of `date`, its mirror and the state folder the copy's own
/// tools made (the copy is a Data root to them): once the batch has ended, the Change sets hold its
/// result and the copy is of no use.
pub fn drop_staging(root: &Path, date: &str) {
    let staging = staging_dir(root, date);
    // named while the copy still exists: the state folder is keyed by the copy's canonical path
    let state = crate::dataroot::state_root(&staging);
    let _ = fs::remove_dir_all(&staging);
    let _ = fs::remove_dir_all(base_dir(root, date));
    if let Ok(state) = state {
        let _ = fs::remove_dir_all(state);
    }
}

/// Does the batch of `date` exist: is its Staging copy or its mirror there (a run is on, or died:
/// the leftover of a run must go before another starts), or does it still hold a Change set (or
/// one that cannot be read)? A batch whose Change sets were all accepted or rejected is over,
/// whatever its report says.
pub fn batch_exists(root: &Path, date: &str) -> bool {
    staging_dir(root, date).exists()
        || base_dir(root, date).exists()
        || batch_sets(root, date).map_or(true, |s| !s.is_empty())
}

/// The folders that make the batch of `date` exist, for the message that refuses another one.
pub fn batch_folders(root: &Path, date: &str) -> String {
    format!(
        "{}, {} or {}",
        batch_dir(root, date).display(),
        staging_dir(root, date).display(),
        base_dir(root, date).display()
    )
}

/// The date of a batch (the oldest) that holds a Change set of `task` still to accept or reject.
pub fn pending_batch(root: &Path, task: &str) -> Option<String> {
    let mut dates: Vec<String> = fs::read_dir(batches_dir(root))
        .map(|rd| {
            rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| valid_date(n)).collect()
        })
        .unwrap_or_default();
    dates.sort();
    dates.into_iter().find(|d| change_dir(root, d, task).join(MANIFEST).is_file())
}
