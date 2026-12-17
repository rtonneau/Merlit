//! Unit tests of the base check on in-memory bases; the command is tested on copies of
//! tests/fixture in crates/merlit/tests/check.rs. Expected values are what check.py gave (Python 3.14).

use super::*;
use crate::source::MemSource;

/// No git, no records database.
struct NoEnv;

impl Env for NoEnv {
    fn machine_name(&self) -> String {
        "PC1".into()
    }

    fn fresh_records_sql(&self) -> Option<String> {
        None
    }

    fn sqlite_dump(&self, _: &[u8]) -> Result<String, String> {
        Err("no database here".into())
    }
}

fn paths() -> Paths {
    Paths::new("/base", '/', false)
}

const CARD: &str = "---\nkey: Doe_2020\ntitle: \"T\"\nauthors: [Doe J.]\nyear: 2020\nadded: 2026-01-02\ndoi: 10.1/x\ntags: [flash]\ntype: article\n---\n";

/// One paper folder, `papers/2020_Doe_x`, with its card, text and assets; no generated files.
fn base() -> MemSource {
    let mut src = MemSource::new();
    src.insert("tags.toml", "[tags]\nflash = \"\"\n")
        .insert("papers/2020_Doe_x/card.md", CARD)
        .insert("papers/2020_Doe_x/2020_Doe_x.lite.md", "<!-- page 1 -->\n\ntext\n")
        .insert("papers/2020_Doe_x/assets/references.md", "");
    src
}

fn messages(src: &MemSource) -> Vec<String> {
    check(src, &NoEnv, &paths()).errors.into_iter().map(|f| f.message).collect()
}

#[test]
fn fences_are_removed_as_the_regex_removes_them() {
    for (text, want) in [
        ("a\n```\nx\n```\nb\n", "a\n\nb\n"),
        ("```\nx\n```", ""),
        ("```py\nx\n``` \t\nb", "\nb"),
        ("~~~\nx\n```\ny\n~~~\nz", "\nz"),
        ("```\nunclosed\n", "```\nunclosed\n"),
        ("a```\n```\nb\n```x\n```\nc", "a```\n\nc"),
        ("```\n```\n", "\n"),
        ("x\n~~~~\nin\n~~~\n", "x\n\n"),
        ("```\r\nx\r\n```\r\ny", "```\r\nx\r\n```\r\ny"),
    ] {
        assert_eq!(synthesis::remove_fences(text), want, "{text:?}");
    }
}

#[test]
fn a_date_is_a_real_calendar_date_in_ascii_digits() {
    for (value, want) in [
        ("2026-11-23", true),
        ("2026-13-01", false),
        ("2026-02-30", false),
        ("2024-02-29", true),
        ("2100-02-29", false),
        ("2000-02-29", true),
        ("0000-01-01", false),
        ("26-11-23", false),
        ("yesterday", false),
        ("2026-1-01", false),
        ("2026-11-23 ", false),
        ("2026/11/23", false),
        ("٢٠٢٦-11-23", false),
    ] {
        assert_eq!(paper::valid_date(value), want, "{value:?}");
    }
}

#[test]
fn a_minimal_base_passes_and_counts_its_papers() {
    let report = check(&base(), &NoEnv, &paths());
    // no INDEX.md or library.bib: the generated-file errors only
    let others: Vec<&Failure> = report.errors.iter().filter(|f| f.kind != "generated").collect();
    assert!(others.is_empty(), "{others:?}");
    assert_eq!(report.papers, 1);
    assert!(report.errors.iter().all(|f| f.paper.is_none()));
}

#[test]
fn failures_carry_their_paper_and_kind() {
    let mut src = base();
    src.insert("papers/2020_Doe_x/card.md", CARD.replace("doi: 10.1/x\n", "").replace("[flash]", "[nope]"));
    let report = check(&src, &NoEnv, &paths());
    let field = report.errors.iter().find(|f| f.message.contains("missing field 'doi'")).unwrap();
    assert_eq!((field.paper.as_deref(), field.kind), (Some("2020_Doe_x"), KIND_CARD_FIELD));
    assert_eq!(field.message, "/base/papers/2020_Doe_x/card.md: missing field 'doi'");
    let tag = report.errors.iter().find(|f| f.message.contains("nope")).unwrap();
    assert_eq!((tag.paper.as_deref(), tag.kind), (Some("2020_Doe_x"), KIND_STALE_TAG));
}

// scenario: base-check/Text that is not UTF-8 is an error
#[test]
fn a_file_that_is_not_utf8_is_an_error_not_a_stop() {
    let mut src = base();
    src.insert("papers/2020_Doe_x/card.md", b"---\nkey: \xff\n---\n".to_vec());
    src.insert("tasks/t.md", b"\xfe".to_vec());
    let errors = messages(&src);
    assert!(
        errors.iter().any(|e| e.starts_with("/base/papers/2020_Doe_x/card.md: ") && e.contains("not UTF-8")),
        "{errors:?}"
    );
    assert!(errors.iter().any(|e| e.starts_with("/base/tasks/t.md: ") && e.contains("not UTF-8")), "{errors:?}");
}

#[test]
fn messages_use_the_separator_of_the_paths() {
    let report = check(&base(), &NoEnv, &Paths::new(r"C:\base", '\\', true));
    assert!(report.errors.iter().any(|f| f.message.starts_with(r"C:\base\INDEX.md")), "{:?}", report.errors);
}

// scenario: base-check/Conflict copy is reported
#[test]
fn onedrive_conflict_copies_are_errors_but_hyphenated_names_are_not() {
    let mut src = base();
    src.insert("env/LAB2/settings.toml", "")
        .insert("env/LAB-21-19/settings.toml", "")
        .insert("notes/a.md", "x")
        .insert("notes/a-PC1.md", "x")
        .insert("notes/a-lab2-3.md", "x")
        .insert("notes/b-PC1.md", "x") // no b.md: not a copy
        .insert("notes/d.md", "x")
        .insert("notes/d-LAB-21-19.md", "x")
        .insert("notes/d-LAB-21-19-2.md", "x")
        .insert("papers/2020_Doe_x/digitised/fig.json", "{}")
        .insert("papers/2020_Doe_x/digitised/fig-35.json", "{}");
    let errors: Vec<String> =
        check(&src, &NoEnv, &paths()).errors.into_iter().filter(|f| f.kind == "conflict").map(|f| f.message).collect();
    assert_eq!(
        errors,
        [
            "/base/notes/a-PC1.md: OneDrive conflict copy of a.md",
            "/base/notes/a-lab2-3.md: OneDrive conflict copy of a.md",
            "/base/notes/d-LAB-21-19-2.md: OneDrive conflict copy of d.md",
            "/base/notes/d-LAB-21-19.md: OneDrive conflict copy of d.md"
        ],
        "{errors:?}"
    );
}

#[test]
fn paper_by_key_finds_a_folder_or_a_card_key() {
    let src = base();
    assert_eq!(paper_by_key(&src, &paths(), "2020_Doe_x").as_deref(), Some("2020_Doe_x"));
    assert_eq!(paper_by_key(&src, &paths(), "Doe_2020").as_deref(), Some("2020_Doe_x"));
    assert_eq!(paper_by_key(&src, &paths(), "Nobody_1900"), None);
}

#[test]
fn json_of_a_failure_names_message_paper_and_kind() {
    let f = Failure::new("m", Some("p"), KIND_CORRECTION);
    assert_eq!(
        serde_json::to_value(&f).unwrap(),
        serde_json::json!({"message": "m", "paper": "p", "kind": "correction"})
    );
    assert_eq!(f.to_string(), "m");
}

// scenario: base-check/Empty tag table is valid
#[test]
fn an_empty_tags_table_is_valid_and_a_missing_one_is_not() {
    let mut src = MemSource::new();
    src.insert("tags.toml", "[tags]\n");
    assert_eq!(load_tag_table(&src, &paths()), Ok(vec![]));
    src.insert("tags.toml", "# no table\n");
    assert!(load_tag_table(&src, &paths()).unwrap_err().contains("needs a [tags] table"));
    // a card tag the empty list lacks is still an error
    let mut src = base();
    src.insert("tags.toml", "[tags]\n");
    assert!(messages(&src).iter().any(|m| m.contains("flash")), "{:?}", messages(&src));
}

/// The messages of the `collections` errors, and the warnings, of the base with this collections.toml.
fn collections_found(text: &str) -> (Vec<String>, Vec<String>) {
    let mut src = base();
    src.insert("collections.toml", text);
    let report = check(&src, &NoEnv, &paths());
    (report.errors.into_iter().filter(|f| f.kind == "collections").map(|f| f.message).collect(), report.warnings)
}

// scenario: base-check/Invalid collections file is an error
#[test]
fn an_invalid_collections_file_names_the_collection_and_the_reason() {
    let a = "[[collections]]\nid = \"a\"\nname = \"A\"\n";
    let b = "[[collections]]\nid = \"b\"\nname = \"B\"\nparent = \"a\"\npapers = []\n";
    for (text, want) in [
        ("[[collections]\n".to_string(), vec!["not valid TOML"]),
        (
            format!("{a}papers = []\n{}papers = []\n", a.replace("\"A\"", "\"Other\"")),
            vec!["'A' and 'Other' share the id 'a'"],
        ),
        (b.to_string(), vec!["'B': its parent 'a' does not exist"]),
        (format!("{a}filters = {{tag = \"flash\"}}\n{b}"), vec!["'B': its parent 'A' is a smart collection"]),
        (
            format!("{a}parent = \"b\"\npapers = []\n{b}"),
            vec!["'A': its parent is itself or inside it", "'B': its parent is itself or inside it"],
        ),
        (format!("{a}parent = \"a\"\npapers = []\n"), vec!["'A': its parent is itself or inside it"]),
        (format!("{a}papers = []\nfilters = {{tag = \"flash\"}}\n"), vec!["'A': it has both papers and filters"]),
    ] {
        let (errors, warnings) = collections_found(&text);
        assert!(errors.len() == want.len() && warnings.is_empty(), "{text}: {errors:?} {warnings:?}");
        for (e, w) in errors.iter().zip(want) {
            assert!(e.starts_with("/base/collections.toml: ") && e.contains(w), "{w}: {e}");
        }
    }
}

// scenario: base-check/Missing paper is a warning
#[test]
fn a_missing_paper_of_a_collection_is_a_warning() {
    let (errors, warnings) =
        collections_found("[[collections]]\nid = \"a\"\nname = \"A\"\npapers = [\"2020_Doe_x\", \"1999_Gone\"]\n");
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(warnings, ["/base/collections.toml: collection 'A': no paper folder '1999_Gone'"]);
}

/// The messages of the `references` errors, and the warnings, of the base with this references.bib.
fn references_found(text: &str) -> (Vec<String>, Vec<String>) {
    let mut src = base();
    src.insert("references.bib", text);
    let report = check(&src, &NoEnv, &paths());
    (report.errors.into_iter().filter(|f| f.kind == "references").map(|f| f.message).collect(), report.warnings)
}

// scenario: base-check/Invalid references file is an error
#[test]
fn an_invalid_references_file_names_the_key_or_the_line() {
    for (text, want) in [
        (
            "@misc{Roe_2019, title={Z}}\n@misc{Roe_2019, title={Y}}\n",
            "line 2: the key 'Roe_2019' is used twice (first at line 1)",
        ),
        ("@misc{Roe_2019, title={Z}}\nstray @ text\n", "line 2: an '@' that opens no entry"),
        ("@misc{Roe_2019, title={Z}\n", "line 1: entry 'Roe_2019' is not closed"),
        ("@misc{Doe_2020, title={Z}}\n", "the key 'Doe_2020' is also the key of the card in 2020_Doe_x"),
    ] {
        let (errors, warnings) = references_found(text);
        assert!(errors.len() == 1 && warnings.is_empty(), "{text}: {errors:?} {warnings:?}");
        assert_eq!(errors[0], format!("/base/references.bib: {want}"));
    }
    assert_eq!(references_found("@misc{Roe_2019, title={Z}}\n"), (vec![], vec![]));
}

// scenario: base-check/Reference that became a paper is a warning
#[test]
fn a_listed_reference_with_the_doi_of_a_paper_is_a_warning() {
    let (errors, warnings) = references_found(
        "@misc{Roe_2019, title={Z}, doi={https://doi.org/10.1/X}}\n@misc{Poe_2018, doi={10.9/other}}\n",
    );
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(warnings, ["/base/references.bib: 'Roe_2019' has the DOI of the paper 'Doe_2020': the paper is cited in its place, remove the Listed reference"]);
}
