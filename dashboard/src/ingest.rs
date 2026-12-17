//! Ingest runs (glossary): the Library's "Add papers". The scan is `merlit ingest scan --json`,
//! run in-process (`merlit_cli::ingest::scan_json`); an upload saves PDFs loose in `papers/` (or
//! in a paper folder, as its supplement); Start writes the run's status file
//! (`dashboard/ingest-<stamp>.json` in the state folder of the Data root, format: the docs of `crates/cli/src/ingest.rs`) and
//! launches `merlit ingest run` detached. The Dashboard never ingests
//! itself: it reads the status file the launcher and its agents update.
//!
//! Loose PDFs (glossary) can be removed: the bin of a scan row sends one to the OS Recycle Bin
//! (`remove_loose`), and every upload is kept in the Upload record (`dashboard/uploads.json` there,
//! `{"uploads": [{"pdf", "uploaded"}]}`), so a scan sends uploads older than `UPLOAD_EXPIRY_DAYS`
//! that are still loose to the Recycle Bin too (`expire_uploads`). A PDF copied in by hand is in no
//! record and is never removed automatically. A PDF of a live Ingest run is never removed.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{json, Value};

use crate::issues::safe_name;
use crate::tasks::{self, BatchSlot, Launcher};
use merlit_cli::ingest::{state_dir, state_file};

const LOCK_NAME: &str = "ingest.lock";
/// Most bytes of the run log the Library receives.
const LOG_TAIL_BYTES: u64 = 16 * 1024;
/// Most bytes of one uploaded PDF (Mistral's own limit is 50 MiB; the scan flags those).
pub const MAX_UPLOAD_BYTES: usize = 200 * 1024 * 1024;
/// The Upload record, in the Dashboard state folder.
const UPLOADS_NAME: &str = "uploads.json";
/// An upload still loose after this many days goes to the Recycle Bin at the next scan.
pub const UPLOAD_EXPIRY_DAYS: i64 = 30;
/// The `uploaded` time format of the Upload record (local time).
const UPLOADED_FORMAT: &str = "%Y-%m-%dT%H:%M:%S";

/// How a Loose PDF is removed: the OS Recycle Bin (`recycle`); tests move it to a folder instead.
pub type Remover = fn(&Path) -> Result<(), String>;

/// Send a file to the OS Recycle Bin (restorable from Explorer).
#[cfg_attr(test, allow(dead_code))]
pub fn recycle(path: &Path) -> Result<(), String> {
    trash::delete(path).map_err(|e| format!("cannot move {} to the Recycle Bin: {e}", path.display()))
}

/// The remover of this build: the Recycle Bin, or in tests a folder under the temp directory,
/// so no test ever touches the real Recycle Bin.
#[cfg(not(test))]
pub const REMOVER: Remover = recycle;
#[cfg(test)]
pub const REMOVER: Remover = test_bin;

/// The test remover: moves the file into `merlit-test-bin-<pid>` under the temp directory.
#[cfg(test)]
pub fn test_bin(path: &Path) -> Result<(), String> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let bin = std::env::temp_dir().join(format!("merlit-test-bin-{}", std::process::id()));
    fs::create_dir_all(&bin).map_err(|e| e.to_string())?;
    let name = format!("{}-{}", N.fetch_add(1, Ordering::Relaxed), path.file_name().unwrap().to_string_lossy());
    fs::rename(path, bin.join(name)).map_err(|e| e.to_string())
}

#[derive(Debug, PartialEq)]
pub enum IngestError {
    /// The request cannot be honoured (bad name, not a PDF, nothing chosen): 422.
    Invalid(String),
    /// A run or a Batch is live, or the file exists: 409.
    Conflict(String),
    Io(String),
}

/// The scan table, as `merlit ingest scan --json` prints it (run in-process): the loose PDFs
/// and supplements with page counts, cost and duplicate checks against the base and the stored PDFs.
pub fn scan(root: &Path) -> Value {
    let rate = merlit_cli::ingest::DEFAULT_RATE;
    merlit_cli::ingest::scan_json(root, &[], rate, &mut std::io::sink()).to_serde()
}

/// A file name kept to letters, digits, `.`, `-`, `_` and spaces, ending in `.pdf`.
pub fn clean_name(name: &str) -> Result<String, IngestError> {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("").trim();
    let cleaned: String = base
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') { c } else { '_' })
        .collect();
    let cleaned = cleaned.trim_start_matches('.').trim().to_string();
    if !cleaned.to_ascii_lowercase().ends_with(".pdf") || cleaned.len() <= 4 {
        return Err(IngestError::Invalid(format!("{name}: only .pdf files can be added")));
    }
    if cleaned.len() > 150 {
        return Err(IngestError::Invalid(format!("{name}: the file name is too long (150 characters at most)")));
    }
    Ok(cleaned)
}

/// Save one uploaded PDF as `papers/<name>` (a new paper) or `papers/<folder>/<name>` (a
/// supplement of that paper); never overwrites. Returns the path relative to the root.
pub fn save_upload(root: &Path, name: &str, bytes: &[u8], supplement_of: Option<&str>) -> Result<String, IngestError> {
    let name = clean_name(name)?;
    if !bytes.starts_with(b"%PDF") {
        return Err(IngestError::Invalid(format!("{name} is not a PDF (no %PDF header)")));
    }
    let rel = match supplement_of.map(str::trim).filter(|s| !s.is_empty()) {
        Some(folder) => {
            if !safe_name(folder) || !root.join("papers").join(folder).join("card.md").is_file() {
                return Err(IngestError::Invalid(format!("no paper folder {folder}")));
            }
            format!("papers/{folder}/{name}")
        }
        None => format!("papers/{name}"),
    };
    let path = root.join(&rel);
    let mut f = fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            IngestError::Conflict(format!("{rel} exists already"))
        } else {
            IngestError::Io(format!("cannot write {rel}: {e}"))
        }
    })?;
    use std::io::Write;
    if let Err(e) = f.write_all(bytes) {
        drop(f);
        let _ = fs::remove_file(&path);
        return Err(IngestError::Io(format!("cannot write {rel}: {e}")));
    }
    Ok(rel)
}

/// Is `pdf` shaped like a Loose PDF: `papers/<name>.pdf` or `papers/<folder>/<name>.pdf`, each part
/// a safe name (same rules as `entry_for` of `merlit ingest`)?
fn loose_shape(pdf: &str) -> bool {
    let parts: Vec<&str> = pdf.split('/').collect();
    parts.first() == Some(&"papers")
        && (parts.len() == 2 || parts.len() == 3)
        && parts[1..].iter().all(|p| safe_name(p))
        && pdf.to_ascii_lowercase().ends_with(".pdf")
}

/// Check a Loose PDF path (shape, and the file exists); Invalid otherwise.
fn check_loose(root: &Path, pdf: &str) -> Result<(), IngestError> {
    if !loose_shape(pdf) {
        return Err(IngestError::Invalid(format!("{pdf}: not a loose PDF or supplement under papers/")));
    }
    if !root.join(pdf).is_file() {
        return Err(IngestError::Invalid(format!("{pdf}: no such file (scan again)")));
    }
    Ok(())
}

/// One queued entry for a chosen PDF (same rules as `entry_for` of `merlit ingest`).
fn entry(root: &Path, pdf: &str) -> Result<Value, IngestError> {
    check_loose(root, pdf)?;
    let parts: Vec<&str> = pdf.split('/').collect();
    let si = parts.len() == 3;
    Ok(json!({
        "pdf": pdf, "kind": if si { "si" } else { "paper" }, "target": if si { Some(parts[1]) } else { None },
        "state": "queued", "step": "", "folder": if si { Some(parts[1]) } else { None }, "error": null,
    }))
}

#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Debug, Serialize, PartialEq)]
pub struct IngestStarted {
    /// The status file, relative to the root.
    pub status: String,
    pub warnings: Vec<String>,
}

/// What `start` refuses before it writes anything (nothing chosen, a run or a Batch live, the lock
/// file, a path that is not a Loose PDF), else the queued entry of each chosen PDF.
pub fn check_start(
    root: &Path,
    pdfs: &[String],
    ingest: &BatchSlot,
    batch: &BatchSlot,
) -> Result<Vec<Value>, IngestError> {
    if pdfs.is_empty() {
        return Err(IngestError::Invalid("no PDF is selected".into()));
    }
    if tasks::slot_alive(ingest) {
        return Err(IngestError::Conflict("an Ingest run is live; wait for it to end".into()));
    }
    if tasks::slot_alive(batch) {
        return Err(IngestError::Conflict("a Batch started from this dashboard is running; wait for it to end".into()));
    }
    let lock = state_file(root, LOCK_NAME);
    if lock.is_file() {
        return Err(IngestError::Conflict(format!(
            "{} exists: an Ingest run is live (started elsewhere). If none is, delete that file.",
            lock.display()
        )));
    }
    tasks::check_unlocked(root).map_err(IngestError::Conflict)?;
    pdfs.iter().map(|p| entry(root, p)).collect()
}

/// Write the status file of the chosen PDFs and launch `<launcher> run <status> --budget B`.
/// Refused while an Ingest run or a Batch started from this server is live, or while the
/// launcher's lock file exists. `on_end` is told how the launcher ended.
#[allow(clippy::too_many_arguments)]
pub fn start(
    root: &Path,
    launcher: &Launcher,
    pdfs: &[String],
    budget: f64,
    ingest: &BatchSlot,
    batch: &BatchSlot,
    stamp: &str,
    on_end: Option<tasks::EndHook>,
) -> Result<IngestStarted, IngestError> {
    let entries = check_start(root, pdfs, ingest, batch)?;
    // the installed CLI must be this server's build (see `tasks::checked_launcher`)
    let launcher = &tasks::checked_launcher(launcher).map_err(IngestError::Invalid)?;
    let status_path = state_file(root, &format!("ingest-{stamp}.json"));
    let rel = status_path.to_string_lossy().into_owned();
    let log = state_file(root, &format!("ingest-{stamp}.log"));
    if status_path.exists() {
        return Err(IngestError::Conflict(format!("{rel} exists already")));
    }
    let status = json!({
        "started": chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
        "pid": null, "budget": budget, "log": log.to_string_lossy(), "entries": entries, "final": null,
    });
    fs::create_dir_all(state_dir(root)).map_err(|e| IngestError::Io(e.to_string()))?;
    fs::write(&status_path, serde_json::to_vec_pretty(&status).unwrap())
        .map_err(|e| IngestError::Io(format!("cannot write {rel}: {e}")))?;
    let mut args = launcher.args.clone();
    args.extend(["run".into(), rel.clone(), "--budget".into(), format!("{budget}")]);
    let (child, warning) = tasks::spawn_detached_args(root, &launcher.program, &args, &log)
        .map_err(|e| IngestError::Io(format!("the launcher did not start: {e}")))?;

    *ingest.lock().unwrap_or_else(|e| e.into_inner()) = Some(tasks::Run::new(child, on_end));
    Ok(IngestStarted { status: rel, warnings: warning.into_iter().collect() })
}
/// An Ingest run is live: the launcher this server started runs, or the lock file exists.
pub fn is_live(root: &Path, ingest: &BatchSlot) -> bool {
    tasks::slot_alive(ingest) || state_file(root, LOCK_NAME).is_file()
}

/// The newest status file, or None.
fn latest(root: &Path) -> Option<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(state_dir(root))
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("ingest-") && n.ends_with(".json"))
        })
        .collect();
    files.sort();
    files.pop()
}

fn tail(path: &Path) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = fs::File::open(path) else { return String::new() };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let _ = f.seek(SeekFrom::Start(len.saturating_sub(LOG_TAIL_BYTES)));
    let mut buf = Vec::new();
    let _ = f.read_to_end(&mut buf);
    let text = String::from_utf8_lossy(&buf).into_owned();
    if len > LOG_TAIL_BYTES {
        text.split_once('\n').map(|(_, t)| t.to_string()).unwrap_or(text)
    } else {
        text
    }
}

/// The newest run: its status file, whether it is live, and the log tail. An entry still
/// queued or processing in a run that is not live is shown as `interrupted`.
/// `live`: the launcher this server started runs, or (none started here) the lock file exists.
pub fn status(root: &Path, ingest: &BatchSlot) -> Value {
    let mut v = run_status(root, ingest);
    v["lock"] = json!(tasks::lock_holder(root));
    v
}

fn run_status(root: &Path, ingest: &BatchSlot) -> Value {
    let Some(path) = latest(root) else { return json!({ "run": null }) };
    let mut run: Value = match fs::read(&path).map(|b| serde_json::from_slice::<Value>(&b)) {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => return json!({ "run": null, "error": format!("{}: {e}", path.display()) }),
        Err(e) => return json!({ "run": null, "error": format!("{}: {e}", path.display()) }),
    };
    let started_here = ingest.lock().unwrap_or_else(|e| e.into_inner()).is_some();
    let live = if started_here { tasks::slot_alive(ingest) } else { state_file(root, LOCK_NAME).is_file() };
    if !live {
        if let Some(entries) = run.get_mut("entries").and_then(Value::as_array_mut) {
            for e in entries {
                if matches!(e.get("state").and_then(Value::as_str), Some("queued" | "processing")) {
                    e["state"] = json!("interrupted");
                }
            }
        }
    }
    let log = run.get("log").and_then(Value::as_str).map(|l| tail(Path::new(l))).unwrap_or_default();
    json!({ "run": run, "file": path.to_string_lossy(), "live": live, "log": log })
}

// ---- Upload record and removal of Loose PDFs ----

#[derive(Debug, Clone, PartialEq, serde::Deserialize, Serialize)]
pub struct Upload {
    /// The PDF, relative to the root (`papers/...`).
    pub pdf: String,
    /// When the Dashboard saved it, local time, `UPLOADED_FORMAT`.
    pub uploaded: String,
}

#[derive(Debug, Default, serde::Deserialize, Serialize)]
struct UploadRecord {
    uploads: Vec<Upload>,
}

fn uploads_path(root: &Path) -> PathBuf {
    state_file(root, UPLOADS_NAME)
}

/// The Upload record; a missing file is empty, an unreadable one an error (never overwritten then).
fn load_uploads(root: &Path) -> Result<Vec<Upload>, IngestError> {
    match fs::read(uploads_path(root)) {
        Ok(b) => serde_json::from_slice::<UploadRecord>(&b).map(|r| r.uploads).map_err(|e| {
            IngestError::Io(format!("the Upload record {UPLOADS_NAME} is malformed ({e}); fix or delete it"))
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(IngestError::Io(format!("cannot read the Upload record {UPLOADS_NAME}: {e}"))),
    }
}

/// Write the Upload record through a temporary file and a rename.
fn save_uploads(root: &Path, uploads: Vec<Upload>) -> Result<(), IngestError> {
    let path = uploads_path(root);
    let io = |e: std::io::Error| IngestError::Io(format!("cannot write the Upload record {UPLOADS_NAME}: {e}"));
    fs::create_dir_all(state_dir(root)).map_err(io)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(&UploadRecord { uploads }).unwrap()).map_err(io)?;
    fs::rename(&tmp, &path).map_err(io)
}

/// Add an upload to the Upload record (`now`: the upload time). A PDF already there gets the new date.
pub fn record_upload(root: &Path, pdf: &str, now: chrono::NaiveDateTime) -> Result<(), IngestError> {
    let mut uploads = load_uploads(root)?;
    uploads.retain(|u| u.pdf != pdf);
    uploads.push(Upload { pdf: pdf.to_string(), uploaded: now.format(UPLOADED_FORMAT).to_string() });
    save_uploads(root, uploads)
}

/// The PDFs of the newest run while it is live and they are queued or processing: never removed.
pub fn busy_pdfs(root: &Path, ingest: &BatchSlot) -> HashSet<String> {
    let st = status(root, ingest);
    if st["live"] != json!(true) {
        return HashSet::new();
    }
    st["run"]["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| matches!(e["state"].as_str(), Some("queued" | "processing")))
        .filter_map(|e| e["pdf"].as_str().map(str::to_string))
        .collect()
}

/// The bin of a scan row: send one Loose PDF to the Recycle Bin (through `remover`) and drop it from
/// the Upload record. Refused (Invalid) for a path that is not a Loose PDF, (Conflict) for a PDF of a
/// live Ingest run.
pub fn remove_loose(root: &Path, pdf: &str, busy: &HashSet<String>, remover: Remover) -> Result<(), IngestError> {
    check_loose(root, pdf)?;
    if busy.contains(pdf) {
        return Err(IngestError::Conflict(format!("{pdf} is in the live Ingest run; wait for it to end")));
    }
    remover(&root.join(pdf)).map_err(IngestError::Io)?;
    // the file is gone: a record that cannot be read or written keeps a stale entry, dropped at a scan
    if let Ok(mut uploads) = load_uploads(root) {
        let n = uploads.len();
        uploads.retain(|u| u.pdf != pdf);
        if uploads.len() != n {
            let _ = save_uploads(root, uploads);
        }
    }
    Ok(())
}

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Expired {
    /// The uploads sent to the Recycle Bin.
    pub removed: Vec<String>,
    /// Uploads that could not be removed (they stay in the record and are tried at the next scan).
    pub warnings: Vec<String>,
}

/// The scan's clean-up: every upload of the record older than `UPLOAD_EXPIRY_DAYS` at `now` that is
/// still a Loose PDF and not in a live run goes to the Recycle Bin; entries whose file is gone (converted
/// or removed) or whose path or date is malformed are dropped.
pub fn expire_uploads(
    root: &Path,
    now: chrono::NaiveDateTime,
    busy: &HashSet<String>,
    remover: Remover,
) -> Result<Expired, IngestError> {
    let uploads = load_uploads(root)?;
    let n = uploads.len();
    let mut kept = Vec::new();
    let mut out = Expired::default();
    for u in uploads {
        if !loose_shape(&u.pdf) || !root.join(&u.pdf).is_file() {
            continue;
        }
        let Ok(at) = chrono::NaiveDateTime::parse_from_str(&u.uploaded, UPLOADED_FORMAT) else { continue };
        if now - at < chrono::Duration::days(UPLOAD_EXPIRY_DAYS) || busy.contains(&u.pdf) {
            kept.push(u);
            continue;
        }
        match remover(&root.join(&u.pdf)) {
            Ok(()) => out.removed.push(u.pdf),
            Err(e) => {
                out.warnings.push(e);
                kept.push(u);
            }
        }
    }
    if kept.len() != n {
        save_uploads(root, kept)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use std::sync::Mutex;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("merlit-ingest-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("papers/2020_Old_paper")).unwrap();
        fs::write(d.join("papers/2020_Old_paper/card.md"), "---\nkey: Old_2020\n---\n").unwrap();
        d
    }

    // scenario: dashboard/PDFs are added without overwriting
    #[test]
    fn upload_names_are_cleaned_and_never_overwrite() {
        let root = tmp("upload");
        assert_eq!(clean_name(r"C:\x\My paper (2024).PDF").unwrap(), "My paper _2024_.PDF");
        assert_eq!(clean_name("../../evil.pdf").unwrap(), "evil.pdf");
        assert!(matches!(clean_name("notes.txt"), Err(IngestError::Invalid(_))));
        assert!(matches!(clean_name(".pdf"), Err(IngestError::Invalid(_))));
        assert_eq!(save_upload(&root, "a.pdf", b"%PDF-1.7 x", None).unwrap(), "papers/a.pdf");
        assert!(matches!(save_upload(&root, "a.pdf", b"%PDF-1.7 y", None), Err(IngestError::Conflict(_))));
        assert_eq!(fs::read(root.join("papers/a.pdf")).unwrap(), b"%PDF-1.7 x");
        assert!(matches!(save_upload(&root, "b.pdf", b"<html>", None), Err(IngestError::Invalid(_))));
        assert_eq!(
            save_upload(&root, "si.pdf", b"%PDF", Some("2020_Old_paper")).unwrap(),
            "papers/2020_Old_paper/si.pdf"
        );
        assert!(matches!(save_upload(&root, "si.pdf", b"%PDF", Some("..")), Err(IngestError::Invalid(_))));
        assert!(matches!(save_upload(&root, "si.pdf", b"%PDF", Some("Nope")), Err(IngestError::Invalid(_))));
    }

    fn stub(root: &Path) -> Launcher {
        let script = root.join("stub.py");
        fs::write(&script, "import sys, time\nprint('stub', ' '.join(sys.argv[1:]), flush=True)\ntime.sleep(3)\n")
            .unwrap();
        Launcher { program: "python".into(), args: vec![script.display().to_string()] }
    }

    // scenario: dashboard/Ingest run is followed
    #[test]
    fn start_writes_the_status_file_and_refuses_a_second_run() {
        let root = tmp("start");
        fs::write(root.join("papers/a.pdf"), b"%PDF").unwrap();
        fs::write(root.join("papers/2020_Old_paper/s.pdf"), b"%PDF").unwrap();
        let (ingest, batch) = (Mutex::new(None), Mutex::new(None));
        let l = stub(&root);
        let pdfs = vec!["papers/a.pdf".to_string(), "papers/2020_Old_paper/s.pdf".to_string()];
        assert!(matches!(start(&root, &l, &[], 3.0, &ingest, &batch, "t0", None), Err(IngestError::Invalid(_))));
        assert!(matches!(
            start(&root, &l, &["papers/../x.pdf".into()], 3.0, &ingest, &batch, "t0", None),
            Err(IngestError::Invalid(_))
        ));
        let s = start(&root, &l, &pdfs, 2.5, &ingest, &batch, "t1", None).unwrap();
        assert_eq!(s.status, state_file(&root, "ingest-t1.json").to_string_lossy());
        let v: Value = serde_json::from_slice(&fs::read(root.join(&s.status)).unwrap()).unwrap();
        assert_eq!(v["entries"][0]["kind"], "paper");
        assert_eq!(v["entries"][1]["target"], "2020_Old_paper");
        assert_eq!(v["budget"], 2.5);
        assert!(matches!(start(&root, &l, &pdfs, 3.0, &ingest, &batch, "t2", None), Err(IngestError::Conflict(_))));
        let st = status(&root, &ingest);
        assert_eq!(st["live"], true);
        assert_eq!(st["run"]["entries"][0]["state"], "queued");
        // the stub ends without touching the file: its unfinished entries read as interrupted
        for _ in 0..100 {
            if !tasks::slot_alive(&ingest) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let st = status(&root, &ingest);
        assert_eq!(st["live"], false);
        assert_eq!(st["run"]["entries"][1]["state"], "interrupted");
        assert!(st["log"].as_str().unwrap().contains("ingest-t1.json --budget 2.5"));
    }

    // scenario: dashboard/Live Batch refuses an Ingest run
    #[test]
    fn a_lock_file_or_a_live_batch_refuses_start() {
        let root = tmp("lock");
        fs::write(root.join("papers/a.pdf"), b"%PDF").unwrap();
        let (ingest, batch) = (Mutex::new(None), Mutex::new(None));
        let l = stub(&root);
        let pdfs = vec!["papers/a.pdf".to_string()];
        fs::create_dir_all(state_dir(&root)).unwrap();
        fs::write(state_file(&root, LOCK_NAME), "1").unwrap();
        assert!(matches!(start(&root, &l, &pdfs, 3.0, &ingest, &batch, "a", None), Err(IngestError::Conflict(_))));
        fs::remove_file(state_file(&root, LOCK_NAME)).unwrap();
        let child = Command::new("python").args(["-c", "import time; time.sleep(3)"]).spawn().unwrap();
        *batch.lock().unwrap() = Some(child.into());
        assert!(matches!(start(&root, &l, &pdfs, 3.0, &ingest, &batch, "a", None), Err(IngestError::Conflict(_))));
        assert_eq!(status(&root, &ingest), json!({ "run": null, "lock": null }));
    }

    // scenario: dashboard/Locked Data root is shown and refuses a start
    // scenario: ingest-runs/Another desktop holding the Data root lock refuses it
    #[test]
    fn the_data_root_lock_refuses_start_and_shows_in_the_status() {
        let root = tmp("data-lock");
        fs::write(root.join("papers/a.pdf"), b"%PDF").unwrap();
        let (ingest, batch) = (Mutex::new(None), Mutex::new(None));
        let pdfs = vec!["papers/a.pdf".to_string()];
        fs::write(
            root.join(".lock"),
            "machine = \"OTHER\"\nkind = \"batch\"\nstarted = \"2026-12-11T09:00:00\"\npid = 7\n",
        )
        .unwrap();
        let Err(IngestError::Conflict(why)) = start(&root, &stub(&root), &pdfs, 3.0, &ingest, &batch, "a", None) else {
            panic!("start must be refused")
        };
        assert!(why.contains("OTHER") && why.contains("batch"), "{why}");
        assert_eq!(status(&root, &ingest)["lock"]["machine"], "OTHER");
    }

    fn at(text: &str) -> chrono::NaiveDateTime {
        chrono::NaiveDateTime::parse_from_str(text, UPLOADED_FORMAT).unwrap()
    }

    fn record(root: &Path) -> Vec<String> {
        load_uploads(root).unwrap().into_iter().map(|u| format!("{} {}", u.pdf, u.uploaded)).collect()
    }

    // scenario: dashboard/Old uploads are cleared
    #[test]
    fn uploads_are_recorded_and_expire_after_30_days_hand_copies_never() {
        let root = tmp("expire");
        for p in ["papers/old.pdf", "papers/new.pdf", "papers/hand.pdf", "papers/2020_Old_paper/si.pdf"] {
            fs::write(root.join(p), b"%PDF").unwrap();
        }
        record_upload(&root, "papers/old.pdf", at("2026-10-01T10:00:00")).unwrap();
        record_upload(&root, "papers/2020_Old_paper/si.pdf", at("2026-10-01T10:00:00")).unwrap();
        record_upload(&root, "papers/new.pdf", at("2026-11-20T10:00:00")).unwrap();
        record_upload(&root, "papers/gone.pdf", at("2026-10-01T10:00:00")).unwrap(); // converted since
                                                                                     // 29 days 23 h after the oldest upload: nothing is due yet, the gone entry is dropped
        let e = expire_uploads(&root, at("2026-10-31T09:00:00"), &HashSet::new(), test_bin).unwrap();
        assert_eq!(e, Expired::default());
        assert_eq!(record(&root).len(), 3);
        // a PDF of the live run is kept even when due
        let busy: HashSet<String> = ["papers/old.pdf".to_string()].into();
        let e = expire_uploads(&root, at("2026-11-26T12:00:00"), &busy, test_bin).unwrap();
        assert_eq!(e.removed, vec!["papers/2020_Old_paper/si.pdf"]);
        assert!(root.join("papers/old.pdf").is_file() && !root.join("papers/2020_Old_paper/si.pdf").exists());
        let e = expire_uploads(&root, at("2026-11-26T12:00:00"), &HashSet::new(), test_bin).unwrap();
        assert_eq!(e.removed, vec!["papers/old.pdf"]);
        // the recent upload and the hand copy stay; only the recent upload is left in the record
        assert!(root.join("papers/new.pdf").is_file() && root.join("papers/hand.pdf").is_file());
        assert_eq!(record(&root), vec!["papers/new.pdf 2026-11-20T10:00:00"]);
        // a remover that fails keeps the entry and reports it
        fn refuse(_: &Path) -> Result<(), String> {
            Err("no bin".into())
        }
        let e = expire_uploads(&root, at("2027-01-01T00:00:00"), &HashSet::new(), refuse).unwrap();
        assert_eq!((e.removed.len(), e.warnings), (0, vec!["no bin".to_string()]));
        assert_eq!(record(&root).len(), 1);
        // a malformed record is an error and is never overwritten
        fs::write(uploads_path(&root), b"{not json").unwrap();
        assert!(matches!(
            expire_uploads(&root, at("2027-01-01T00:00:00"), &HashSet::new(), test_bin),
            Err(IngestError::Io(_))
        ));
        assert!(matches!(record_upload(&root, "papers/x.pdf", at("2027-01-01T00:00:00")), Err(IngestError::Io(_))));
        assert_eq!(fs::read(uploads_path(&root)).unwrap(), b"{not json");
    }

    // scenario: dashboard/Removed PDF goes to the Recycle Bin
    #[test]
    fn remove_loose_takes_only_a_loose_pdf_not_in_a_live_run() {
        let root = tmp("remove");
        fs::write(root.join("papers/a.pdf"), b"%PDF").unwrap();
        fs::write(root.join("papers/b.pdf"), b"%PDF").unwrap();
        fs::write(root.join("papers/2020_Old_paper/s.pdf"), b"%PDF").unwrap();
        fs::write(root.join("papers/2020_Old_paper/notes.txt"), b"x").unwrap();
        record_upload(&root, "papers/a.pdf", at("2026-11-26T10:00:00")).unwrap();
        let none = HashSet::new();
        for bad in [
            "papers/../x.pdf",
            "../papers/a.pdf",
            "papers/2020_Old_paper/card.md",
            "papers/2020_Old_paper/notes.txt",
            "C:/x/a.pdf",
            "papers/missing.pdf",
            "papers/a/b/c.pdf",
            "papers\\a.pdf",
        ] {
            assert!(matches!(remove_loose(&root, bad, &none, test_bin), Err(IngestError::Invalid(_))), "{bad}");
        }
        let busy: HashSet<String> = ["papers/b.pdf".to_string()].into();
        assert!(matches!(remove_loose(&root, "papers/b.pdf", &busy, test_bin), Err(IngestError::Conflict(_))));
        assert!(root.join("papers/b.pdf").is_file());
        remove_loose(&root, "papers/a.pdf", &none, test_bin).unwrap();
        remove_loose(&root, "papers/2020_Old_paper/s.pdf", &none, test_bin).unwrap();
        assert!(!root.join("papers/a.pdf").exists() && !root.join("papers/2020_Old_paper/s.pdf").exists());
        assert!(record(&root).is_empty());
        assert!(root.join("papers/2020_Old_paper/card.md").is_file());
    }
}
