//! `merlit build index` and `merlit build bib [--card-wins KEY FIELDS]` on temp copies of
//! tests/fixture, ported from the bib/index cases of tests/test_build.py (removed with build.py).
//!
//! Python test (test_build.py at the ticket base) → Rust test here:
//! - test_fixture_files_are_current → `fixture_files_are_current`
//! - test_index_sorted_by_year_then_key → `index_sorted_by_year_then_key`
//! - test_bib_one_entry_per_card_with_card_key → `bib_one_entry_per_card_with_card_key`
//! - test_bib_keeps_fields_the_card_lacks → `bib_keeps_fields_the_card_lacks`
//! - test_card_wins_overrides_only_the_named_fields → `card_wins_overrides_only_the_named_fields`
//! - test_card_wins_author_and_empty_field → `card_wins_author_and_empty_field`
//! - test_card_wins_without_option_is_unchanged → `card_wins_without_option_is_unchanged`
//! - test_card_wins_refuses_bad_key_or_field → `card_wins_refuses_bad_key_or_field`
//! - test_card_wins_cli → `card_wins_cli`
//! - test_new_entry_takes_optional_card_fields → `new_entry_takes_optional_card_fields`
//! - test_card_wins_for_title_year_doi → `card_wins_for_title_year_doi`
//! - test_rebuild_is_stable → `rebuild_is_stable` (its check half: `generated_rebuild_is_stable_and_checks` of tests/check.rs)
//!
//! The check tests (stale or missing file, card changed without rebuild) are in tests/check.rs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use merlit_core::bib;

const PAPER: &str = "papers/2099_Testauthor_synthetic_paper";
const BIB_WITH_FULL_NAMES: &str = "@article{Testauthor_2099, title={A synthetic paper for testing the base check},\n \
author={Testauthor, Anna and Example, Bob}, journal={Journal of Fixtures}, year={2099},\n \
volume={7}, pages={1--9}, doi={10.0000/fixture.2099.001} }\n";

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
fn base(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("merlit-bibindex-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    copy_dir(&repo().join("tests").join("fixture"), &root);
    root
}

fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_merlit")).arg("--root").arg(root).args(args).output().unwrap()
}

fn build(root: &Path, kind: &str) {
    let out = run(root, &["build", kind]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!("wrote {}\n", if kind == "index" { "INDEX.md" } else { "library.bib" })
    );
}

fn read(root: &Path, name: &str) -> String {
    std::fs::read_to_string(root.join(name)).unwrap()
}

fn add_paper(root: &Path, folder: &str, key: &str, year: u32, title: &str) {
    let d = root.join("papers").join(folder);
    std::fs::create_dir_all(d.join("assets")).unwrap();
    std::fs::write(d.join(format!("{folder}.lite.md")), "body\n").unwrap();
    std::fs::write(
        d.join("card.md"),
        format!(
            "---\nkey: {key}\ntitle: \"{title}\"\nauthors: [Other A.]\nyear: {year}\nadded: 2026-11-25\n\
journal: \"J. Test\"\ndoi: 10.1/x\ntags: [pfas]\ntype: article\n---\n"
        ),
    )
    .unwrap();
}

/// Entries of library.bib: `{key: [(field, raw value)]}`.
type Entries = HashMap<String, Vec<(String, String)>>;

/// `build bib` on `root` (optionally with `--card-wins`), then its entries as `{key: {field: raw value}}`
/// and their order.
fn bib_entries(root: &Path, wins: Option<(&str, &str)>) -> (Vec<String>, Entries) {
    match wins {
        Some((k, f)) => {
            let out = run(root, &["build", "bib", "--card-wins", k, f]);
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        }
        None => build(root, "bib"),
    }
    let text = read(root, "library.bib");
    let order = text
        .lines()
        .filter_map(|l| l.strip_prefix('@'))
        .map(|l| l.split_once('{').unwrap().1.trim_end_matches(',').to_string())
        .collect();
    (order, bib::parse(&text).into_iter().map(|(k, (_, f))| (k, f)).collect())
}

fn field<'a>(fields: &'a [(String, String)], name: &str) -> Option<&'a str> {
    fields.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
}

fn edit_card(root: &Path, pairs: &[(&str, &str)]) {
    let card = root.join(PAPER).join("card.md");
    let mut text = std::fs::read_to_string(&card).unwrap();
    for (a, b) in pairs {
        assert!(text.contains(a), "{a}");
        text = text.replace(a, b);
    }
    std::fs::write(card, text).unwrap();
}

#[test]
fn fixture_files_are_current() {
    let root = base("current");
    build(&root, "index");
    build(&root, "bib");
    let fixture = repo().join("tests").join("fixture");
    assert_eq!(std::fs::read(root.join("INDEX.md")).unwrap(), std::fs::read(fixture.join("INDEX.md")).unwrap());
    assert_eq!(std::fs::read(root.join("library.bib")).unwrap(), std::fs::read(fixture.join("library.bib")).unwrap());
}

// scenario: generated-files/Rows are sorted by year then key
// scenario: generated-files/Pipe in a title is escaped
#[test]
fn index_sorted_by_year_then_key() {
    let root = base("index");
    add_paper(&root, "2098_Other_second", "Other_2098", 2098, "Second paper");
    add_paper(&root, "2098_Another_third", "Another_2098", 2098, "A | B");
    build(&root, "index");
    let text = read(&root, "INDEX.md");
    let rows: Vec<&str> = text.lines().filter(|l| l.starts_with("| [@")).collect();
    let keys: Vec<&str> = rows.iter().map(|r| r.split(']').next().unwrap()).collect();
    assert_eq!(keys, ["| [@Another_2098", "| [@Other_2098", "| [@Testauthor_2099"]);
    assert!(rows[0].contains(r"A \| B") && rows[0].contains("(papers/2098_Another_third/card.md)"), "{}", rows[0]);
}

// scenario: generated-files/One entry per card
#[test]
fn bib_one_entry_per_card_with_card_key() {
    let root = base("onekey");
    add_paper(&root, "2098_Other_second", "Other_2098", 2098, "Second paper");
    let (order, entries) = bib_entries(&root, None);
    assert_eq!(order, ["Other_2098", "Testauthor_2099"]);
    assert_eq!(field(&entries["Testauthor_2099"], "doi"), Some("{10.0000/fixture.2099.001}"));
}

// scenario: generated-files/Other fields are kept
#[test]
fn bib_keeps_fields_the_card_lacks() {
    let root = base("keeps");
    std::fs::write(
        root.join("library.bib"),
        "@article{Testauthor_2099, title={A synthetic paper for testing the base check},\n \
volume={7}, author={Testauthor, Anna and Example, Bob}, DOI={10.0000/FIXTURE.2099.001},\n \
journal={Journal of Fixtures}, year={2099}, month=Nov, pages={1--9} }\n@article{Gone_2000, title={No card}}\n",
    )
    .unwrap();
    let (order, entries) = bib_entries(&root, None);
    assert_eq!(order, ["Testauthor_2099"]); // an entry without a card is dropped
    let f = &entries["Testauthor_2099"];
    assert_eq!((field(f, "volume"), field(f, "pages"), field(f, "month")), (Some("{7}"), Some("{1--9}"), Some("Nov")));
    assert_eq!(field(f, "author"), Some("{Testauthor, Anna and Example, Bob}")); // full names kept
    assert_eq!(field(f, "doi"), Some("{10.0000/FIXTURE.2099.001}")); // same DOI up to case: untouched
}

// scenario: generated-files/Card wins only the named fields
#[test]
fn card_wins_overrides_only_the_named_fields() {
    let root = base("winsnamed");
    std::fs::write(root.join("library.bib"), BIB_WITH_FULL_NAMES).unwrap();
    edit_card(
        &root,
        &[
            ("journal: \"Journal of Fixtures\"", "journal: \"J. Fixt.\""),
            ("type: article\n", "type: article\nvolume: 8\npages: \"2--3\"\n"),
        ],
    );
    let (_, plain) = bib_entries(&root, None);
    let f = &plain["Testauthor_2099"];
    assert_eq!((field(f, "journal"), field(f, "volume")), (Some("{Journal of Fixtures}"), Some("{7}"))); // bib kept
    std::fs::write(root.join("library.bib"), BIB_WITH_FULL_NAMES).unwrap();
    let (_, wins) = bib_entries(&root, Some(("Testauthor_2099", "journal, volume")));
    let f = &wins["Testauthor_2099"];
    assert_eq!((field(f, "journal"), field(f, "volume")), (Some("{J. Fixt.}"), Some("{8}")));
    assert_eq!(field(f, "pages"), Some("{1--9}")); // not named: kept
    assert_eq!(field(f, "author"), Some("{Testauthor, Anna and Example, Bob}"));
}

#[test]
fn card_wins_author_and_empty_field() {
    let root = base("winsauthor");
    std::fs::write(root.join("library.bib"), BIB_WITH_FULL_NAMES).unwrap();
    let (_, entries) = bib_entries(&root, Some(("Testauthor_2099", "author,pages")));
    let f = &entries["Testauthor_2099"];
    assert_eq!(field(f, "author"), Some("{Testauthor A. and Example B.}"));
    assert_eq!(field(f, "pages"), None); // the card has no pages: removed
}

#[test]
fn card_wins_without_option_is_unchanged() {
    let root = base("winsnone");
    std::fs::write(root.join("library.bib"), BIB_WITH_FULL_NAMES).unwrap();
    build(&root, "bib");
    let plain = read(&root, "library.bib");
    std::fs::write(root.join("library.bib"), BIB_WITH_FULL_NAMES).unwrap();
    let cards = merlit_cli::build::load_cards(&root).unwrap();
    assert_eq!(bib::bib_text(&cards, Some(BIB_WITH_FULL_NAMES), None).unwrap(), plain);
}

#[test]
fn card_wins_refuses_bad_key_or_field() {
    let root = base("winsbad");
    let cards = merlit_cli::build::load_cards(&root).unwrap();
    for (key, names) in
        [("Nobody_2000", vec!["journal"]), ("Testauthor_2099", vec!["month"]), ("Testauthor_2099", vec![])]
    {
        let names: Vec<String> = names.into_iter().map(String::from).collect();
        let e = bib::bib_text(&cards, None, Some((key, &names))).unwrap_err();
        assert!(e.starts_with("--card-wins: "), "{e}");
    }
}

// scenario: generated-files/Bad card-wins arguments are refused
#[test]
fn card_wins_cli() {
    let root = base("winscli");
    std::fs::write(root.join("library.bib"), BIB_WITH_FULL_NAMES).unwrap();
    let out = run(&root, &["build", "bib", "--card-wins", "Testauthor_2099", "author"]);
    assert_eq!(out.status.code(), Some(0));
    assert!(read(&root, "library.bib").contains("Testauthor A. and Example B."));
    let before = std::fs::read(root.join("library.bib")).unwrap();
    let out = run(&root, &["build", "bib", "--card-wins", "Testauthor_2099", "month"]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        "--card-wins: unknown field(s) month (want title, author, journal, year, doi, volume, number, pages, publisher, url)\n"
    );
    let out = run(&root, &["build", "bib", "--card-wins", "Nobody_2000", "title"]);
    assert_eq!(
        (out.status.code(), String::from_utf8(out.stderr).unwrap()),
        (Some(2), "--card-wins: no card with key 'Nobody_2000'\n".to_string())
    );
    assert_eq!(run(&root, &["build", "bib", "--card-wins", "Testauthor_2099"]).status.code(), Some(2)); // one value: usage error
    assert_eq!(std::fs::read(root.join("library.bib")).unwrap(), before);
}

#[test]
fn new_entry_takes_optional_card_fields() {
    let root = base("optional");
    add_paper(&root, "2098_Other_second", "Other_2098", 2098, "Second paper");
    let card = root.join("papers/2098_Other_second/card.md");
    let text = std::fs::read_to_string(&card)
        .unwrap()
        .replace("type: article\n", "type: article\nvolume: 14\npages: \"1--12\"\nurl:   # none\n");
    std::fs::write(&card, text).unwrap();
    let (_, entries) = bib_entries(&root, None);
    let f = &entries["Other_2098"];
    let names: Vec<&str> = f.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["title", "author", "journal", "year", "volume", "pages", "doi"]);
    assert_eq!((field(f, "volume"), field(f, "pages")), (Some("{14}"), Some("{1--12}")));
    // an existing entry is not touched by them
    std::fs::write(root.join("library.bib"), "@article{Other_2098, title={Second paper}, volume={3}}\n").unwrap();
    let (_, entries) = bib_entries(&root, None);
    assert_eq!(field(&entries["Other_2098"], "volume"), Some("{3}"));
}

#[test]
fn card_wins_for_title_year_doi() {
    let root = base("titleyeardoi");
    std::fs::write(
        root.join("library.bib"),
        "@article{Testauthor_2099, title={Old title}, doi={10.9/old}, year={2000}, volume={7}}\n",
    )
    .unwrap();
    let (_, entries) = bib_entries(&root, None);
    let f = &entries["Testauthor_2099"];
    assert_eq!(field(f, "title"), Some("{A synthetic paper for testing the base check}"));
    assert_eq!((field(f, "doi"), field(f, "year")), (Some("{10.0000/fixture.2099.001}"), Some("{2099}")));
    assert_eq!(field(f, "volume"), Some("{7}"));
}

// scenario: generated-files/Rebuild gives the same files
#[test]
fn rebuild_is_stable() {
    let root = base("stable");
    std::fs::write(root.join("library.bib"), "@article{Testauthor_2099, volume={7}, title={x}}\n").unwrap();
    build(&root, "index");
    build(&root, "bib");
    let (index, bib_first) =
        (std::fs::read(root.join("INDEX.md")).unwrap(), std::fs::read(root.join("library.bib")).unwrap());
    build(&root, "index");
    build(&root, "bib");
    assert_eq!(std::fs::read(root.join("INDEX.md")).unwrap(), index);
    assert_eq!(std::fs::read(root.join("library.bib")).unwrap(), bib_first);
}

// scenario: generated-files/Text that is not UTF-8 is refused
#[test]
fn a_card_or_bib_that_is_not_utf8_is_refused_without_writing() {
    let root = base("notutf8");
    std::fs::write(root.join("library.bib"), b"@article{Testauthor_2099, title={\xff}}\n").unwrap();
    let out = run(&root, &["build", "bib"]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(std::fs::read(root.join("library.bib")).unwrap(), b"@article{Testauthor_2099, title={\xff}}\n");
    let before = read(&root, "INDEX.md");
    std::fs::write(root.join(PAPER).join("card.md"), b"---\nkey: K\ntitle: \xff\n---\n").unwrap();
    assert_ne!(run(&root, &["build", "index"]).status.code(), Some(0));
    assert_eq!(read(&root, "INDEX.md"), before);
}

#[test]
fn build_bib_leaves_references_bib_alone_and_takes_no_entry_from_it() {
    let root = base("references");
    let refs = "@misc{Roe_2019,\n  title = {Z},\n  year = {2019},\n}\n";
    std::fs::write(root.join("references.bib"), refs).unwrap();
    build(&root, "bib");
    assert_eq!(read(&root, "references.bib"), refs);
    assert!(!read(&root, "library.bib").contains("Roe_2019"));
}
