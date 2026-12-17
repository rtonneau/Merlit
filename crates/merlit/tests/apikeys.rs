//! `merlit apikeys` end to end, on a keyring file (`MERLIT_TEST_KEYRING`, honoured by the
//! debug binary only): never the real keyring. The lookup rules (environment, own entry, Python
//! entry) are tested in `crates/cli/src/apikeys.rs`, ported from tests/test_apikeys.py:
//! test_env_wins_over_keyring → env_wins_over_keyring, test_keyring_fallback_and_absent →
//! keyring_fallback_and_absent, test_missing_or_failing_keyring_is_absent → the same name,
//! test_store_without_keyring_raises → a_failing_store_names_the_error_kind_only (the keyring is
//! built in), test_status_never_holds_a_value, test_store_and_clear →
//! store_writes_only_the_own_entry_and_clear_removes_both, test_store_refuses; test_redact went
//! with `apikeys.redact`, which had no caller (each client redacts its own secrets). The CLI cases
//! are here.
#![cfg(debug_assertions)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use merlit_cli::apikeys::{spec, FileVault, Vault};
use serde_json::{json, Value};

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("merlit-apikeys-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn bin(dir: &Path, args: &[&str], stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_merlit"))
        .args(args)
        .current_dir(dir)
        .env("MERLIT_TEST_KEYRING", dir.join("keyring.json"))
        .env_remove("OPENALEX_API_KEY")
        .env_remove("CROSSREF_PLUS_TOKEN")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

fn text(b: &[u8]) -> String {
    String::from_utf8(b.to_vec()).unwrap()
}

// scenario: external-services/Set writes only this tool's entry
#[test]
fn cli_set_reads_stdin_and_prints_status() {
    let dir = tmp("set");
    let out = bin(&dir, &["apikeys", "set", "crossref"], "tok-1\n");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let vault = FileVault::new(dir.join("keyring.json"));
    assert_eq!(vault.read_own(spec("crossref").unwrap()).unwrap().as_deref(), Some("tok-1"));
    assert_eq!(vault.read_legacy(spec("crossref").unwrap()).unwrap(), None); // only this tool's entry
    let printed = text(&out.stdout);
    assert_eq!(
        printed,
        "{\"label\": \"Crossref Metadata Plus API key\", \"env\": \"CROSSREF_PLUS_TOKEN\", \"set\": true, \"source\": \"keyring\"}\n"
    );
    assert!(!printed.contains("tok-1"));
}

// scenario: external-services/Clear removes both entries
// scenario: external-services/Status never holds a value
#[test]
fn cli_status_json_and_clear() {
    let dir = tmp("clear");
    let vault = FileVault::new(dir.join("keyring.json"));
    vault.write_legacy(spec("openalex").unwrap(), "k").unwrap(); // a key the Python tools stored
    let out = bin(&dir, &["apikeys", "status", "--json"], "");
    assert!(out.status.success());
    let st: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        st["openalex"],
        json!({"label": "OpenAlex API key", "env": "OPENALEX_API_KEY", "set": true, "source": "keyring"})
    );
    let out = bin(&dir, &["apikeys", "status"], "");
    assert_eq!(
        text(&out.stdout),
        "openalex   OpenAlex API key                 set (keyring)\ncrossref   Crossref Metadata Plus API key   not set\n"
    );
    let out = bin(&dir, &["apikeys", "clear", "openalex"], "");
    assert!(out.status.success());
    assert_eq!(serde_json::from_slice::<Value>(&out.stdout).unwrap()["set"], false);
    assert_eq!(vault.read_legacy(spec("openalex").unwrap()).unwrap(), None);
}

// scenario: external-services/Bad values are refused
#[test]
fn cli_errors() {
    let dir = tmp("errors");
    let out = bin(&dir, &["apikeys", "set", "openalex"], "");
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("error: empty value for OpenAlex API key"), "{}", text(&out.stderr));
    let out = bin(&dir, &["apikeys", "set", "openalex"], "a b");
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("must not contain white space"));
    let out = bin(&dir, &["apikeys", "set", "nope"], "x");
    assert_eq!(out.status.code(), Some(2));
    assert!(!dir.join("keyring.json").exists());
}
