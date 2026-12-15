//! `merlit doctor` end to end, with the config and state dirs in temp folders and the keyring on a
//! file (`MERLIT_TEST_KEYRING`): never the real keyring, User config or state.
#![cfg(debug_assertions)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("merlit-doctor-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn merlit(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_merlit"))
        .args(args)
        .current_dir(dir)
        .env("MERLIT_CONFIG_DIR", dir.join("config"))
        .env("MERLIT_STATE_DIR", dir.join("state"))
        .env("MERLIT_TEST_KEYRING", dir.join("keyring.json"))
        .env_remove("MERLIT_DATA")
        .env_remove("MISTRAL_API_KEY")
        .env_remove("OPENALEX_API_KEY")
        .env_remove("CROSSREF_PLUS_TOKEN")
        .output()
        .unwrap()
}

fn text(b: &[u8]) -> String {
    String::from_utf8(b.to_vec()).unwrap()
}

// scenario: installation/Missing Data root fails
// scenario: installation/Missing key only warns
#[test]
fn no_data_root_fails_and_exits_non_zero() {
    let dir = tmp("none");
    let out = merlit(&dir, &["doctor"]);
    let s = text(&out.stdout);
    assert!(!out.status.success(), "{s}");
    assert!(s.lines().any(|l| l.starts_with("fail") && l.contains("Data root")), "{s}");
    assert!(s.contains("fix: merlit data init"), "{s}");
    // missing optional keys warn, each with a fix
    assert!(s.lines().any(|l| l.starts_with("warn") && l.contains("Mistral key")), "{s}");
    assert!(s.contains("keyring set mistral api_key"), "{s}");
}

// scenario: installation/Ready setup passes
// scenario: installation/No key is printed
#[test]
fn a_made_data_root_is_ok_and_keys_are_never_printed() {
    let dir = tmp("ok");
    let root = dir.join("data");
    let init = merlit(&dir, &["data", "init", root.to_str().unwrap()]);
    assert!(init.status.success(), "{}", text(&init.stderr));
    let out = Command::new(env!("CARGO_BIN_EXE_merlit"))
        .args(["doctor", "--data", root.to_str().unwrap()])
        .current_dir(&dir)
        .env("MERLIT_CONFIG_DIR", dir.join("config"))
        .env("MERLIT_STATE_DIR", dir.join("state"))
        .env("MERLIT_TEST_KEYRING", dir.join("keyring.json"))
        .env("OPENALEX_API_KEY", "secret-oa-value")
        .env_remove("MISTRAL_API_KEY")
        .env_remove("CROSSREF_PLUS_TOKEN")
        .output()
        .unwrap();
    let s = text(&out.stdout);
    assert!(out.status.success(), "{s}{}", text(&out.stderr));
    assert!(s.lines().any(|l| l.starts_with("ok") && l.contains("Data root")), "{s}");
    assert!(s.lines().any(|l| l.starts_with("ok") && l.contains("State dir")), "{s}");
    assert!(s.lines().any(|l| l.starts_with("ok") && l.contains("OpenAlex key")), "{s}");
    assert!(!s.contains("secret-oa-value"), "{s}");
}
