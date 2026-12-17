//! `merlit build migrate` and the canonical writer on a synthetic records.yaml of the fixture paper,
//! ported from tests/test_migrate.py. The writer and the migration steps themselves are tested in the
//! core (crates/core/src/records.rs); here they run on copies of the pilot files (the
//! `papers/*/records.yaml` of the repository, read only) in a temp copy of tests/fixture.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use merlit_cli::build::migrate;
use merlit_core::records::{self, Doc, PlainDoc, Scalar, Step, Value};

const PAPER: &str = "papers/2099_Testauthor_synthetic_paper";

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap().to_path_buf()
}

/// A synthetic v2 records.yaml with every record type, a digitised record, a verified one and notes
/// that hold a `#` and escapes (it stands for the pilot files of the old suite, which were the live base's).
const PILOT: &str = "\
schema_version: 2
records:
  - id: Testauthor_2099#rate-1
    type: rate
    page: 2
    reaction: \"e-aq + O2 -> O2.-\"
    k: {value: 1.9e10, unit: \"M-1 s-1\"}
    o2: {value: 21, unit: \"%\"}
    verified: {date: 2026-11-24, page: 2}
    note: \"see #4 and \\\"#5\\\"\"
  - id: Testauthor_2099#gvalue-1
    type: gvalue
    page: 1
    species: •OH
    g: {value: 2.7, unit: molecules/100 eV}
    dose: {value: 2, unit: Gy}
    dpp: {value: 1.5, unit: Gy}
  - id: Testauthor_2099#beam-1
    type: beam
    page: 2
    particle: electron
    energy: {value: 6, unit: MeV}
    pulse_length: {value: 1, unit: \"µs\"}
  - id: Testauthor_2099#amount-1
    type: amount
    page: 2
    species: H2O2
    amount: {value: 0.5, unit: \"µM\"}
    time: {value: 10, unit: s}
    figure: {name: \"Fig. 3\", file: \"fig-3.json\"}
    note: \"read off the curve, +/- 0.1\"
  - id: Testauthor_2099#finding-1
    type: finding
    page: 2
    statement: \"Oxygen is depleted within the pulse.\"
";

/// The folders that hold a records.yaml: the fixture's one paper, given [`PILOT`] as its file.
fn pilots() -> Vec<String> {
    vec!["2099_Testauthor_synthetic_paper".to_string()]
}

fn pilot_text(_folder: &str) -> String {
    PILOT.to_string()
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dest = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &dest);
        } else {
            std::fs::copy(e.path(), dest).unwrap();
        }
    }
}

fn root(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("merlit-migrate-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    copy_dir(&repo_root().join("tests").join("fixture"), &d);
    d
}

fn parse(text: &str) -> Doc {
    let (doc, errors) = records::parse(text);
    assert!(errors.is_empty(), "{errors:?}");
    doc
}

fn read(path: &Path) -> String {
    String::from_utf8(std::fs::read(path).unwrap()).unwrap()
}

/// A plain doc as Python compared it (`plain_doc(a) == plain_doc(b)`): dicts, so the key order
/// of a record and of a flow map does not count.
fn unordered(doc: &PlainDoc) -> (Option<i64>, Vec<Vec<(String, Value)>>) {
    let records = doc
        .records
        .iter()
        .map(|rec| {
            let mut rec: Vec<(String, Value)> = rec
                .iter()
                .map(|(k, v)| {
                    let v = match v {
                        Value::Map(m) => {
                            let mut m = m.clone();
                            m.sort_by(|a, b| a.0.cmp(&b.0));
                            Value::Map(m)
                        }
                        other => other.clone(),
                    };
                    (k.clone(), v)
                })
                .collect();
            rec.sort_by(|a, b| a.0.cmp(&b.0));
            rec
        })
        .collect();
    (doc.schema_version, records)
}

/// Test-only v2 -> v3 (there is no v3): `note` becomes `comment`, `page` is kept.
fn step_2_to_3(mut doc: PlainDoc) -> PlainDoc {
    for rec in &mut doc.records {
        if let Some(i) = rec.iter().position(|(k, _)| k == "note") {
            let (_, v) = rec.remove(i);
            rec.push(("comment".into(), v));
        }
    }
    doc
}

const REGISTRY: &[(i64, Step<'static>)] = &[(2, &step_2_to_3)];

/// The text with every double-quoted string blanked out: what a comment would have to sit in.
fn outside_quotes(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '"' {
            out.push(c);
            continue;
        }
        out.push_str("\"\"");
        while let Some(c) = chars.next() {
            match c {
                '\\' => {
                    chars.next();
                }
                '"' => break,
                _ => {}
            }
        }
    }
    out
}

fn bin(root: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_merlit")).arg("--root").arg(root).args(["build", "migrate"]).output().unwrap()
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n") + &String::from_utf8_lossy(&o.stderr)
}

/// Copies of the pilot files and their cards in `root`, each text passed through `edit`; the
/// parsed originals by folder.
fn copy_pilots(root: &Path, edit: impl Fn(&str) -> String) -> Vec<(String, Doc)> {
    pilots()
        .into_iter()
        .map(|folder| {
            let dir = root.join("papers").join(&folder);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::copy(
                repo_root().join("tests").join("fixture").join("papers").join(&folder).join("card.md"),
                dir.join("card.md"),
            )
            .unwrap();
            let text = pilot_text(&folder);
            std::fs::write(dir.join("records.yaml"), edit(&text)).unwrap();
            (folder, parse(&text))
        })
        .collect()
}

// test_canonical_writer_round_trips_the_pilot_files. The last check was `"#" not in text` once the
// `#<type>-` of the IDs was removed, which fails on a note that holds a `#` ("#4"): a comment is
// what it looks for, and a comment cannot sit inside a double-quoted string, where every text
// value is.
#[test]
fn canonical_writer_round_trips_the_pilot_files() {
    for folder in pilots() {
        let doc = parse(&pilot_text(&folder));
        let text = records::dump(&doc.plain()).unwrap();
        let again = parse(&text);
        assert_eq!(unordered(&again.plain()), unordered(&doc.plain()), "{folder}");
        assert_eq!(records::dump(&again.plain()).unwrap(), text, "{folder}");
        assert_eq!(records::validate(&again, None, None, None), Vec::<String>::new(), "{folder}");
        assert!(!outside_quotes(&text).contains('#'), "{folder}: a comment in the canonical text");
    }
    // the check itself: a comment outside quotes is seen, a `#` in a quoted value is not
    assert!(outside_quotes("  - note: \"see #4 and \\\"#5\\\"\"\n").find('#').is_none());
    assert!(outside_quotes("  - note: \"x\"  # comment\n").contains('#'));
}

// test_real_migration_upgrades_v1_copies_of_the_pilot_files
// scenario: records/Version one files are upgraded
#[test]
fn real_migration_upgrades_v1_copies_of_the_pilot_files() {
    let root = root("real");
    // the first line that starts with `schema_version: 2` (Python: re.sub("^schema_version: 2", ..., count=1, flags=re.M))
    let originals = copy_pilots(&root, |text| {
        let mut done = false;
        let v1: String = text
            .split_inclusive('\n')
            .map(|line| match line.strip_prefix("schema_version: 2") {
                Some(rest) if !done => {
                    done = true;
                    format!("schema_version: 1{rest}")
                }
                _ => line.to_string(),
            })
            .collect();
        assert_ne!(v1, text);
        v1
    });
    let first = parse(&read(&root.join("papers").join(&originals[0].0).join("records.yaml")));
    assert!(records::validate(&first, None, None, None).iter().any(|e| e.contains("merlit build migrate"))); // v1 is refused
    let o = bin(&root);
    assert!(o.status.success(), "{}", out(&o));
    assert_eq!(
        out(&o).lines().filter(|l| l.starts_with("migrated ") && l.ends_with("(schema 1 -> 2)")).count(),
        originals.len()
    );
    for (folder, before) in &originals {
        let text = read(&root.join("papers").join(folder).join("records.yaml"));
        let after = parse(&text);
        assert_eq!(after.schema_version, Some(2));
        assert_eq!(records::validate(&after, None, None, None), Vec::<String>::new());
        assert_eq!(unordered(&after.plain()).1, unordered(&before.plain()).1);
        assert_eq!(records::dump(&after.plain()).unwrap(), text);
    }
    let o = bin(&root);
    assert!(o.status.success());
    assert_eq!(out(&o), "nothing to migrate\n"); // nothing left to do
    let _ = std::fs::remove_dir_all(&root);
}

// test_custom_registry_migrates_copies_of_the_pilot_files
#[test]
fn custom_registry_migrates_copies_of_the_pilot_files() {
    let root = root("custom");
    let originals = copy_pilots(&root, str::to_string);
    assert_eq!(migrate::run(&root, REGISTRY, 3, &mut Vec::new()), 0);
    for (folder, before) in &originals {
        let text = read(&root.join("papers").join(folder).join("records.yaml"));
        let after = parse(&text);
        assert_eq!(after.schema_version, Some(3));
        let (old, new) = (before.plain().records, after.plain().records);
        assert_eq!(old.len(), new.len());
        for (old, new) in old.iter().zip(&new) {
            assert_eq!(records::plain_get(new, "comment"), records::plain_get(old, "note"));
            assert_eq!(records::plain_get(new, "note"), None);
            let without = |rec: &Vec<(String, Value)>, drop: &str| {
                unordered(&PlainDoc {
                    schema_version: None,
                    records: vec![rec.iter().filter(|(k, _)| k != drop).cloned().collect()],
                })
                .1
            };
            assert_eq!(without(new, "comment"), without(old, "note"));
        }
        assert_eq!(records::dump(&after.plain()).unwrap(), text);
    }
    // a second run finds nothing left to do
    let mut second = Vec::new();
    assert_eq!(migrate::run(&root, REGISTRY, 3, &mut second), 0);
    assert_eq!(String::from_utf8(second).unwrap(), "nothing to migrate\n");
    let _ = std::fs::remove_dir_all(&root);
}

// test_migrate_leaves_current_files_and_unknown_versions_alone
// scenario: records/Current files are left alone
#[test]
fn migrate_leaves_current_files_and_unknown_versions_alone() {
    let root = root("alone");
    let path = root.join(PAPER).join("records.yaml");
    let current = "# kept\nschema_version: 2\nrecords: []\n";
    std::fs::write(&path, current).unwrap();
    let o = bin(&root);
    assert!(o.status.success(), "{}", out(&o));
    assert_eq!(read(&path), current);
    let newer = "schema_version: 3\nrecords: []\n";
    std::fs::write(&path, newer).unwrap();
    let o = bin(&root);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(read(&path), newer);
    let text = out(&o);
    assert!(text.contains("cannot be migrated") && text.ends_with("nothing migrated\n"), "{text}");
    let _ = std::fs::remove_dir_all(&root);
}

// test_migrate_writes_nothing_when_one_file_fails
// scenario: records/One failure stops every write
#[test]
fn migrate_writes_nothing_when_one_file_fails() {
    let root = root("fails");
    let path = root.join(PAPER).join("records.yaml");
    std::fs::write(&path, "schema_version: 1\nrecords: []\n").unwrap();
    let other = root.join("papers").join("2098_Other_x");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::copy(root.join(PAPER).join("card.md"), other.join("card.md")).unwrap();
    std::fs::write(other.join("records.yaml"), "schema_version: 1\nrecords:\n  - bad line\n").unwrap();
    let mut printed = Vec::new();
    assert_eq!(migrate::run(&root, REGISTRY, 2, &mut printed), 1);
    assert_eq!(std::fs::read(&path).unwrap(), b"schema_version: 1\nrecords: []\n");
    let printed = String::from_utf8(printed).unwrap();
    assert!(printed.contains("2098_Other_x") && printed.ends_with("nothing migrated\n"), "{printed}");
    let _ = std::fs::remove_dir_all(&root);
}

// test_writer_escapes_line_separator_characters, on a file: the migrated text keeps the character
#[test]
fn a_migrated_note_keeps_its_line_separator_characters() {
    let root = root("separators");
    let path = root.join(PAPER).join("records.yaml");
    let note: String = ["a", "\u{85}", "b", "\u{2028}", "c", "\u{2029}", "d"].concat();
    let escaped = "a\\u0085b\\u2028c\\u2029d";
    std::fs::write(
        &path,
        format!("schema_version: 1\nrecords:\n  - id: Testauthor_2099#finding-1\n    type: finding\n    page: 1\n    statement: s\n    note: \"{escaped}\"\n"),
    )
    .unwrap();
    let o = bin(&root);
    assert!(o.status.success(), "{}", out(&o));
    let text = read(&path);
    assert!(!text.contains('\u{85}') && !text.contains('\u{2028}') && !text.contains('\u{2029}'), "{text}");
    let doc = parse(&text);
    assert_eq!(doc.records()[0].get("note"), Some(&Value::Scalar(Scalar::Text(note))));
    let _ = std::fs::remove_dir_all(&root);
}
