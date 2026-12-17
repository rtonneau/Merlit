//! The Data root lock: `<Data root>/.lock`, taken by a Batch (`tasks run`) and by an Ingest run
//! (`ingest run`), so two desktops sharing a synced Data root never run one at once (ADR 0016).
//!
//! The file is TOML: `machine`, `kind` (`batch` or `ingest`), `started` (local time) and `pid`. A
//! second start refuses and names the holder. On the same machine a lock whose pid is gone is
//! reclaimed with a warning; a lock of another machine is removed only by `tasks unlock --force`.
//! The lock is advisory: with sync delay two desktops can still race within seconds.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const LOCK_FILE: &str = ".lock";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Holder {
    pub machine: String,
    pub kind: String,
    pub started: String,
    pub pid: i64,
}

impl Holder {
    pub fn describe(&self) -> String {
        format!("{} ({}, started {}, pid {})", self.machine, self.kind, self.started, self.pid)
    }
}

pub fn path(root: &Path) -> PathBuf {
    root.join(LOCK_FILE)
}

/// The holder of the lock; None when there is none, Err when the file cannot be read.
pub fn read(root: &Path) -> Result<Option<Holder>, String> {
    let p = path(root);
    match std::fs::read_to_string(&p) {
        Ok(text) => toml::from_str(&text).map(Some).map_err(|e| format!("cannot read {}: {e}", p.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", p.display())),
    }
}

/// A held lock; the file is removed when this is dropped (also on an error or an interrupt that returns).
#[derive(Debug)]
pub struct Guard {
    path: PathBuf,
    holder: Holder,
}

impl Drop for Guard {
    fn drop(&mut self) {
        // only our own lock: a forced unlock may have given the root to another run
        if let Ok(text) = std::fs::read_to_string(&self.path) {
            if toml::from_str::<Holder>(&text).is_ok_and(|h| h == self.holder) {
                let _ = std::fs::remove_file(&self.path);
            }
        }
    }
}

/// The refusal of a start while `h` holds the lock.
pub fn refusal(h: &Holder) -> String {
    format!(
        "the Data root is locked by {}; wait for it to end, or if it is gone run `merlit tasks unlock --force`",
        h.describe()
    )
}

/// A lock of this machine whose process is gone: free to reclaim.
pub fn is_stale(h: &Holder, machine: &str, alive: &dyn Fn(i64) -> bool) -> bool {
    h.machine == machine && !alive(h.pid)
}

/// Take the lock of `root` for a run of `kind`, as `machine` (`alive` says whether a pid runs).
/// Err: the refusal naming the holder. A stale lock of this machine is reclaimed, said on `warn`.
pub fn take_as(
    root: &Path,
    kind: &str,
    machine: &str,
    alive: &dyn Fn(i64) -> bool,
    warn: &mut dyn Write,
) -> Result<Guard, String> {
    let holder = Holder {
        machine: machine.into(),
        kind: kind.into(),
        started: chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
        pid: std::process::id() as i64,
    };
    let p = path(root);
    // written whole to a temp file, then linked into place: a reader never sees half a lock, and
    // the link fails when a lock exists (no overwrite)
    let tmp = root.join(format!("{LOCK_FILE}.{}.tmp", holder.pid));
    let text = toml::to_string(&holder).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, &text).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    let result = (|| {
        for _ in 0..2 {
            let linked = std::fs::hard_link(&tmp, &p).or_else(|e| {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    return Err(e);
                }
                // a file system without hard links (FAT, some network or cloud mounts): create the lock
                // in place, still never over an existing one. shortcut: a reader may see it half
                // written for an instant; `tasks unlock --force` clears one left half written.
                let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&p)?;
                f.write_all(text.as_bytes())
            });
            match linked {
                Ok(()) => return Ok(Guard { path: p.clone(), holder: holder.clone() }),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let held =
                        read(root).map_err(|e| format!("{e}; if no run is live, run `merlit tasks unlock --force`"))?;
                    let Some(held) = held else { continue };
                    if is_stale(&held, machine, alive) {
                        let _ = writeln!(warn, "warning: reclaiming the stale lock of {}", held.describe());
                        // only the stale holder we saw. shortcut: a run that takes the lock between this
                        // read and the remove is still removed; accepted, the lock is advisory (ADR 0016).
                        if read(root).ok().flatten().as_ref() == Some(&held) {
                            let _ = std::fs::remove_file(&p);
                        }
                        continue;
                    }
                    return Err(refusal(&held));
                }
                Err(e) => return Err(format!("cannot write {}: {e}", p.display())),
            }
        }
        Err(format!("cannot take {}", p.display()))
    })();
    let _ = std::fs::remove_file(&tmp);
    result
}

/// [`take_as`] for this machine and this system's processes; the warning goes to stderr.
pub fn take(root: &Path, kind: &str) -> Result<Guard, String> {
    take_as(root, kind, &crate::settings::machine_name(), &crate::ingest::pid_alive, &mut std::io::stderr())
}

/// `tasks unlock [--force]`: print the lock, then remove it when it is stale on this machine, or
/// when `force` (also an unreadable one, shown as its raw text). The exit code (1: refused).
pub fn unlock_as(
    root: &Path,
    force: bool,
    machine: &str,
    alive: &dyn Fn(i64) -> bool,
    out: &mut dyn Write,
) -> Result<u8, String> {
    let p = path(root);
    let raw = match std::fs::read_to_string(&p) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let _ = writeln!(out, "no lock");
            return Ok(0);
        }
        Err(_) => String::new(),
    };
    let held = toml::from_str::<Holder>(&raw).ok();
    match &held {
        Some(h) => {
            let _ = writeln!(out, "lock held by {}", h.describe());
        }
        None => {
            let shown =
                if raw.trim().is_empty() { "unreadable".to_string() } else { format!("unreadable: {}", raw.trim()) };
            let _ = writeln!(out, "lock file is {shown}");
        }
    }
    if !force && !held.as_ref().is_some_and(|h| is_stale(h, machine, alive)) {
        let _ = writeln!(out, "error: not removed; if that run is gone, run `merlit tasks unlock --force`");
        return Ok(1);
    }
    std::fs::remove_file(&p).map_err(|e| format!("cannot remove {}: {e}", p.display()))?;
    let _ = writeln!(out, "lock removed");
    Ok(0)
}

pub fn unlock(root: &Path, force: bool, out: &mut dyn Write) -> Result<u8, String> {
    unlock_as(root, force, &crate::settings::machine_name(), &crate::ingest::pid_alive, out)
}
