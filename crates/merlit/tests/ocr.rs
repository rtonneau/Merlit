//! `merlit ocr` end to end on temp copies of tests/fixture, with no Mistral call: a loose PDF
//! converted from the fixture's saved OCR response (`--from-json`), the card, INDEX.md and
//! library.bib built, the check passing; and the supplement (`--si`) cases. Ported from
//! tests/test_ingest.py (mistral-ocr.py and scan.py are gone).
//!
//! Python test (at the ticket base) → Rust test:
//! - test_ingest.py test_convert_writes_flat_folder_with_markers → `convert_writes_a_flat_folder_with_markers`
//! - test_ingested_paper_passes_check → `an_ingested_paper_passes_the_check`
//! - test_check_fails_without_regenerated_index → `the_check_fails_without_a_regenerated_index`
//! - test_si_from_json_matches_build_lite → `si_from_json_matches_build_lite`
//! - test_si_refuses_overwrite_without_force → `si_refuses_to_overwrite_without_force`
//! - test_si_dry_run_writes_nothing → `si_dry_run_writes_nothing`
//! - test_si_needs_existing_paper_folder → `si_needs_an_existing_paper_folder`
//! - test_si_pdf_in_not_to_use_finds_folder → `an_si_pdf_in_not_to_use_finds_its_folder`
//! - test_si_figures_get_si_prefix_and_match_build_lite → `si_figures_get_the_si_prefix_and_match_build_lite`
//! - test_lite.py test_ocr_si_json_is_never_tracked_by_git → `ocr_si_json_is_never_tracked_by_git`
//! - test_ingest.py test_scan_lists_loose_pdfs_in_papers, test_scan_backfill_lists_folders_without_card,
//!   test_scan_lists_si_separately → src/ingest/tests.rs (`the_scan_lists_loose_pdfs_and_folders_to_backfill`,
//!   `the_scan_lists_supplements_separately`)

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const NEW: &str = "2098_Newauthor_ingested_paper";
const PAPER: &str = "2099_Testauthor_synthetic_paper";
const CARD: &str = "---
key: Newauthor_2098
title: \"An ingested paper for testing the ingest steps\"
authors: [Newauthor A.]
year: 2098
added: 2026-11-25
journal: \"Journal of Fixtures\"
doi: none
tags: [pfas, flash, electron-beam]
type: article
---

## One-line summary
Synthetic card written by the ingest test.

## Known issues
none spotted
";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap().to_path_buf()
}

fn fixture() -> PathBuf {
    repo().join("tests").join("fixture")
}

fn saved_ocr() -> PathBuf {
    fixture().join("papers").join(PAPER).join("assets").join("ocr.json")
}

fn si_json() -> PathBuf {
    fixture().join("papers").join(PAPER).join("assets").join("ocr.si.json")
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let dest = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &dest);
        } else {
            std::fs::copy(e.path(), dest).unwrap();
        }
    }
}

/// A temp copy of the fixture base, removed on drop.
struct Base(PathBuf);

impl Base {
    fn new(name: &str) -> Base {
        let dir = std::env::temp_dir().join(format!("merlit-ocr-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        copy_dir(&fixture(), &dir.join("base"));
        Base(dir)
    }

    fn root(&self) -> PathBuf {
        self.0.join("base")
    }

    fn papers(&self) -> PathBuf {
        self.root().join("papers")
    }

    fn folder(&self) -> PathBuf {
        self.papers().join(PAPER)
    }

    /// The fixture's paper with no SI text yet, and a loose SI PDF in its folder.
    fn si_root(&self) -> PathBuf {
        let folder = self.folder();
        std::fs::remove_file(folder.join(format!("{PAPER}.si.lite.md"))).unwrap();
        std::fs::remove_file(folder.join("assets").join("ocr.si.json")).unwrap();
        std::fs::write(folder.join("supplement.pdf"), b"%PDF-1.4\n").unwrap();
        folder
    }
}

impl Drop for Base {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The command in the temp base, as a machine with no settings and no Mistral key in the environment;
/// the API root is a closed local port, so no call can reach the real API even with a stored key.
fn merlit(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_merlit"))
        .args(["--root", root.to_str().unwrap()])
        .args(args)
        .current_dir(root)
        .env("COMPUTERNAME", "OCRTEST")
        .env("HOSTNAME", "OCRTEST")
        .env_remove("MISTRAL_API_KEY")
        .env("MERLIT_MISTRAL_API", "http://127.0.0.1:9")
        .output()
        .unwrap()
}

fn code(out: &Output) -> i32 {
    out.status.code().unwrap()
}

fn text(path: &Path) -> String {
    String::from_utf8(std::fs::read(path).unwrap()).unwrap()
}

fn markers(text: &str) -> Vec<String> {
    text.lines().filter_map(|l| l.strip_prefix("<!-- page ")?.strip_suffix(" -->").map(str::to_string)).collect()
}

/// The converter on a loose papers/<NEW>.pdf from the saved response.
fn convert(root: &Path) -> PathBuf {
    let pdf = root.join("papers").join(format!("{NEW}.pdf"));
    let out = merlit(
        root,
        &[
            "ocr",
            pdf.to_str().unwrap(),
            "--from-json",
            saved_ocr().to_str().unwrap(),
            "--no-rename",
            "--no-resolve",
            "--no-color",
        ],
    );
    assert_eq!(code(&out), 0, "{}", String::from_utf8_lossy(&out.stderr));
    root.join("papers").join(NEW)
}

fn convert_si(root: &Path, pdf: &Path, extra: &[&str]) -> Output {
    let mut args = vec!["ocr", "--si", pdf.to_str().unwrap()];
    args.extend_from_slice(extra);
    args.push("--no-color");
    merlit(root, &args)
}

/// `merlit check --json`: (the error messages, the number of papers).
fn check(root: &Path) -> (Vec<String>, u64) {
    let out = merlit(root, &["check", "--json"]);
    assert!([0, 1].contains(&code(&out)), "{}", String::from_utf8_lossy(&out.stderr));
    let found: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let errors =
        found["errors"].as_array().unwrap().iter().map(|e| e["message"].as_str().unwrap().to_string()).collect();
    (errors, found["papers"].as_u64().unwrap())
}

/// The stdout of `merlit build lite <folder>`.
fn build_lite(root: &Path, folder: &str) -> String {
    let out = merlit(root, &["build", "lite", folder]);
    assert!(out.stderr.is_empty(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

// scenario: paper-conversion/Text keeps its page markers
#[test]
fn convert_writes_a_flat_folder_with_markers() {
    let base = Base::new("flat");
    let folder = convert(&base.root());
    assert_eq!(markers(&text(&folder.join(format!("{NEW}.lite.md")))), ["1", "2"]);
    assert!(folder.join("assets").join("ocr.json").is_file());
    assert!(!base.root().join("UHDR").exists() && !base.root().join("PFAS").exists());
}

// scenario: paper-conversion/Converted paper passes the check
#[test]
fn an_ingested_paper_passes_the_check() {
    let base = Base::new("check");
    let root = base.root();
    let folder = convert(&root);
    std::fs::write(folder.join("card.md"), CARD).unwrap();
    for kind in ["index", "bib"] {
        let out = merlit(&root, &["build", kind]);
        assert_eq!(code(&out), 0, "{}", String::from_utf8_lossy(&out.stderr));
    }
    assert_eq!(check(&root), (vec![], 2));
    let index = text(&root.join("INDEX.md"));
    assert!(index.contains("[@Newauthor_2098]") && index.contains("| pfas, flash, electron-beam |"));
    assert!(text(&root.join("library.bib")).contains("Newauthor_2098"));
}

#[test]
fn the_check_fails_without_a_regenerated_index() {
    let base = Base::new("noindex");
    let folder = convert(&base.root());
    std::fs::write(folder.join("card.md"), CARD).unwrap();
    let (errors, _) = check(&base.root());
    assert!(errors.iter().any(|e| e.contains("INDEX.md")), "{errors:?}");
}

// scenario: paper-conversion/Supplement text sits beside the main text
#[test]
fn si_from_json_matches_build_lite() {
    let base = Base::new("si");
    let root = base.root();
    let folder = base.si_root();
    let main_before = std::fs::read(folder.join(format!("{PAPER}.lite.md"))).unwrap();
    let out = convert_si(&root, &folder.join("supplement.pdf"), &["--from-json", si_json().to_str().unwrap()]);
    assert_eq!(code(&out), 0, "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(text(&folder.join("assets").join("ocr.si.json")), text(&si_json()));
    let si = text(&folder.join(format!("{PAPER}.si.lite.md")));
    assert_eq!(markers(&si), ["1", "2"]);
    assert_eq!(std::fs::read(folder.join(format!("{PAPER}.lite.md"))).unwrap(), main_before);
    assert!(folder.join("assets").join("ocr.json").is_file());
    // exactly what `merlit build lite` rebuilds (the fixture's SI correction aside: it would apply it)
    std::fs::remove_file(folder.join("corrections.yaml")).unwrap();
    assert!(build_lite(&root, PAPER).contains(&format!("unchanged {PAPER} (SI)\n")));
    assert_eq!(text(&folder.join(format!("{PAPER}.si.lite.md"))), si);
    assert_eq!(check(&root).0, Vec::<String>::new());
}

// scenario: paper-conversion/Supplement is not overwritten without force
#[test]
fn si_refuses_to_overwrite_without_force() {
    let base = Base::new("siforce");
    let root = base.root();
    let pdf = base.si_root().join("supplement.pdf");
    let json = si_json();
    let from = ["--from-json", json.to_str().unwrap()];
    assert_eq!(code(&convert_si(&root, &pdf, &from)), 0);
    // the first run moved the PDF to not_to_use/; with --from-json a missing PDF is no error
    let refused = convert_si(&root, &pdf, &from);
    assert_eq!(code(&refused), 1);
    assert!(String::from_utf8_lossy(&refused.stderr).contains("Pass --force to rewrite the SI files."));
    assert_eq!(code(&convert_si(&root, &pdf, &[from[0], from[1], "--force"])), 0);
    // already done: no API call (no key in the environment, and none is asked for)
    let done = convert_si(&root, &pdf, &[]);
    assert_eq!(code(&done), 0);
    assert!(String::from_utf8_lossy(&done.stdout).contains("SI already converted"));
}

// scenario: paper-conversion/Supplement dry run writes nothing
#[test]
fn si_dry_run_writes_nothing() {
    let base = Base::new("sidry");
    let root = base.root();
    let folder = base.si_root();
    let out = convert_si(&root, &folder.join("supplement.pdf"), &["--dry-run"]);
    assert_eq!(code(&out), 0, "{}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(
        stdout.contains("si.lite.md") && stdout.contains("ocr.si.json") && stdout.contains("supplement.pdf"),
        "{stdout}"
    );
    assert!(!folder.join(format!("{PAPER}.si.lite.md")).exists());
    assert!(!folder.join("assets").join("ocr.si.json").exists());
    assert!(folder.join("supplement.pdf").is_file());
}

// scenario: paper-conversion/Supplement needs a paper folder
#[test]
fn si_needs_an_existing_paper_folder() {
    let base = Base::new("sifolder");
    let root = base.root();
    let loose = base.papers().join("loose.pdf");
    std::fs::write(&loose, b"%PDF-1.4\n").unwrap();
    let out = convert_si(&root, &loose, &["--dry-run"]);
    assert_eq!(code(&out), 1);
    assert!(String::from_utf8_lossy(&out.stderr).contains("--si needs the PDF inside an existing paper folder"));
}

#[test]
fn an_si_pdf_in_not_to_use_finds_its_folder() {
    let base = Base::new("sinot");
    let root = base.root();
    let folder = base.si_root();
    std::fs::create_dir_all(folder.join("not_to_use")).unwrap();
    let pdf = folder.join("not_to_use").join("supplement.pdf");
    std::fs::rename(folder.join("supplement.pdf"), &pdf).unwrap();
    assert_eq!(code(&convert_si(&root, &pdf, &["--from-json", si_json().to_str().unwrap()])), 0);
    assert!(folder.join(format!("{PAPER}.si.lite.md")).is_file());
}

// scenario: paper-conversion/Supplement figures get their own names
#[test]
fn si_figures_get_the_si_prefix_and_match_build_lite() {
    let base = Base::new("sifig");
    let root = base.root();
    let folder = base.si_root();
    std::fs::remove_file(folder.join("corrections.yaml")).unwrap();
    let main_figure = folder.join("assets").join("img-0.jpeg");
    std::fs::write(&main_figure, b"MAIN FIGURE").unwrap();
    let blob = "data:image/jpeg;base64,U0kgRklHVVJF"; // b"SI FIGURE"
    let doc = serde_json::json!({"pages": [{"index": 0, "markdown": "Fig.\n\n![img-0.jpeg](img-0.jpeg)",
        "images": [{"id": "img-0.jpeg", "image_base64": blob}], "tables": []}]});
    let saved = base.0.join("si.json");
    std::fs::write(&saved, serde_json::to_string(&doc).unwrap()).unwrap();
    assert_eq!(code(&convert_si(&root, &folder.join("supplement.pdf"), &["--from-json", saved.to_str().unwrap()])), 0);
    let si = text(&folder.join(format!("{PAPER}.si.lite.md")));
    let links: Vec<&str> =
        si.match_indices("](").map(|(i, _)| &si[i + 2..i + 2 + si[i + 2..].find(')').unwrap()]).collect();
    assert_eq!(links, ["assets/si-img-0.jpeg"]);
    assert_eq!(std::fs::read(folder.join("assets").join("si-img-0.jpeg")).unwrap(), b"SI FIGURE");
    assert_eq!(std::fs::read(&main_figure).unwrap(), b"MAIN FIGURE");
    // the saved response keeps Mistral's own ids; `merlit build lite` reproduces the converter's text
    let kept: serde_json::Value = serde_json::from_str(&text(&folder.join("assets").join("ocr.si.json"))).unwrap();
    assert_eq!(kept, doc);
    assert!(build_lite(&root, PAPER).contains(&format!("unchanged {PAPER} (SI)\n")));
    assert_eq!(text(&folder.join(format!("{PAPER}.si.lite.md"))), si);
}

#[test]
fn ocr_si_json_is_never_tracked_by_git() {
    let ignore = text(&repo().join(".gitignore"));
    let lines: Vec<&str> = ignore.lines().collect();
    assert!(lines.contains(&"ocr.si.json") && lines.contains(&"!tests/fixture/papers/*/assets/ocr.si.json"));
}

#[test]
fn ingest_duplicate_refuses_a_folder_outside_papers() {
    let base = Base::new("plain");
    let root = base.root();
    for args in [["ingest", "duplicate", "../papers"], ["ingest", "duplicate", "a/b"]] {
        let out = merlit(&root, &args);
        assert_eq!(code(&out), 2, "{args:?}");
        assert!(String::from_utf8_lossy(&out.stdout).contains("not a paper folder name"), "{args:?}");
    }
    assert!(base.folder().is_dir());
}

// A batch's Staging copy leaves `ocr.json` out: a PDF dropped again beside a folder it was converted
// into is "already converted" there too (the source Data root, `MERLIT_SOURCE_DATA`, has the
// response, read only), not an "Output exists" refusal.
// scenario: paper-conversion/Staging copy reads the saved response of the source
#[test]
fn already_converted_reads_the_ocr_response_of_the_source_data_root() {
    let base = Base::new("source-guard");
    let source = base.root();
    convert(&source);
    let copy = base.0.join("copy");
    copy_dir(&source, &copy);
    std::fs::remove_file(copy.join("papers").join(NEW).join("assets").join("ocr.json")).unwrap();
    let pdf = copy.join("papers").join(format!("{NEW}.pdf"));
    std::fs::write(&pdf, b"%PDF-1.4\n").unwrap();
    let run = |from_source: bool| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_merlit"));
        // as a batch's commands run: the Data root is the copy, named by the environment
        cmd.args(["ocr", pdf.to_str().unwrap(), "--no-color"])
            .env("MERLIT_DATA", &copy)
            .current_dir(&copy)
            .env("COMPUTERNAME", "OCRTEST")
            .env_remove("MISTRAL_API_KEY")
            .env("MERLIT_MISTRAL_API", "http://127.0.0.1:9")
            .env_remove("MERLIT_SOURCE_DATA");
        if from_source {
            cmd.env("MERLIT_SOURCE_DATA", &source);
        }
        let out = cmd.output().unwrap();
        format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
    };
    assert!(run(false).contains("Output exists"));
    let said = run(true);
    assert!(said.contains("Already converted"), "{said}");
    assert!(!copy.join("papers").join(NEW).join("assets").join("ocr.json").exists());
}
