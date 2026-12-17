//! The Data root lock (`.lock`): take and release, refusal, stale reclaim, forced unlock.

use std::path::PathBuf;
use std::process::Command;

use merlit_cli::lock::{self, Holder};

fn temp_root(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("merlit-lock-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

const ALIVE: &dyn Fn(i64) -> bool = &|_| true;
const DEAD: &dyn Fn(i64) -> bool = &|_| false;

fn write_holder(root: &std::path::Path, machine: &str) {
    let h = Holder { machine: machine.into(), kind: "ingest".into(), started: "2026-12-11T09:00:00".into(), pid: 4242 };
    std::fs::write(lock::path(root), toml::to_string(&h).unwrap()).unwrap();
}

// scenario: data-root/Lock names its holder and is released
#[test]
fn take_writes_the_holder_and_drop_releases() {
    let root = temp_root("take");
    let g = lock::take_as(&root, "batch", "PC-A", ALIVE, &mut Vec::new()).unwrap();
    let h = lock::read(&root).unwrap().unwrap();
    assert_eq!((h.machine.as_str(), h.kind.as_str(), h.pid), ("PC-A", "batch", std::process::id() as i64));
    assert!(h.started.len() == 19, "{h:?}");
    drop(g);
    assert!(!lock::path(&root).exists());
}

// scenario: data-root/Second start is refused
#[test]
fn a_second_start_refuses_and_names_the_holder() {
    let root = temp_root("refuse");
    let _g = lock::take_as(&root, "batch", "PC-A", ALIVE, &mut Vec::new()).unwrap();
    for machine in ["PC-A", "PC-B"] {
        let why = lock::take_as(&root, "ingest", machine, ALIVE, &mut Vec::new()).unwrap_err();
        assert!(why.contains("PC-A") && why.contains("batch") && why.contains("started"), "{why}");
    }
    // the refused start did not remove the holder's lock
    assert!(lock::path(&root).exists());
}

// scenario: data-root/Stale lock of this machine is reclaimed
// scenario: data-root/Lock of another machine is kept
#[test]
fn a_stale_lock_of_this_machine_is_reclaimed_with_a_warning_but_not_another_machines() {
    let root = temp_root("stale");
    write_holder(&root, "PC-A");
    let mut warn = Vec::new();
    let g = lock::take_as(&root, "batch", "PC-A", DEAD, &mut warn).unwrap();
    assert!(String::from_utf8(warn).unwrap().contains("stale"));
    assert_eq!(lock::read(&root).unwrap().unwrap().kind, "batch");
    drop(g);

    // another machine's pid means nothing here: refused even if "dead"
    write_holder(&root, "PC-B");
    let why = lock::take_as(&root, "batch", "PC-A", DEAD, &mut Vec::new()).unwrap_err();
    assert!(why.contains("PC-B"), "{why}");
}

#[test]
fn unlock_needs_force_for_another_machine() {
    let root = temp_root("unlock");
    write_holder(&root, "PC-B");
    let mut out = Vec::new();
    assert_eq!(lock::unlock_as(&root, false, "PC-A", DEAD, &mut out).unwrap(), 1);
    assert!(lock::path(&root).exists());
    assert_eq!(lock::unlock_as(&root, true, "PC-A", DEAD, &mut out).unwrap(), 0);
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("PC-B") && text.contains("lock removed"), "{text}");
    assert!(!lock::path(&root).exists());
    // nothing to remove
    let mut out = Vec::new();
    assert_eq!(lock::unlock_as(&root, true, "PC-A", DEAD, &mut out).unwrap(), 0);
}

#[test]
fn tasks_unlock_force_removes_the_lock_from_the_command_line() {
    let root = temp_root("cli");
    write_holder(&root, "OTHER-DESKTOP");
    let run = |args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_merlit"))
            .arg("--root")
            .arg(&root)
            .args(["tasks", "unlock"])
            .args(args)
            .output()
            .unwrap();
        (o.status.code(), String::from_utf8_lossy(&o.stdout).into_owned())
    };
    let (code, out) = run(&[]);
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("OTHER-DESKTOP") && lock::path(&root).exists());
    let (code, out) = run(&["--force"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("OTHER-DESKTOP") && !lock::path(&root).exists());
}

// scenario: data-root/Batch refuses while locked
#[test]
fn a_batch_refuses_while_the_lock_is_held() {
    let root = temp_root("batch");
    std::fs::create_dir_all(root.join("tasks")).unwrap();
    std::fs::write(root.join("tasks/t.md"), "---\nstatus: queued\n---\nbody\n").unwrap();
    write_holder(&root, "OTHER-DESKTOP");
    let o =
        Command::new(env!("CARGO_BIN_EXE_merlit")).arg("--root").arg(&root).args(["tasks", "run"]).output().unwrap();
    let out = String::from_utf8_lossy(&o.stdout);
    assert_eq!(o.status.code(), Some(1), "{out}");
    assert!(out.contains("OTHER-DESKTOP") && out.contains("ingest"), "{out}");
    assert!(lock::path(&root).exists());
}

#[test]
fn an_empty_lock_blocks_a_start_but_unlock_force_removes_it() {
    let root = temp_root("empty");
    std::fs::write(lock::path(&root), "").unwrap();
    let why = lock::take_as(&root, "batch", "PC-A", DEAD, &mut Vec::new()).unwrap_err();
    assert!(why.contains("unlock --force"), "{why}");
    let mut out = Vec::new();
    assert_eq!(lock::unlock_as(&root, false, "PC-A", DEAD, &mut out).unwrap(), 1);
    assert!(lock::path(&root).exists());
    assert_eq!(lock::unlock_as(&root, true, "PC-A", DEAD, &mut out).unwrap(), 0);
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("unreadable") && text.contains("lock removed"), "{text}");
    assert!(!lock::path(&root).exists());
    // no temp file is left behind by a take
    drop(lock::take_as(&root, "batch", "PC-A", DEAD, &mut Vec::new()).unwrap());
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
}
