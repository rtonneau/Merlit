//! tests/test_tasks.py `test_run_agent_kills_the_tree_when_waiting_is_interrupted[KeyboardInterrupt]`:
//! a Ctrl-C while the agent runs kills its process tree and is raised as [`Fault::Interrupted`].
//! A test binary of its own: the Ctrl-C flag is global to the process, so it must not reach the
//! tests of tests/tasks.rs running in parallel.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use literarthur_cli::tasks::{proc, Fault};

/// A stub `claude` that would run for a minute (a sleeping grandchild on Windows: ping).
fn sleeper(dir: &Path) -> PathBuf {
    if cfg!(windows) {
        let p = dir.join("claude.cmd");
        std::fs::write(&p, "@echo off\r\necho started\r\nping -n 60 127.0.0.1 >NUL\r\n").unwrap();
        p
    } else {
        let p = dir.join("claude");
        std::fs::write(&p, "#!/bin/sh\necho started\nsleep 60\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        p
    }
}

#[test]
fn run_agent_kills_the_tree_when_waiting_is_interrupted() {
    let dir = std::env::temp_dir().join(format!("la-tasks-interrupt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let claude = sleeper(&dir);
    let command = vec![claude.to_string_lossy().into_owned()];
    let started = Instant::now();
    let ctrl_c = std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(2));
        proc::set_interrupted(true);
    });
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_literarthur"));
    let result = proc::run_agent(&command, "Write a note.", &dir, &dir, 120, &dir.join("a.log"), &exe);
    ctrl_c.join().unwrap();
    proc::set_interrupted(false);
    assert_eq!(result, Err(Fault::Interrupted));
    assert!(started.elapsed() < Duration::from_secs(30), "the wait outlived the kill: {:?}", started.elapsed());
    // the tree is gone: the log is no longer held open by the sleeping grandchild
    std::fs::remove_dir_all(&dir).unwrap();
}
