//! `merlit dedup` end to end. The matching rules are tested in the core (crates/core/src/dedup.rs,
//! ported from tests/test_dedup.py); here the binary reads a temp base, answers JSON, and finds a
//! byte-identical file in a paper's not_to_use/ (test_identical_to_a_stored_pdf).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::{json, Value};

const FOLDER: &str = "2020_Gao_Kinetic_Model_PFAS_Electron_Beam";
const TITLE: &str = "Kinetic Model of Perfluoroalkyl Substances Removal via Electron Beam Irradiation";
const OTHER: &str = "Spatial tracking of molecular species in track structure simulations";

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("merlit-dedup-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn add_card(root: &Path, folder: &str, key: &str, title: &str, doi: &str) {
    let d = root.join("papers").join(folder);
    std::fs::create_dir_all(&d).unwrap();
    let doi = if doi.is_empty() { "      # none" } else { doi };
    std::fs::write(d.join("card.md"), format!("---\nkey: {key}\ntitle: \"{title}\"\ndoi: {doi}\n---\n")).unwrap();
}

/// The base of tests/test_dedup.py's `root` fixture.
fn base(name: &str) -> PathBuf {
    let root = tmp(name);
    std::fs::write(root.join("tags.toml"), "[tags]\nflash = \"x\"\n").unwrap();
    add_card(&root, FOLDER, "Gao_2020", TITLE, "");
    add_card(&root, "2023_Velten_Spatial", "Velten_2023", OTHER, "10.1016/j.radphyschem.2023.111194");
    root
}

fn bin(args: &[&str], stdin: Option<&Value>) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_merlit"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(v) = stdin {
        child.stdin.take().unwrap().write_all(v.to_string().as_bytes()).unwrap();
    }
    child.wait_with_output().unwrap()
}

fn answer(o: &Output) -> Value {
    assert!(o.status.success(), "stderr: {}", String::from_utf8_lossy(&o.stderr));
    serde_json::from_slice(&o.stdout).unwrap()
}

#[test]
fn records_reads_the_cards_title_and_empty_doi() {
    let root = base("records");
    let got = answer(&bin(&["--root", root.to_str().unwrap(), "dedup", "records"], None));
    let by_key = |k: &str| got.as_array().unwrap().iter().find(|r| r["key"] == k).unwrap().clone();
    assert_eq!(by_key("Gao_2020")["doi"], Value::Null);
    assert_eq!(by_key("Gao_2020")["title"], TITLE);
    assert_eq!(by_key("Velten_2023")["doi"], "10.1016/j.radphyschem.2023.111194");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn match_text_and_match_identity_answer_hits_with_their_description() {
    let root = base("match");
    let records = answer(&bin(&["--root", root.to_str().unwrap(), "dedup", "records"], None));

    let page = format!("A Thesis\n{}", TITLE.to_uppercase());
    let got = answer(&bin(&["dedup", "match-text"], Some(&json!({"pages": [page], "records": records}))));
    assert_eq!(got["first_doi"], Value::Null);
    assert_eq!(got["hits"][0]["key"], "Gao_2020");
    assert_eq!(got["hits"][0]["reason"], "same title on page 1");
    assert_eq!(got["hits"][0]["description"], format!("likely Gao_2020 ({FOLDER}): same title on page 1"));

    let got = answer(&bin(
        &["dedup", "match-text"],
        Some(&json!({"pages": ["see doi:10.1016/J.RADPHYSCHEM.2023.111194."], "records": records})),
    ));
    assert_eq!(got["first_doi"], "10.1016/j.radphyschem.2023.111194");
    assert_eq!(got["hits"][0]["reason"], "same DOI");

    let got = answer(&bin(
        &["dedup", "match-identity"],
        Some(&json!({"doi": null, "titles": [format!("{}.", TITLE.to_uppercase())], "records": records})),
    ));
    assert_eq!(got["hits"][0]["key"], "Gao_2020");
    let got = answer(&bin(
        &["dedup", "match-identity"],
        Some(&json!({"titles": ["Kinetic Model of Perfluoroalkyl Substances"], "records": records})),
    ));
    assert_eq!(got["hits"], json!([]));
    let _ = std::fs::remove_dir_all(root);
}

// test_identical_to_a_stored_pdf
// scenario: ingest-runs/Stored copy is found by content
#[test]
fn identical_to_a_stored_pdf() {
    let root = base("stored");
    let kept = root.join("papers").join(FOLDER).join("not_to_use");
    std::fs::create_dir_all(&kept).unwrap();
    std::fs::write(kept.join("a.pdf"), b"%PDF-1.7 same").unwrap();
    let pdf = root.join("papers").join("loose.pdf");
    std::fs::write(&pdf, b"%PDF-1.7 same").unwrap();
    let other = root.join("papers").join("other.pdf");
    std::fs::write(&other, b"%PDF-1.7 diff").unwrap(); // same size, other content
    let o = bin(
        &["--root", root.to_str().unwrap(), "dedup", "stored-copies", pdf.to_str().unwrap(), other.to_str().unwrap()],
        None,
    );
    assert_eq!(answer(&o), json!({ pdf.to_string_lossy(): FOLDER }));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn bad_input_is_an_error_not_a_panic() {
    let o = bin(&["dedup", "match-text"], Some(&json!({"pages": "not a list"})));
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).starts_with("merlit: `pages` must be a list of strings"));
}
