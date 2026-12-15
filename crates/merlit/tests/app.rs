//! `merlit app` end to end. No test opens a window: they read the built binary, and run the one
//! system where `merlit app` only explains.

use std::process::Command;

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_merlit"))
}

// `merlit app` takes the Dashboard's options (the port, the launchers), and is listed beside it.
#[test]
fn app_help_lists_the_dashboard_options() {
    let out = bin().args(["app", "--help"]).output().unwrap();
    assert!(out.status.success());
    let help = String::from_utf8_lossy(&out.stdout);
    for option in ["--port", "--data", "--launcher"] {
        assert!(help.contains(option), "{option} missing from:\n{help}");
    }
    let top = String::from_utf8_lossy(&bin().arg("--help").output().unwrap().stdout).into_owned();
    assert!(top.lines().any(|l| l.trim_start().starts_with("app ")), "{top}");
}

// scenario: desktop-app/Icon start shows no terminal
// The manifest is stored as plain text in the resources of the executable.
#[cfg(windows)]
#[test]
fn the_windows_binary_carries_the_console_manifest_setting() {
    let exe = std::fs::read(env!("CARGO_BIN_EXE_merlit")).unwrap();
    let has = |needle: &str| exe.windows(needle.len()).any(|w| w == needle.as_bytes());
    assert!(has("<consoleAllocationPolicy"), "manifest setting missing");
    assert!(has(">detached</consoleAllocationPolicy>"), "setting is not detached");
}

// scenario: desktop-app/System without a window is told
#[cfg(not(any(windows, target_os = "macos")))]
#[test]
fn app_on_a_system_without_a_window_names_the_dashboard_command() {
    let out = bin().arg("app").output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("`merlit dashboard`"), "{err}");
}
