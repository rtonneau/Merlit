//! `merlit digitise` and the digitised-records part of `merlit check` on temp copies of
//! tests/fixture, ported from tests/test_digitise.py (the reader and checker cases are unit tests of
//! the core, crates/core/src/digitise.rs).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const FOLDER: &str = "2099_Testauthor_synthetic_paper";
const KEY: &str = "Testauthor_2099";
const CSV: &str = "PFOS,,PFBS,\nX,Y,X,Y\n-2.6,3853.4,-2.6,53.6\n498.0,1955.3,499.3,63.0\n2000.0,466.6,,\n";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap().to_path_buf()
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

/// A temp copy of the fixture base.
struct Base {
    root: PathBuf,
}

impl Base {
    fn new(name: &str) -> Base {
        let root = std::env::temp_dir().join(format!("merlit-digitise-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        copy_dir(&repo().join("tests").join("fixture"), &root);
        Base { root }
    }

    fn paper(&self) -> PathBuf {
        self.root.join("papers").join(FOLDER)
    }

    fn records(&self) -> String {
        std::fs::read_to_string(self.paper().join("records.yaml")).unwrap()
    }

    fn nothing_written(&self) -> bool {
        !self.paper().join("records.yaml").exists() && !self.paper().join("digitised").exists()
    }

    fn digitise(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_merlit"))
            .arg("--root")
            .arg(&self.root)
            .arg("digitise")
            .args(args)
            .output()
            .unwrap()
    }

    /// `merlit check --json --paper FOLDER`: its exit code and the messages of its records errors
    /// (formerly `digitise-check`).
    fn check(&self) -> (i32, Vec<String>) {
        let o = Command::new(env!("CARGO_BIN_EXE_merlit"))
            .arg("--root")
            .arg(&self.root)
            .args(["check", "--json", "--paper", FOLDER])
            .output()
            .unwrap();
        let found: serde_json::Value =
            serde_json::from_slice(&o.stdout).unwrap_or_else(|_| panic!("{}", text(&o.stdout)));
        let errors = found["errors"].as_array().unwrap();
        assert!(errors.iter().all(|e| e["kind"] == "records"), "{errors:?}");
        (o.status.code().unwrap(), errors.iter().map(|e| e["message"].as_str().unwrap().to_string()).collect())
    }

    fn write(&self, rel: &str, content: &str) -> PathBuf {
        let p = self.root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, content).unwrap();
        p
    }
}

impl Drop for Base {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn wpd() -> PathBuf {
    repo().join("tests").join("fixture").join("wpd").join("fig-1.json")
}

fn gvalue(file: &Path, extra: &[&str]) -> Vec<String> {
    let mut v = vec![
        FOLDER,
        file.to_str().unwrap(),
        "--page",
        "2",
        "--type",
        "gvalue",
        "--x",
        "dose",
        "--x-unit",
        "Gy",
        "--y-unit",
        "molecules/100 eV",
    ];
    v.extend(extra);
    v.into_iter().map(String::from).collect()
}

fn run(base: &Base, args: &[String]) -> Output {
    base.digitise(&args.iter().map(String::as_str).collect::<Vec<_>>())
}

fn amount(file: &Path, extra: &[&str]) -> Vec<String> {
    let mut v = vec![
        FOLDER,
        file.to_str().unwrap(),
        "--page",
        "2",
        "--type",
        "amount",
        "--x",
        "dose",
        "--x-unit",
        "kGy",
        "--y-unit",
        "ng",
        "--figure",
        "Fig. 35",
    ];
    v.extend(extra);
    v.into_iter().map(String::from).collect()
}

fn csv_file(base: &Base, name: &str) -> PathBuf {
    base.write(&format!("src/{name}"), CSV)
}

// test_import_appends_canonical_unverified_records
// scenario: figure-digitisation/Points become unverified records
#[test]
fn import_appends_canonical_unverified_records() {
    let base = Base::new("canonical");
    let o = run(&base, &gvalue(&wpd(), &[]));
    assert!(o.status.success(), "{}", text(&o.stderr));
    assert!(
        text(&o.stdout).starts_with("added 4 record(s), skipped 0 already present; none is verified"),
        "{}",
        text(&o.stdout)
    );
    let text = base.records();
    let (doc, errors) = merlit_core::records::parse(&text);
    assert!(errors.is_empty(), "{errors:?}");
    let ids: Vec<&str> = doc.records().iter().filter_map(|r| r.id()).collect();
    assert_eq!(ids, (1..=4).map(|n| format!("{KEY}#gvalue-{n}")).collect::<Vec<_>>());
    assert_eq!(
        text.lines().take(9).collect::<Vec<_>>().join("\n"),
        "schema_version: 2\nrecords:\n  - id: \"Testauthor_2099#gvalue-1\"\n    type: \"gvalue\"\n    page: 2\n    figure: {name: \"fig-1\", file: \"fig-1.json\"}\n    species: \"OH\"\n    g: {value: 0.3, unit: \"molecules/100 eV\"}\n    dose: {value: 0, unit: \"Gy\"}"
    );
    assert!(
        text.contains("species: \"H2O2\"")
            && text.contains("dose: {value: 4.2341567, unit: \"Gy\"}")
            && text.contains("g: {value: 2.7183,")
    );
    assert!(!text.contains("verified") && !text.contains("source:"));
    assert_eq!(
        std::fs::read(base.paper().join("digitised").join("fig-1.json")).unwrap(),
        std::fs::read(wpd()).unwrap()
    );
    // canonical: the writer gives the same text back
    let plain = doc.plain();
    assert_eq!(merlit_core::records::dump(&plain).unwrap(), text);
    assert_eq!(base.check(), (0, vec![]));
}

// test_ids_continue_after_existing_records
// scenario: figure-digitisation/Numbers continue after the existing ones
#[test]
fn ids_continue_after_existing_records() {
    let base = Base::new("ids");
    base.write(
        &format!("papers/{FOLDER}/records.yaml"),
        "schema_version: 2\nrecords:\n  - id: Testauthor_2099#gvalue-7\n    type: gvalue\n    page: 1\n    species: \"X\"\n    g: {value: 1, unit: \"u\"}\n  - id: Testauthor_2099#rate-2\n    type: rate\n    page: 1\n    reaction: \"A + B -> C\"\n    k: {value: 1, unit: \"u\"}\n",
    );
    assert!(run(&base, &gvalue(&wpd(), &["--dataset", "H2O2"])).status.success());
    assert!(base.records().contains("\"Testauthor_2099#gvalue-8\""));
}

// the retired IDs of figures.yaml are never taken again, even by this command
// scenario: figure-digitisation/Retired numbers are not taken again
#[test]
fn ids_continue_after_the_retired_ones() {
    let base = Base::new("retired");
    base.write(
        &format!("papers/{FOLDER}/figures.yaml"),
        &format!("schema_version: 1\nretired: [\"{KEY}#gvalue-6\", \"{KEY}#rate-9\"]\nfigures: []\n"),
    );
    assert!(run(&base, &gvalue(&wpd(), &["--dataset", "H2O2"])).status.success());
    assert!(base.records().contains(&format!("\"{KEY}#gvalue-7\"")), "{}", base.records());
    // a list that does not validate stops the command: the retired IDs are unknown
    base.write(&format!("papers/{FOLDER}/figures.yaml"), "schema_version: 9\nfigures: []\n");
    let o = run(&base, &gvalue(&wpd(), &["--dataset", "OH"]));
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o.stderr).contains("unsupported schema_version 9"), "{}", text(&o.stderr));
}

// test_options_figure_dataset_species_source_note
#[test]
fn options_figure_dataset_species_source_note() {
    let base = Base::new("options");
    let o = run(
        &base,
        &gvalue(
            &wpd(),
            &[
                "--figure",
                "Fig. 35",
                "--dataset",
                "OH",
                "--species",
                "OH radical",
                "--source",
                "si",
                "--note",
                "read-off +-2 %",
            ],
        ),
    );
    assert!(o.status.success(), "{}", text(&o.stderr));
    let records = base.records();
    assert_eq!(records.matches("figure: {name: \"Fig. 35\", file: \"fig-1.json\"}").count(), 3);
    assert_eq!(records.matches("species: \"OH radical\"").count(), 3);
    assert_eq!(records.matches("source: \"si\"").count(), 3);
    assert_eq!(records.matches("note: \"read-off +-2 %\"").count(), 3);
    assert_eq!(base.check(), (0, vec![]));
}

// test_other_types_use_their_own_quantity_and_text; test_paper_by_card_key
#[test]
fn other_types_use_their_own_quantity_and_text_and_the_paper_may_be_named_by_key() {
    let base = Base::new("rate");
    let w = wpd();
    let o = base.digitise(&[
        KEY,
        w.to_str().unwrap(),
        "--page",
        "1",
        "--type",
        "rate",
        "--x",
        "time",
        "--x-unit",
        "ns",
        "--y-unit",
        "M-1 s-1",
        "--dataset",
        "H2O2",
        "--reaction",
        "A + B -> C",
    ]);
    assert!(o.status.success(), "{}", text(&o.stderr));
    assert!(base.records().contains("id: \"Testauthor_2099#rate-1\"\n    type: \"rate\"\n    page: 1\n    figure: {name: \"fig-1\", file: \"fig-1.json\"}\n    reaction: \"A + B -> C\"\n    k: {value: 1.1, unit: \"M-1 s-1\"}\n    time: {value: 2, unit: \"ns\"}\n"));
    assert_eq!(base.check(), (0, vec![]));
}

// test_import_twice_adds_nothing
// scenario: figure-digitisation/Repeating an import adds nothing
#[test]
fn import_twice_adds_nothing() {
    let base = Base::new("twice");
    assert!(run(&base, &gvalue(&wpd(), &[])).status.success());
    let before = std::fs::read(base.paper().join("records.yaml")).unwrap();
    let o = run(&base, &gvalue(&wpd(), &[]));
    assert!(text(&o.stdout).starts_with("added 0 record(s), skipped 4 already present"), "{}", text(&o.stdout));
    assert_eq!(std::fs::read(base.paper().join("records.yaml")).unwrap(), before);
}

// test_file_without_calibration_is_rejected_and_nothing_written
// scenario: figure-digitisation/Export without calibration is refused
#[test]
fn file_without_calibration_is_rejected_and_nothing_written() {
    let base = Base::new("nocal");
    let doc = std::fs::read_to_string(wpd())
        .unwrap()
        .replace("\"axesColl\": [\n    {", "\"axesColl\": [],\n  \"x\": [\n    {");
    let bad = base.write("src/raw.json", &doc);
    let o = run(&base, &gvalue(&bad, &[]));
    assert_eq!(o.status.code(), Some(1));
    assert!(
        text(&o.stderr).starts_with("error: ") && text(&o.stderr).contains("no axis calibration"),
        "{}",
        text(&o.stderr)
    );
    assert!(base.nothing_written());
}

// test_invalid_page_writes_nothing
// scenario: figure-digitisation/Page must have a marker
#[test]
fn invalid_page_writes_nothing() {
    let base = Base::new("page");
    let w = wpd();
    let o = base.digitise(&[
        FOLDER,
        w.to_str().unwrap(),
        "--page",
        "99",
        "--type",
        "gvalue",
        "--x",
        "dose",
        "--x-unit",
        "Gy",
        "--y-unit",
        "u",
    ]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o.stderr).contains("marker"), "{}", text(&o.stderr));
    assert!(base.nothing_written());
}

// test_existing_file_with_other_content_needs_force
// scenario: figure-digitisation/Other content needs force
#[test]
fn existing_file_with_other_content_needs_force() {
    let base = Base::new("force");
    assert!(run(&base, &gvalue(&wpd(), &[])).status.success());
    let other = base.write("src/fig-1.json", &std::fs::read_to_string(wpd()).unwrap().replace("[0, 0.3]", "[0, 0.31]"));
    let o = run(&base, &gvalue(&other, &[]));
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o.stderr).contains("--force"), "{}", text(&o.stderr));
    let o = run(&base, &gvalue(&other, &["--force"]));
    assert!(o.status.success(), "{}", text(&o.stderr));
    assert_eq!(
        std::fs::read(base.paper().join("digitised").join("fig-1.json")).unwrap(),
        std::fs::read(&other).unwrap()
    );
}

// test_unknown_dataset_and_figure_with_two_files
// scenario: figure-digitisation/Unknown dataset or several files
#[test]
fn unknown_dataset_and_figure_with_two_files() {
    let base = Base::new("datasets");
    let o = run(&base, &gvalue(&wpd(), &["--dataset", "nope"]));
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o.stderr).contains("no dataset with points named nope (found: OH, H2O2)"), "{}", text(&o.stderr));
    let w = wpd();
    let w = w.to_str().unwrap();
    let o = base.digitise(&[
        FOLDER, w, w, "--page", "2", "--type", "gvalue", "--x", "dose", "--x-unit", "Gy", "--y-unit", "u", "--figure",
        "Fig. 1",
    ]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o.stderr).contains("one file per call"), "{}", text(&o.stderr));
    assert!(base.nothing_written());
}

// test_unknown_paper_and_mismatched_text_option
#[test]
fn unknown_paper_and_mismatched_text_option() {
    let base = Base::new("usage");
    let mut args = gvalue(&wpd(), &[]);
    args[0] = "nope".into();
    let o = run(&base, &args);
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o.stderr).contains("no paper folder or key nope in papers/"), "{}", text(&o.stderr));
    let o = run(&base, &gvalue(&wpd(), &["--reaction", "A + B -> C"]));
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o.stderr).contains("--reaction does not go with --type gvalue"), "{}", text(&o.stderr));
}

// test_csv_import_writes_amount_records
// scenario: figure-digitisation/CSV export gives amount records
#[test]
fn csv_import_writes_amount_records() {
    let base = Base::new("csv");
    let src = csv_file(&base, "fig-35.csv");
    let o = run(&base, &amount(&src, &[]));
    assert!(o.status.success(), "{}", text(&o.stderr));
    let records = base.records();
    assert!(records.contains("id: \"Testauthor_2099#amount-5\""));
    assert!(records.contains("  - id: \"Testauthor_2099#amount-1\"\n    type: \"amount\"\n    page: 2\n    figure: {name: \"Fig. 35\", file: \"fig-35.csv\"}\n    species: \"PFOS\"\n    amount: {value: 3853.4, unit: \"ng\"}\n    dose: {value: -2.6, unit: \"kGy\"}\n"));
    assert!(!records.contains("note:"));
    assert_eq!(std::fs::read(base.paper().join("digitised").join("fig-35.csv")).unwrap(), CSV.as_bytes());
    assert_eq!(base.check(), (0, vec![]));
}

// test_snap_x_moves_near_points_and_notes_it
// scenario: figure-digitisation/Snap moves near points
#[test]
fn snap_x_moves_near_points_and_notes_it() {
    let base = Base::new("snap");
    let src = csv_file(&base, "fig-35.csv");
    let o = run(&base, &amount(&src, &["--snap-x", "0", "--snap-x", "500", "--note", "PA water"]));
    assert!(o.status.success(), "{}", text(&o.stderr));
    let records = base.records();
    let doses: Vec<&str> = records.lines().filter(|l| l.trim_start().starts_with("dose:")).collect();
    assert_eq!(
        doses,
        [
            "    dose: {value: 0.0, unit: \"kGy\"}",
            "    dose: {value: 500.0, unit: \"kGy\"}",
            "    dose: {value: 2000.0, unit: \"kGy\"}",
            "    dose: {value: 0.0, unit: \"kGy\"}",
            "    dose: {value: 500.0, unit: \"kGy\"}"
        ]
    ); // 499.3 is within 1 % of 2002.6
    assert!(records.contains("note: \"PA water; dose read as -2.6 kGy, snapped to 0\""));
    assert!(records.contains("note: \"PA water\"\n"));
    assert_eq!(base.check(), (0, vec![]));
    let o = run(&base, &amount(&src, &["--snap-x", "0", "--snap-x", "500"]));
    assert!(text(&o.stdout).starts_with("added 0 record(s), skipped 5"), "{}", text(&o.stdout));
    // repeat: nothing added
}

// test_snap_x_leaves_far_points_and_check_rejects_a_far_x
// scenario: figure-digitisation/Snap moves near points
#[test]
fn snap_x_leaves_far_points_and_check_rejects_a_far_x() {
    let base = Base::new("far");
    let src = csv_file(&base, "fig-35.csv");
    assert!(run(&base, &amount(&src, &["--snap-x", "100"])).status.success());
    let records = base.records();
    assert!(records.contains("dose: {value: -2.6,") && records.contains("dose: {value: 498.0,"));
    let moved = records.replacen("dose: {value: 498.0,", "dose: {value: 520,", 1);
    base.write(&format!("papers/{FOLDER}/records.yaml"), &moved);
    let (code, errors) = base.check();
    assert_eq!(code, 1);
    assert!(errors.len() == 1 && errors[0].contains("amount-2"), "{errors:?}");
}

// test_csv_name_rules
#[test]
fn csv_name_rules() {
    let base = Base::new("names");
    let src = csv_file(&base, "fig 35.csv");
    let o = run(&base, &amount(&src, &[]));
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o.stderr).contains("plain name ending in .json or .csv"), "{}", text(&o.stderr));
    assert!(base.nothing_written());
}

// test_check_fails_when_the_file_is_missing (through the command)
// scenario: figure-digitisation/Missing file is one error per record
#[test]
fn check_reports_a_missing_file_one_error_per_record() {
    let base = Base::new("missing");
    assert!(run(&base, &gvalue(&wpd(), &[])).status.success());
    std::fs::remove_file(base.paper().join("digitised").join("fig-1.json")).unwrap();
    let (code, errors) = base.check();
    assert_eq!(code, 1);
    assert_eq!(errors.len(), 4);
    assert!(errors.iter().all(|e| e.contains("missing file digitised/fig-1.json")), "{errors:?}");
}

// scenario: figure-digitisation/Version one records are refused
#[test]
fn schema_1_records_are_refused_with_the_migrate_hint() {
    let base = Base::new("v1");
    base.write(&format!("papers/{FOLDER}/records.yaml"), "schema_version: 1\nrecords: []\n");
    let o = run(&base, &gvalue(&wpd(), &[]));
    assert_eq!(o.status.code(), Some(1));
    assert!(
        text(&o.stderr).contains("records.yaml is schema 1: run `merlit build migrate` first"),
        "{}",
        text(&o.stderr)
    );
}
