//! `merlit data migrate`: move the base of an old checkout into a Data root (ADR 0016).
//!
//! The old layout: the base at the root of a git checkout (the data paths, [`DATA_PATHS`]), its PDFs
//! and a backup of each `ocr.json` in the PDF store (`pdf_store` of `env/<MACHINE>/settings.toml`,
//! a folder mirroring `papers/<folder>/`), and the Ingest run files in `.scratch/dashboard/`. A run:
//!
//! 1. **Refusals**, before anything is written: uncommitted or unpushed changes to a data path, a
//!    checkout behind its upstream on a data path (the local tracking branch: nothing is fetched; a
//!    branch with no upstream is not checked), a `batch/*` branch (local or remote), an unfinished
//!    Ingest run (its lock, or a status file with no `final` result), a target that is neither empty
//!    nor a Data root, a PDF store with no `papers/`, or two of the three folders inside one another.
//!    This is the one command that runs git, read only (`--no-optional-locks`: `git status` does not
//!    even refresh the index).
//! 2. **Copy** every file of the data paths into the target, `env/*/settings.toml` without its
//!    `pdf_store` line; a checkout file that is a template of this build (`tasks/README.md`, ...) is
//!    replaced by the template. Then every file of the PDF store's `papers/<folder>/` goes into the
//!    same paper folder, unless the checkout has that file (an `ocr.json` kept next to its paper): the
//!    checkout's copy wins, and the store's is only compared with it. Once the target folder exists,
//!    the overlap is checked again on its canonical path (a link, junction or `subst` drive resolved).
//!    The templates are installed first, so a copy that stops halfway leaves a Data root a second run
//!    may complete. Only the files the target lacks are written, each through a temporary file and a
//!    rename; a file the target already has is never overwritten, only compared (a difference is a
//!    mismatch). `--dry-run` stops after the refusals, says what it would copy and lists the files
//!    that would be mismatches (a target file that differs from its source, a PDF store copy that
//!    differs from the checkout's).
//! 3. **Verification**: every source file is in the target with the same SHA-256 (a PDF store file
//!    outside `papers/<folder>/` is never copied, so it is a mismatch), every file of the target is
//!    read in full (reading hydrates a OneDrive placeholder; one that cannot be read is reported), and
//!    `check` passes on the target. A summary line follows: papers, files, bytes, PDFs, mismatches.
//!    Only a passing verification writes `data_root` to the User config.
//! 4. **Deletion**, only with `--delete-sources` and a passing verification. The store and the data
//!    paths are listed again first: a file that was not listed before the copy, or whose size or
//!    modified time changed since (a settings file: whose text without `pdf_store` changed), means
//!    nothing is deleted and the command exits 1, naming the files. Otherwise the PDF store folder,
//!    then each data path of the checkout, one line each; code paths, `.git` and `.scratch` stay. A
//!    deletion inside a OneDrive folder is synced by OneDrive to its recycle bin, where it can be
//!    restored (the line says so). A failed verification deletes nothing and the command exits 1.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use sha2::{Digest, Sha256};

use super::paths::{is_settings, DATA_PATHS};
use super::{install_templates, marker_format, FORMAT, MARKER, TEMPLATES};
use crate::dedup::{digest, io_message};
use crate::tasks::changes::join_rel;
use crate::{check, dataroot, settings};

/// The old checkout's folder of Ingest run files: `ingest-<stamp>.json` status files and the lock.
const INGEST_DIR: &str = ".scratch/dashboard";
const INGEST_LOCK: &str = "ingest.lock";
/// The most lines of git output a refusal quotes.
const MAX_LINES: usize = 10;

/// The options of `merlit data migrate`.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// `--from-repo`: the old checkout.
    pub checkout: PathBuf,
    /// `--to`: the Data root to fill.
    pub target: PathBuf,
    /// `--pdf-store`; None: `pdf_store` of the checkout's settings for this machine.
    pub pdf_store: Option<PathBuf>,
    pub dry_run: bool,
    pub delete_sources: bool,
}

/// Where a file of the target comes from.
enum Source {
    /// A file of a data path of the checkout, copied as it is.
    Checkout(PathBuf),
    /// A machine settings file of the checkout, and the bytes written: its text without `pdf_store`.
    Settings(PathBuf, Vec<u8>),
    /// A file of the PDF store's `papers/<folder>/`, copied into the same paper folder.
    Store(PathBuf),
    /// A file of the PDF store that the checkout has too (`checkout`): not copied, compared with the target.
    StoreKept { store: PathBuf, checkout: PathBuf },
}

/// One file of the target: its path below the target (`/`-separated), its source and size.
struct Item {
    rel: String,
    source: Source,
    bytes: u64,
}

/// A file's size and modified time when it was listed: a later difference means it changed.
type Stamp = (u64, Option<SystemTime>);

/// What the copy does.
#[derive(Default)]
struct Plan {
    items: Vec<Item>,
    /// Checkout files that a template of this build replaces.
    templates: Vec<String>,
    /// PDF store files outside `papers/<folder>/`: never copied, so the verification fails on them.
    stray: Vec<PathBuf>,
    /// Every source file listed (checkout and PDF store) with its stamp then: what the deletion may delete.
    stamps: BTreeMap<PathBuf, Stamp>,
}

impl Plan {
    fn copied(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(|i| !matches!(i.source, Source::StoreKept { .. }))
    }

    /// The paper folders, files, bytes and PDFs the copy writes.
    fn counts(&self) -> (usize, usize, u64, usize) {
        let papers: BTreeSet<String> = self.copied().filter_map(|i| paper_of(&i.rel)).collect();
        let pdfs = self.copied().filter(|i| i.rel.to_ascii_lowercase().ends_with(".pdf")).count();
        (papers.len(), self.copied().count(), self.copied().map(|i| i.bytes).sum(), pdfs)
    }
}

/// The paper folder of `rel` when it is a file inside one (`papers/<folder>/...`).
fn paper_of(rel: &str) -> Option<String> {
    let parts: Vec<&str> = rel.split('/').collect();
    (parts.len() >= 3 && fold(parts[0]) == "papers").then(|| fold(parts[1]))
}

/// `rel` as the file system compares names: case-folded on Windows.
fn fold(rel: &str) -> String {
    if cfg!(windows) {
        rel.to_lowercase()
    } else {
        rel.to_string()
    }
}

fn stamp(path: &Path) -> Result<Stamp, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("cannot read {}: {}", path.display(), io_message(&e)))?;
    Ok((meta.len(), meta.modified().ok()))
}

/// Every file below `dir`, as (`prefix` + its `/`-separated path, its path), sorted by name.
fn files_below(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) -> Result<(), String> {
    let cannot = |e: std::io::Error| format!("cannot read {}: {}", dir.display(), io_message(&e));
    let mut entries = std::fs::read_dir(dir).map_err(cannot)?.collect::<Result<Vec<_>, _>>().map_err(cannot)?;
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let rel = format!("{prefix}{}", e.file_name().to_string_lossy());
        if e.file_type().map_err(cannot)?.is_dir() {
            files_below(&e.path(), &format!("{rel}/"), out)?;
        } else {
            out.push((rel, e.path()));
        }
    }
    Ok(())
}

/// Every file of the checkout's data paths, as (its path below the checkout, its path).
fn data_files(checkout: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let mut found = Vec::new();
    for p in DATA_PATHS {
        let path = join_rel(checkout, p.trim_end_matches('/'));
        if !path.exists() {
            continue;
        }
        let folder = p.ends_with('/');
        if folder != path.is_dir() {
            return Err(format!("{} should be a {}", path.display(), if folder { "folder" } else { "file" }));
        }
        if folder {
            files_below(&path, p, &mut found)?;
        } else {
            found.push((p.to_string(), path));
        }
    }
    Ok(found)
}

/// A machine settings file without its `pdf_store` line (the key ADR 0016 retired), the rest kept as
/// written; Err when what is left is not TOML or still holds the key (a value written over lines).
fn without_pdf_store(text: &str, path: &Path) -> Result<String, String> {
    let key = settings::RETIRED_KEY.0;
    let kept: String = text
        .split_inclusive('\n')
        .filter(|line| !line.trim_start().strip_prefix(key).is_some_and(|rest| rest.trim_start().starts_with('=')))
        .collect();
    match kept.parse::<toml::Table>() {
        Ok(table) if !table.contains_key(key) => Ok(kept),
        Ok(_) => Err(format!("cannot remove {key} from {}: take it out by hand", path.display())),
        Err(e) => Err(format!("cannot read {} without its {key} line: {e}", path.display())),
    }
}

/// The bytes a settings file gives the target now: its text without `pdf_store`.
fn settings_bytes(path: &Path) -> Result<Vec<u8>, String> {
    let text =
        std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {}", path.display(), io_message(&e)))?;
    Ok(without_pdf_store(&text, path)?.into_bytes())
}

/// `pdf_store` of the checkout's settings for this machine, relative to the checkout when relative.
fn old_pdf_store(checkout: &Path) -> Result<PathBuf, String> {
    let (machine, key) = (settings::machine_name(), settings::RETIRED_KEY.0);
    settings::load_table(checkout, &machine)?
        .get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| checkout.join(s))
        .ok_or_else(|| format!("no {key} in {}: give --pdf-store <dir>", settings::path(checkout, &machine).display()))
}

/// `git <args>` in the checkout, read only; its standard output.
fn git(checkout: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .arg("--no-optional-locks")
        .arg("-C")
        .arg(checkout)
        .args(args)
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git {} failed in {}: {}",
            args.join(" "),
            checkout.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Up to [`MAX_LINES`] lines of `text`, indented below a refusal.
fn quote(text: &str) -> String {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let mut quoted: Vec<String> = lines.iter().take(MAX_LINES).map(|l| format!("      {l}")).collect();
    if lines.len() > MAX_LINES {
        quoted.push(format!("      ... and {} more", lines.len() - MAX_LINES));
    }
    quoted.join("\n")
}

/// A local `batch/*` branch, or one of a remote (`refs/remotes/<remote>/batch/*`).
fn is_batch_ref(refname: &str) -> bool {
    refname.strip_prefix("refs/heads/").is_some_and(|b| b.starts_with("batch/"))
        || refname
            .strip_prefix("refs/remotes/")
            .and_then(|r| r.split_once('/'))
            .is_some_and(|(_, b)| b.starts_with("batch/"))
}

/// The Ingest runs of the checkout that have not ended: the lock, and every status file whose
/// `final` result is missing (or that cannot be read).
fn unfinished_ingest(checkout: &Path) -> Vec<String> {
    let dir = join_rel(checkout, INGEST_DIR);
    let mut out = Vec::new();
    if dir.join(INGEST_LOCK).exists() {
        out.push(format!("an Ingest run holds {}: let it end", dir.join(INGEST_LOCK).display()));
    }
    let mut status: Vec<PathBuf> =
        std::fs::read_dir(&dir).map(|it| it.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    status.retain(|p| {
        p.file_name().map(|n| n.to_string_lossy()).is_some_and(|n| n.starts_with("ingest-") && n.ends_with(".json"))
    });
    status.sort();
    for p in status {
        let value = std::fs::read(&p).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
        if !value.is_some_and(|v| v.get("final").is_some_and(|f| !f.is_null())) {
            out.push(format!(
                "the Ingest run {} has no final result: let it end, or delete the file if the run was abandoned",
                p.display()
            ));
        }
    }
    out
}

/// Is `path` the folder `dir` or inside it (links resolved where they exist, case-folded on Windows)?
fn inside(path: &Path, dir: &Path) -> bool {
    let norm = |p: &Path| PathBuf::from(fold(&check::resolved_root(p).to_string_lossy()));
    norm(path).starts_with(norm(dir))
}

/// Is one of `a` and `b` inside the other, or are they the same folder?
fn overlap(a: &Path, b: &Path) -> bool {
    inside(a, b) || inside(b, a)
}

/// Every reason to refuse the migration; empty when it may go ahead.
fn refusals(checkout: &Path, store: &Path, target: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut gave = |what: Result<String, String>, refusal: &dyn Fn(&str) -> String| match what {
        Ok(text) if !text.trim().is_empty() => out.push(refusal(&text)),
        Ok(_) => {}
        Err(e) => out.push(e),
    };
    let specs = DATA_PATHS.map(|p| p.trim_end_matches('/'));
    let status = [&["status", "--porcelain", "--untracked-files=all", "--"][..], &specs[..]].concat();
    gave(git(checkout, &status), &|text| {
        format!("the checkout has uncommitted changes to data paths (commit and push them):\n{}", quote(text))
    });
    let log = [&["log", "--format=%h %s", "HEAD", "--not", "--remotes", "--"][..], &specs[..]].concat();
    gave(git(checkout, &log), &|text| {
        format!("the checkout has commits to data paths that no remote branch holds (push them):\n{}", quote(text))
    });
    // behind the upstream as this checkout last fetched it; with no upstream (exit 1, no output) nothing to compare
    if git(checkout, &["rev-parse", "--verify", "--quiet", "@{upstream}"]).is_ok_and(|sha| !sha.trim().is_empty()) {
        let behind = [&["log", "--format=%h %s", "HEAD..@{upstream}", "--"][..], &specs[..]].concat();
        gave(git(checkout, &behind), &|text| {
            format!("the checkout is behind its upstream on data paths (pull first):\n{}", quote(text))
        });
    }
    let batches = git(checkout, &["for-each-ref", "--format=%(refname)"])
        .map(|refs| refs.lines().filter(|r| is_batch_ref(r)).collect::<Vec<_>>().join("\n"));
    gave(batches, &|refs| {
        format!("batch branches exist (accept or reject the batch, then delete them):\n{}", quote(refs))
    });
    out.extend(unfinished_ingest(checkout));

    if !store.join("papers").is_dir() {
        out.push(format!("{} has no papers/ folder: is it the PDF store?", store.display()));
    }
    if target.exists() && !target.is_dir() {
        out.push(format!("{} is not a folder", target.display()));
    } else if target.join(MARKER).is_file() {
        match marker_format(target) {
            Ok(f) if f == FORMAT => {}
            Ok(f) => {
                out.push(format!("{} has format {f}; this build writes format {FORMAT}", target.join(MARKER).display()))
            }
            Err(e) => out.push(e),
        }
    } else if std::fs::read_dir(target).is_ok_and(|mut d| d.next().is_some()) {
        out.push(format!(
            "{} is not empty and is not a Data root (it has no {MARKER}): give a missing or empty folder",
            target.display()
        ));
    }
    let named = [("the checkout", checkout), ("the PDF store", store), ("the target", target)];
    for (i, (a_name, a)) in named.iter().enumerate() {
        for (b_name, b) in &named[i + 1..] {
            if overlap(a, b) {
                out.push(format!(
                    "{a_name} {} and {b_name} {} must be separate folders, neither inside the other",
                    a.display(),
                    b.display()
                ));
            }
        }
    }
    out
}

/// The files to copy: the checkout's data paths, then the PDF store's paper files, each stamped.
fn plan(checkout: &Path, store: &Path) -> Result<Plan, String> {
    let templates: BTreeSet<String> = TEMPLATES.iter().map(|(rel, _)| fold(rel)).collect();
    let mut plan = Plan::default();
    for (rel, path) in data_files(checkout)? {
        let listed = stamp(&path)?;
        plan.stamps.insert(path.clone(), listed);
        if templates.contains(&fold(&rel)) {
            plan.templates.push(rel);
            continue;
        }
        let (source, bytes) = if is_settings(&rel) {
            let kept = settings_bytes(&path)?;
            let len = kept.len() as u64;
            (Source::Settings(path, kept), len)
        } else {
            (Source::Checkout(path), listed.0)
        };
        plan.items.push(Item { rel, source, bytes });
    }
    let have: BTreeMap<String, PathBuf> = plan
        .items
        .iter()
        .filter_map(|i| match &i.source {
            Source::Checkout(p) | Source::Settings(p, _) => Some((fold(&i.rel), p.clone())),
            _ => None,
        })
        .collect();
    let mut stored = Vec::new();
    files_below(store, "", &mut stored)?;
    for (rel, path) in stored {
        let listed = stamp(&path)?;
        plan.stamps.insert(path.clone(), listed);
        if paper_of(&rel).is_none() {
            plan.stray.push(path);
            continue;
        }
        let source = match have.get(&fold(&rel)) {
            Some(checkout) => Source::StoreKept { store: path, checkout: checkout.clone() },
            None => Source::Store(path),
        };
        plan.items.push(Item { rel, source, bytes: listed.0 });
    }
    Ok(plan)
}

/// The SHA-256 the target's file must have: its source's (the PDF store's, for a kept one).
fn want_hash(item: &Item) -> Result<Vec<u8>, String> {
    let path = match &item.source {
        Source::Settings(_, bytes) => return Ok(Sha256::digest(bytes).to_vec()),
        Source::Checkout(p) | Source::Store(p) | Source::StoreKept { store: p, .. } => p,
    };
    digest(path).map_err(|e| format!("cannot read the source {}: {}", path.display(), io_message(&e)))
}

/// What `--dry-run` can tell before copying: the files that would be mismatches. A target file that
/// differs from its source, and a PDF store copy that differs from the file kept from the checkout.
fn differences(plan: &Plan, target: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for item in &plan.items {
        let dest = join_rel(target, &item.rel);
        let compared = match &item.source {
            _ if dest.is_file() => dest,
            Source::StoreKept { checkout, .. } => checkout.clone(),
            _ => continue,
        };
        let got = digest(&compared).map_err(|e| format!("cannot read {}: {}", compared.display(), io_message(&e)));
        match (want_hash(item), got) {
            (Ok(want), Ok(got)) if want == got => {}
            (Ok(_), Ok(_)) => out.push(match &item.source {
                Source::StoreKept { store, .. } => {
                    format!("{}: the PDF store's copy {} differs from the checkout's", item.rel, store.display())
                }
                _ => format!("{}: the target's file differs from its source", item.rel),
            }),
            (Err(e), _) | (_, Err(e)) => out.push(format!("{}: {e}", item.rel)),
        }
    }
    out
}

/// Write the missing file `dest` through a temporary file in its folder and a rename, so the target
/// never holds half a file under its name.
fn write_new(dest: &Path, fill: impl FnOnce(&Path) -> std::io::Result<()>) -> std::io::Result<()> {
    let dir = dest.parent().expect("a file below the target has a parent");
    std::fs::create_dir_all(dir)?;
    let name = dest.file_name().expect("a file has a name").to_string_lossy();
    let tmp = dir.join(format!(".{name}.migrate-tmp"));
    let done = fill(&tmp).and_then(|()| std::fs::rename(&tmp, dest));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

/// Copy the plan into the folder `target`: the templates first, then every file the target lacks. A
/// file it has is never overwritten (the verification compares it). Returns (written, already there).
fn copy(plan: &Plan, target: &Path) -> Result<(usize, usize), String> {
    install_templates(target)?;
    let (mut written, mut there) = (0, 0);
    for item in &plan.items {
        let dest = join_rel(target, &item.rel);
        let done = match &item.source {
            Source::StoreKept { .. } => continue,
            _ if dest.exists() => {
                there += 1;
                continue;
            }
            Source::Checkout(src) | Source::Store(src) => write_new(&dest, |tmp| std::fs::copy(src, tmp).map(drop)),
            Source::Settings(_, bytes) => write_new(&dest, |tmp| std::fs::write(tmp, bytes)),
        };
        done.map_err(|e| format!("cannot copy {} to {}: {}", item.rel, dest.display(), io_message(&e)))?;
        written += 1;
    }
    Ok((written, there))
}

/// Print and count the mismatches: a source file missing in the target or with another SHA-256, a
/// target file that cannot be read in full, a PDF store file that was not copied.
fn verify(plan: &Plan, target: &Path, out: &mut dyn Write) -> Result<usize, String> {
    let mut mismatches = 0;
    let mut found = Vec::new();
    files_below(target, "", &mut found)?;
    // every file of the target, read in full: None for one that cannot be read (reported here)
    let mut hashes: BTreeMap<String, Option<Vec<u8>>> = BTreeMap::new();
    for (rel, path) in found {
        let hash = match digest(&path) {
            Ok(hash) => Some(hash),
            Err(e) => {
                mismatches += 1;
                let _ = writeln!(
                    out,
                    "unreadable: {rel}: {} (a OneDrive placeholder that cannot be downloaded?)",
                    io_message(&e)
                );
                None
            }
        };
        hashes.insert(fold(&rel), hash);
    }
    for item in &plan.items {
        let problem = match (want_hash(item), hashes.get(&fold(&item.rel))) {
            (Err(e), _) => Some(e),
            (Ok(_), None) => Some("missing in the target".to_string()),
            (Ok(_), Some(None)) => None,
            (Ok(want), Some(Some(got))) if want != *got => Some(match &item.source {
                Source::StoreKept { store, .. } => {
                    format!("the PDF store's copy {} differs from the checkout's (SHA-256)", store.display())
                }
                _ => "the target's file differs from its source (SHA-256); it is kept as it is, never overwritten"
                    .to_string(),
            }),
            (Ok(_), Some(Some(_))) => None,
        };
        if let Some(problem) = problem {
            mismatches += 1;
            let _ = writeln!(out, "mismatch: {}: {problem}", item.rel);
        }
    }
    for path in &plan.stray {
        mismatches += 1;
        let _ = writeln!(out, "mismatch: {}: not copied (outside papers/<folder>/ of the PDF store)", path.display());
    }
    Ok(mismatches)
}

/// The source files that are not as the plan listed them: new since the listing, or changed in size
/// or modified time (a settings file: its text without `pdf_store` differs from what was copied).
fn changed_sources(plan: &Plan, checkout: &Path, store: &Path) -> Result<Vec<PathBuf>, String> {
    let settings: BTreeMap<&Path, &[u8]> = plan
        .items
        .iter()
        .filter_map(|i| match &i.source {
            Source::Settings(p, bytes) => Some((p.as_path(), bytes.as_slice())),
            _ => None,
        })
        .collect();
    let mut now = data_files(checkout)?;
    files_below(store, "", &mut now)?;
    let mut changed = Vec::new();
    for (_, path) in now {
        let same = match settings.get(path.as_path()) {
            Some(copied) => settings_bytes(&path).is_ok_and(|bytes| bytes == *copied),
            None => plan.stamps.get(&path).is_some_and(|listed| stamp(&path).is_ok_and(|s| s == *listed)),
        };
        if !same {
            changed.push(path);
        }
    }
    Ok(changed)
}

/// The OneDrive folders of this user, from the variables OneDrive sets.
fn onedrive_roots() -> Vec<PathBuf> {
    ["OneDrive", "OneDriveCommercial", "OneDriveConsumer"]
        .iter()
        .filter_map(std::env::var_os)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .collect()
}

/// Delete the PDF store folder, then the data paths of the checkout, printing each one; nothing at
/// all when a source file is new or changed since the plan listed it (each is printed).
fn delete_sources(plan: &Plan, checkout: &Path, store: &Path, out: &mut dyn Write) -> Result<(), String> {
    let changed = changed_sources(plan, checkout, store)?;
    if !changed.is_empty() {
        for path in &changed {
            let _ = writeln!(out, "changed since it was listed: {}", path.display());
        }
        return Err(format!(
            "{} source file(s) appeared or changed after they were listed and were not verified: nothing was deleted (run again)",
            changed.len()
        ));
    }
    let onedrive = onedrive_roots();
    let mut doomed = vec![store.to_path_buf()];
    doomed.extend(DATA_PATHS.iter().map(|p| join_rel(checkout, p.trim_end_matches('/'))).filter(|p| p.exists()));
    for path in doomed {
        let in_onedrive = onedrive.iter().any(|root| inside(&path, root));
        let gone = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
        gone.map_err(|e| format!("cannot delete {}: {}", path.display(), io_message(&e)))?;
        let note = if in_onedrive { " (inside OneDrive: restorable from the OneDrive recycle bin)" } else { "" };
        let _ = writeln!(out, "deleted {}{note}", path.display());
    }
    Ok(())
}

/// `merlit data migrate`: see the module docs. Err (exit 1) for a refusal, a failed copy, a
/// failed verification or a source changed before the deletion; a failed verification deletes nothing.
pub fn run(o: &Options, out: &mut dyn Write) -> Result<(), String> {
    let abs = |p: &Path| std::path::absolute(p).map_err(|e| format!("cannot make {} absolute: {e}", p.display()));
    let (checkout, target) = (abs(&o.checkout)?, abs(&o.target)?);
    if !checkout.is_dir() {
        return Err(format!("no checkout folder {}", checkout.display()));
    }
    let store = match &o.pdf_store {
        Some(p) => abs(p)?,
        None => old_pdf_store(&checkout)?,
    };
    let refused = refusals(&checkout, &store, &target);
    if !refused.is_empty() {
        let lines: Vec<String> = refused.iter().map(|r| format!("  - {r}")).collect();
        return Err(format!("refused, nothing was copied:\n{}", lines.join("\n")));
    }
    let plan = plan(&checkout, &store)?;
    let (papers, files, bytes, pdfs) = plan.counts();
    let from_store = plan.items.iter().filter(|i| matches!(i.source, Source::Store(_))).count();
    let _ = writeln!(
        out,
        "{} {files} files ({bytes} bytes; {papers} papers, {pdfs} PDFs) into {}: {} from the checkout {}, {from_store} from the PDF store {}",
        if o.dry_run { "would copy" } else { "copying" },
        target.display(),
        files - from_store,
        checkout.display(),
        store.display()
    );
    for rel in &plan.templates {
        let _ = writeln!(out, "replaced by the template of this build: {rel}");
    }
    for path in &plan.stray {
        let _ = writeln!(
            out,
            "not copied (outside papers/<folder>/ of the PDF store; the verification will fail): {}",
            path.display()
        );
    }
    if o.dry_run {
        for line in differences(&plan, &target) {
            let _ = writeln!(out, "would mismatch: {line}");
        }
        let _ = writeln!(out, "dry run: nothing was written");
        return Ok(());
    }

    let made = !target.exists();
    std::fs::create_dir_all(&target).map_err(|e| format!("cannot create {}: {}", target.display(), io_message(&e)))?;
    // the folder exists now, so a link, junction or subst drive on its path resolves: check the overlap again
    if overlap(&target, &checkout) || overlap(&target, &store) {
        let resolved = check::resolved_root(&target);
        if made {
            let _ = std::fs::remove_dir(&target);
        }
        return Err(format!(
            "refused, nothing was copied:\n  - the target {} is {}, which overlaps the checkout or the PDF store",
            target.display(),
            resolved.display()
        ));
    }
    let (written, there) = copy(&plan, &target)?;
    let _ = writeln!(
        out,
        "installed the templates; wrote {written} files ({there} already in the target: compared, never overwritten)"
    );

    let mismatches = verify(&plan, &target, out)?;
    let report = check::check(&target);
    for e in &report.errors {
        let _ = writeln!(out, "check: ERROR {e}");
    }
    let _ =
        writeln!(out, "check: {} ({} papers)", if report.errors.is_empty() { "OK" } else { "FAILED" }, report.papers);
    let _ =
        writeln!(out, "summary: {papers} papers, {files} files, {bytes} bytes, {pdfs} PDFs, {mismatches} mismatches");
    if mismatches > 0 || !report.errors.is_empty() {
        return Err(format!(
            "verification failed ({mismatches} mismatches, {} check errors): nothing was deleted, data_root not written. \
             A target file is never overwritten: after fixing a source, delete that file from the target (or the \
             whole target folder, which is not the Data root yet) and run again",
            report.errors.len()
        ));
    }
    let named = dataroot::set_data_root(&target)?;
    let _ = writeln!(out, "data_root = {} (in {})", named.display(), dataroot::config_path()?.display());
    if !o.delete_sources {
        let _ = writeln!(
            out,
            "verified; the sources are kept (--delete-sources deletes them after a passing verification)"
        );
        return Ok(());
    }
    delete_sources(&plan, &checkout, &store, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// A checkout (a card, a tag list, settings), a PDF store (one PDF) and a target with the plan
    /// copied and verified, in a fresh temp folder: (folder, plan).
    fn copied(name: &str) -> (PathBuf, Plan) {
        let dir = std::env::temp_dir().join(format!("merlit-migrate-unit-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        put(&dir.join("co/papers/P/card.md"), "a card\n");
        put(&dir.join("co/tags.toml"), "[tags]\n");
        put(&dir.join("co/env/PC/settings.toml"), "pdf_store = 'x'\ntheme = \"dark\"\n");
        put(&dir.join("store/papers/P/not_to_use/P.pdf"), "%PDF\n");
        let plan = plan(&dir.join("co"), &dir.join("store")).unwrap();
        std::fs::create_dir_all(dir.join("dr")).unwrap();
        assert_eq!(copy(&plan, &dir.join("dr")).unwrap(), (4, 0));
        assert_eq!(verify(&plan, &dir.join("dr"), &mut Vec::new()).unwrap(), 0);
        (dir, plan)
    }

    #[test]
    fn verify_reports_a_target_file_that_is_missing_or_differs() {
        let (dir, plan) = copied("verify");
        std::fs::remove_file(dir.join("dr/tags.toml")).unwrap();
        put(&dir.join("dr/papers/P/card.md"), "edited in the target\n");
        let mut out = Vec::new();
        assert_eq!(verify(&plan, &dir.join("dr"), &mut out).unwrap(), 2);
        let said = String::from_utf8(out).unwrap();
        assert!(said.contains("mismatch: tags.toml: missing in the target"), "{said}");
        assert!(said.contains("mismatch: papers/P/card.md: the target's file differs from its source"), "{said}");
        // a second copy writes the missing file back and leaves the edited one alone
        assert_eq!(copy(&plan, &dir.join("dr")).unwrap(), (1, 3));
        assert_eq!(std::fs::read_to_string(dir.join("dr/papers/P/card.md")).unwrap(), "edited in the target\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The sources of [`copied`] are all still there.
    fn intact(dir: &Path) -> bool {
        dir.join("store/papers/P/not_to_use/P.pdf").is_file()
            && dir.join("co/papers/P/card.md").is_file()
            && dir.join("co/tags.toml").is_file()
    }

    #[test]
    fn a_source_that_appears_or_changes_after_the_listing_stops_the_deletion() {
        let (dir, plan) = copied("relist");
        let (co, store) = (dir.join("co"), dir.join("store"));
        // a file synced into the store after the listing
        put(&store.join("papers/P/not_to_use/late.pdf"), "%PDF late\n");
        let mut out = Vec::new();
        assert!(delete_sources(&plan, &co, &store, &mut out).unwrap_err().contains("nothing was deleted"));
        assert!(String::from_utf8(out).unwrap().contains("late.pdf"));
        assert!(intact(&dir), "nothing is deleted for a new file");
        std::fs::remove_file(store.join("papers/P/not_to_use/late.pdf")).unwrap();
        // a settings file is compared by its text without pdf_store, not by its stamp
        put(&co.join("env/PC/settings.toml"), "pdf_store = 'x'\ntheme = \"light\"\n");
        let mut out = Vec::new();
        assert!(
            delete_sources(&plan, &co, &store, &mut out).is_err()
                && String::from_utf8(out).unwrap().contains("settings.toml")
        );
        assert!(intact(&dir), "nothing is deleted for an edited settings file");
        put(&co.join("env/PC/settings.toml"), "pdf_store = 'elsewhere'\ntheme = \"dark\"\n");
        // with every source as it was listed, the deletion goes ahead
        delete_sources(&plan, &co, &store, &mut Vec::new()).unwrap();
        assert!(
            !store.exists()
                && !co.join("papers").exists()
                && !co.join("tags.toml").exists()
                && !co.join("env").exists()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_source_edited_after_the_listing_stops_the_deletion() {
        let (dir, plan) = copied("relist-edit");
        put(&dir.join("co/tags.toml"), "[tags]\nflash = \"\"\n");
        let mut out = Vec::new();
        assert!(delete_sources(&plan, &dir.join("co"), &dir.join("store"), &mut out).is_err());
        assert!(
            String::from_utf8(out).unwrap().contains("tags.toml") && intact(&dir),
            "nothing is deleted for an edited file"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pdf_store_is_taken_out_of_the_settings_and_the_rest_kept() {
        let path = Path::new("env/PC/settings.toml");
        let text = "# Machine settings of PC\npdf_store = 'D:/Store'\ntheme = \"dark\"\n  pdf_store_note = 1\n";
        assert_eq!(
            without_pdf_store(text, path).unwrap(),
            "# Machine settings of PC\ntheme = \"dark\"\n  pdf_store_note = 1\n"
        );
        assert_eq!(without_pdf_store("theme = \"dark\"\n", path).unwrap(), "theme = \"dark\"\n");
        // a key the line filter does not see is refused, never copied
        assert!(without_pdf_store("\"pdf_store\" = 'D:/Store'\n", path).unwrap_err().contains("by hand"));
    }

    #[test]
    fn batch_refs_are_local_or_remote_batch_branches() {
        assert!(is_batch_ref("refs/heads/batch/2026-01-01") && is_batch_ref("refs/remotes/origin/batch/2026-01-01"));
        assert!(
            !is_batch_ref("refs/heads/main")
                && !is_batch_ref("refs/heads/feature/batch/x")
                && !is_batch_ref("refs/tags/batch/x")
        );
        assert!(!is_batch_ref("refs/remotes/origin/main"));
    }

    #[test]
    fn store_files_outside_a_paper_folder_are_no_paper_files() {
        assert_eq!(paper_of("papers/2099_X/not_to_use/a.pdf"), Some(fold("2099_X")));
        assert_eq!(paper_of("papers/loose.pdf"), None);
        assert_eq!(paper_of("stray.txt"), None);
    }
}
