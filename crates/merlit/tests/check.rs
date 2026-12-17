//! `merlit check` on temp copies of tests/fixture (and on the repository, read only), ported
//! from tests/test_check.py, tests/test_synthesis.py and the check.py cases of test_build.py,
//! test_records.py, test_records_db.py, test_authors.py, test_lite.py, test_corrections.py and
//! test_migrate.py (check.py is gone). A Python `check.check(root)` is [`Base::errors`] here (the
//! library function the command runs, with each failure's paper and kind), `check.main([...])` is
//! the command ([`Base::run`]).
//!
//! Python test (at the ticket base) → Rust test here:
//! - test_check.py test_fixture_passes → `fixture_passes`
//! - test_bad_tag → `bad_tag`
//! - test_tags_file_missing → `tags_file_missing`
//! - test_tags_file_malformed[4 cases] → `tags_file_malformed`
//! - test_tag_table_keeps_file_order_and_descriptions → `tag_table_keeps_file_order` (the descriptions:
//!   tests/tasks.rs `tag_table_keeps_file_order_and_descriptions`, the reader `merlit tasks` uses)
//! - test_missing_field → `missing_field`
//! - test_missing_added → `missing_added`
//! - test_bad_added[4 cases] → `bad_added`
//! - test_duplicate_key → `duplicate_key`
//! - test_bad_key_shape → `bad_key_shape`
//! - test_misnamed_lite → `misnamed_lite`
//! - test_missing_assets → `missing_assets`
//! - test_obsolete_topic_field → `obsolete_topic_field`
//! - test_empty_tags → `empty_tags`
//! - test_legacy_topic_folder → `legacy_topic_folder`
//! - test_paper_folder_outside_papers → `paper_folder_outside_papers`
//! - test_topic_level_inside_papers → `topic_level_inside_papers`
//! - test_missing_papers_dir → `missing_papers_dir`
//! - test_main_exit_codes → `main_exit_codes`
//! - test_fixture_task_exists → `fixture_task_exists`
//! - test_no_tasks_dir_is_valid → `no_tasks_dir_is_valid`
//! - test_tasks_readme_ignored → `tasks_readme_ignored`
//! - test_task_no_frontmatter → `task_no_frontmatter`
//! - test_invalid_task_field[13 cases] → `invalid_task_field`
//! - test_task_web_optional → `task_web_optional`
//! - test_fixture_issue_exists → `fixture_issue_exists`
//! - test_no_issues_dir_is_valid → `no_issues_dir_is_valid`
//! - test_issues_readme_ignored → `issues_readme_ignored`
//! - test_issue_no_frontmatter → `issue_no_frontmatter`
//! - test_invalid_issue_field[7 cases] → `invalid_issue_field`
//! - test_issue_statuses[3 cases] → `issue_statuses`
//! - test_issue_severities[2 cases] → `issue_severities`
//! - test_issue_task_optional → `issue_task_optional`
//! - test_issue_decision_section_is_valid[2 cases] → `issue_decision_section_is_valid`
//! - test_issue_decision_is_what_the_dashboard_writes → `issue_decision_is_what_the_dashboard_writes`
//! - test_issue_decision_on_open_issue → `issue_decision_on_open_issue`
//! - test_issue_decision_malformed[3 cases] → `issue_decision_malformed`
//! - test_issue_decision_in_code_fence_is_not_a_section → `issue_decision_in_code_fence_is_not_a_section`
//! - test_issue_decided_without_decision_section_is_valid → `issue_decided_without_decision_section_is_valid`
//! - test_list_items_keep_inner_quotes → `list_items_keep_inner_quotes` (and the core's
//!   `tasks::tests`, the task-file reader)
//! - test_paper_option_accepts_card_key → `paper_option_accepts_card_key`
//! - test_v1_records_are_refused_with_the_migrate_hint → `v1_records_are_refused_with_the_migrate_hint`
//! - test_v2_source_and_figure_fields_are_validated → `v2_source_and_figure_fields_are_validated`
//! - test_si_records_are_checked_against_the_si_markers → `si_records_are_checked_against_the_si_markers`
//! - test_si_record_verified_page_is_checked_against_the_si_markers → `si_record_verified_page_is_checked_against_the_si_markers`
//! - test_si_record_in_a_paper_without_si_text → `si_record_in_a_paper_without_si_text`
//! - test_digitised_records_are_checked_against_their_file_by_the_cli → `digitised_records_are_checked_against_their_file`
//! - test_synthesis.py test_valid_citations[6 cases] → `synthesis_valid_citations`
//! - test_no_synthesis_dir_is_valid → `synthesis_no_dir_is_valid`
//! - test_readme_ignored → `synthesis_readme_ignored`
//! - test_bad_citations[10 cases] → `synthesis_bad_citations`
//! - test_record_in_paper_without_records → `synthesis_record_in_paper_without_records`
//! - test_bad_name → `synthesis_bad_name`
//! - test_prefix_must_be_a_tag → `synthesis_prefix_must_be_a_tag`
//! - test_frontmatter_errors → `synthesis_frontmatter_errors`
//! - test_repository_pages_pass → `synthesis_repository_pages_pass`
//! - test_valid_si_citations[2 cases] → `synthesis_valid_si_citations`
//! - test_bad_si_citations[2 cases] → `synthesis_bad_si_citations`
//! - test_si_citation_in_a_paper_without_si_text → `synthesis_si_citation_in_a_paper_without_si_text`
//! - test_build.py test_rebuild_is_stable (its check half) → `generated_rebuild_is_stable_and_checks`
//!   (the build half: crates/merlit/tests/build_bib_index.rs `rebuild_is_stable`)
//! - test_check_fails_when_generated_file_is_stale_or_missing[2 cases] → `generated_file_stale_or_missing`
//! - test_check_fails_when_a_card_changes_without_rebuild → `generated_card_changed_without_rebuild`
//! - test_records.py test_load_records_none_when_absent and test_check_ignores_a_paper_without_records
//!   → `records_check_ignores_a_paper_without_records`
//! - test_check_accepts_valid_records → `records_check_accepts_valid_records`
//! - test_check_reports_parse_error_with_path_and_line → `records_check_reports_parse_error_with_path_and_line`
//! - test_check_reports_wrong_version → `records_check_reports_wrong_version`
//! - test_check_matches_ids_against_the_card_key → `records_check_matches_ids_against_the_card_key`
//! - test_check_reports_duplicate_ids → `records_check_reports_duplicate_ids`
//! - test_check_requires_the_page_among_the_lite_markers → `records_check_requires_the_page_among_the_lite_markers`
//! - test_check_requires_the_verified_page_among_the_markers → `records_check_requires_the_verified_page_among_the_markers`
//! - test_check_paper_filter_keeps_record_errors → `records_check_paper_filter_keeps_record_errors`
//! - test_migrate.py test_check_rejects_a_schema_version_other_than_current (its check half) →
//!   `records_check_rejects_a_schema_version_other_than_current`
//! - test_records_db.py test_check_passes_when_the_files_are_fresh → `db_check_passes_when_the_files_are_fresh`
//! - test_check_needs_nothing_without_records_or_files → `db_check_needs_nothing_without_records_or_files`
//! - test_check_fails_when_the_files_are_missing → `db_check_fails_when_the_files_are_missing`
//! - test_check_fails_when_records_sql_differs → `db_check_fails_when_records_sql_differs`
//! - test_check_fails_when_a_record_changed_after_the_build → `db_check_fails_when_a_record_changed_after_the_build`
//! - test_check_fails_when_a_records_yaml_is_removed → `db_check_fails_when_a_records_yaml_is_removed`
//! - test_check_fails_when_the_sqlite_content_differs → `db_check_fails_when_the_sqlite_content_differs`
//! - test_check_fails_when_the_sqlite_is_not_a_database → `db_check_fails_when_the_sqlite_is_not_a_database`
//! - test_the_sqlite_header_is_not_compared → `db_the_sqlite_header_is_not_compared`
//! - test_invalid_records_are_reported_once_not_as_a_stale_db → `db_invalid_records_are_reported_once_not_as_a_stale_db`
//! - test_db_errors_are_not_about_a_paper → `db_errors_are_not_about_a_paper`
//! - test_the_committed_files_are_fresh (its check half) → `db_the_committed_files_are_fresh`
//! - test_check_fails_when_authors_toml_changed_after_the_build → `db_check_fails_when_authors_toml_changed_after_the_build`
//! - test_check_fails_when_the_authors_tables_are_stale → `db_check_fails_when_the_authors_tables_are_stale`
//! - test_authors.py test_load_of_a_missing_file_is_empty → `authors_load_of_a_missing_file_is_empty`
//! - test_the_committed_file_loads → `authors_the_committed_file_loads`
//! - test_check_passes_with_a_good_file → `authors_check_passes_with_a_good_file`
//! - test_check_fails_on_a_bad_orcid → `authors_check_fails_on_a_bad_orcid`
//! - test_check_fails_on_malformed_toml → `authors_check_fails_on_malformed_toml`
//! - test_check_warns_about_an_orphan_without_failing → `authors_check_warns_about_an_orphan_without_failing`
//! - test_check_main_prints_the_warning_and_still_passes → `authors_check_main_prints_the_warning_and_still_passes`
//! - test_lite.py test_check_accepts_the_fixture_markers → `markers_fixture_accepted`
//! - test_check_requires_markers → `markers_required`
//! - test_check_requires_strictly_increasing_markers[3 cases] → `markers_strictly_increasing`
//! - test_check_allows_gaps_and_rejects_malformed_markers → `markers_gaps_allowed_malformed_rejected`
//! - test_check_validates_the_si_markers → `markers_of_the_si_are_validated`
//! - test_check_wants_the_si_named_after_the_folder → `si_named_after_the_folder`
//! - test_corrections.py test_a_check_that_cannot_run_is_a_failure → `a_corrections_file_that_does_not_read_is_one_failure`
//!   (its second half, a missing `merlit` binary, has no counterpart: the check no longer runs a command)
//! - test_a_paper_without_corrections_is_not_checked → `a_paper_without_corrections_is_not_checked`
//!
//! The other cases of those files were ported earlier (build_bib_index.rs, build_lite.rs,
//! migrate.rs, records_db.rs and the core's records.rs, records_db.rs, authors.rs); `--added-since` and the
//! `--paper` output are tested through the batch launcher in tests/tasks.rs.

use std::path::{Path, PathBuf};
use std::process::Command;

use merlit_cli::check::{self, paths_of, resolved_root};
use merlit_cli::source::DiskSource;
use merlit_core::check::{load_authors, Failure};

const FOLDER: &str = "2099_Testauthor_synthetic_paper";
const PAPER: &str = "papers/2099_Testauthor_synthetic_paper";
const LITE: &str = "2099_Testauthor_synthetic_paper.lite.md";
const SI: &str = "2099_Testauthor_synthetic_paper.si.lite.md";
const KEY: &str = "Testauthor_2099";
const TASK: &str = "tasks/example_task.md";
const ISSUE: &str = "issues/example_issue.md";
const GOOD_ORCID: &str = "0000-0002-1825-0097";
const BAD_ORCID: &str = "0000-0002-1825-0098";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap().to_path_buf()
}

fn fixture() -> PathBuf {
    repo().join("tests").join("fixture")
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

/// A temp copy of the fixture base, removed when dropped.
struct Base {
    root: PathBuf,
}

impl Base {
    fn new(name: &str) -> Base {
        let root = std::env::temp_dir().join(format!("merlit-check-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        copy_dir(&fixture(), &root);
        Base { root }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    fn paper(&self, name: &str) -> PathBuf {
        self.root.join(PAPER).join(name)
    }

    fn read(&self, rel: &str) -> String {
        String::from_utf8(std::fs::read(self.path(rel)).unwrap()).unwrap()
    }

    fn write(&self, rel: &str, text: &str) {
        let p = self.path(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    /// Replace `old` (which must be there) by `new` in the file `rel`.
    fn edit(&self, rel: &str, old: &str, new: &str) {
        let text = self.read(rel);
        assert!(text.contains(old), "{old:?} not in {rel}");
        self.write(rel, &text.replacen(old, new, 1));
    }

    fn edit_card(&self, old: &str, new: &str) {
        self.edit(&format!("{PAPER}/card.md"), old, new);
    }

    fn remove(&self, rel: &str) {
        let p = self.path(rel);
        if p.is_dir() {
            std::fs::remove_dir_all(p).unwrap();
        } else {
            std::fs::remove_file(p).unwrap();
        }
    }

    fn report(&self) -> merlit_core::check::Report {
        check::check(&self.root)
    }

    fn errors(&self) -> Vec<Failure> {
        self.report().errors
    }

    fn messages(&self) -> Vec<String> {
        self.errors().into_iter().map(|f| f.message).collect()
    }

    /// The messages of the failures of these kinds.
    fn of_kind(&self, kinds: &[&str]) -> Vec<String> {
        self.errors().into_iter().filter(|f| kinds.contains(&f.kind)).map(|f| f.message).collect()
    }

    /// `merlit --root <root> <args>`: exit code and standard output.
    fn run(&self, args: &[&str]) -> (i32, String) {
        run_at(&self.root, args)
    }

    /// `merlit build db`, which must succeed.
    fn build_db(&self) {
        let (code, out) = self.run(&["build", "db"]);
        assert_eq!(code, 0, "{out}");
    }
}

impl Drop for Base {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn run_at(root: &Path, args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_merlit")).arg("--root").arg(root).args(args).output().unwrap();
    (out.status.code().unwrap(), String::from_utf8(out.stdout).unwrap())
}

fn has(errors: &[String], needles: &[&str]) -> bool {
    errors.iter().any(|e| needles.iter().all(|n| e.contains(n)))
}

// ---- test_check.py: papers and cards ---------------------------------------------------

// scenario: base-check/Fixture base passes
#[test]
fn fixture_passes() {
    let report = check::check(&fixture());
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!(report.papers, 1);
}

// scenario: base-check/Unknown tag is reported
#[test]
fn bad_tag() {
    let base = Base::new("bad-tag");
    base.edit_card("[flash, radiolysis, review]", "[flash, notatag]");
    assert!(has(&base.messages(), &["card.md", "notatag"]));
}

// scenario: base-check/Unusable tag list is reported
#[test]
fn tags_file_missing() {
    let base = Base::new("tags-missing");
    base.remove("tags.toml");
    assert!(has(&base.messages(), &["tags.toml", "no tag list"]));
}

// scenario: base-check/Unusable tag list is reported
#[test]
fn tags_file_malformed() {
    let base = Base::new("tags-malformed");
    for body in ["[tags\nflash = ''", "[tags]\nBad_Name = ''", "[tags]\nflash = 3", "x = 1"] {
        base.write("tags.toml", body);
        assert!(has(&base.messages(), &["tags.toml"]), "{body:?}");
    }
}

#[test]
fn tag_table_keeps_file_order() {
    let base = Base::new("tags-order");
    base.write("tags.toml", "[tags]\nzeta = \"last letter\"\nalpha = \"\"\n");
    let root = resolved_root(&base.root);
    let names = merlit_core::check::load_tag_table(&DiskSource::new(&root), &paths_of(&root)).unwrap();
    assert_eq!(names, ["zeta", "alpha"]);
}

// scenario: base-check/Missing field is reported
#[test]
fn missing_field() {
    let base = Base::new("missing-field");
    base.edit_card("doi: 10.0000/fixture.2099.001\n", "");
    let errors = base.errors();
    assert!(
        errors.iter().any(|e| e.message.contains("card.md")
            && e.message.contains("missing field 'doi'")
            && e.kind == "card-field"),
        "{errors:?}"
    );
}

#[test]
fn missing_added() {
    let base = Base::new("missing-added");
    base.edit_card("added: 2026-11-23\n", "");
    assert!(has(&base.messages(), &["card.md", "missing field 'added'"]));
}

// scenario: base-check/Bad added date is reported
#[test]
fn bad_added() {
    let base = Base::new("bad-added");
    let mut was = "2026-11-23".to_string();
    for bad in ["2026-13-01", "2026-02-30", "26-11-23", "yesterday"] {
        base.edit_card(&format!("added: {was}"), &format!("added: {bad}"));
        assert!(has(&base.messages(), &["card.md", &format!("bad added date '{bad}'")]), "{bad}");
        was = bad.to_string();
    }
}

// scenario: base-check/Duplicate key is reported
#[test]
fn duplicate_key() {
    let base = Base::new("duplicate-key");
    let other = base.path("papers/2099_Testauthor_copy");
    copy_dir(&base.path(PAPER), &other);
    std::fs::rename(other.join(LITE), other.join("2099_Testauthor_copy.lite.md")).unwrap();
    assert!(has(&base.messages(), &["duplicate key", "card.md"]));
}

// scenario: base-check/Bad key shape is reported
#[test]
fn bad_key_shape() {
    let base = Base::new("key-shape");
    base.edit_card("key: Testauthor_2099", "key: testauthor2099");
    assert!(has(&base.messages(), &["card.md", "key shape"]));
}

// scenario: base-check/Text must be named after the folder
#[test]
fn misnamed_lite() {
    let base = Base::new("misnamed-lite");
    std::fs::rename(base.paper(LITE), base.paper("wrong_name.lite.md")).unwrap();
    assert!(has(&base.messages(), &[LITE]));
}

// scenario: base-check/Missing assets folder is reported
#[test]
fn missing_assets() {
    let base = Base::new("missing-assets");
    base.remove(&format!("{PAPER}/assets"));
    assert!(has(&base.messages(), &["assets"]));
}

// scenario: base-check/Obsolete topic is refused
#[test]
fn obsolete_topic_field() {
    let base = Base::new("topic-field");
    base.edit_card("tags: [", "topic: UHDR\ntags: [");
    assert!(has(&base.messages(), &["card.md", "obsolete field 'topic'", "Primary tag"]));
}

// scenario: base-check/Empty tag list counts as missing
#[test]
fn empty_tags() {
    let base = Base::new("empty-tags");
    base.edit_card("tags: [flash, radiolysis, review]", "tags: []");
    assert!(has(&base.messages(), &["card.md", "missing field 'tags'"]));
}

// scenario: base-check/Legacy topic folder is reported
#[test]
fn legacy_topic_folder() {
    let base = Base::new("legacy-topic");
    std::fs::create_dir(base.path("UHDR")).unwrap();
    assert!(has(&base.messages(), &["legacy topic folder", "UHDR"]));
}

// scenario: base-check/Paper folder outside papers is reported
#[test]
fn paper_folder_outside_papers() {
    let base = Base::new("outside-papers");
    copy_dir(&base.path(PAPER), &base.path("stray").join(FOLDER));
    assert!(has(&base.messages(), &["stray", "outside papers/"]));
}

#[test]
fn topic_level_inside_papers() {
    let base = Base::new("topic-level");
    std::fs::create_dir(base.path("papers/UHDR")).unwrap();
    std::fs::rename(base.path(PAPER), base.path("papers/UHDR").join(FOLDER)).unwrap();
    assert!(has(&base.messages(), &["UHDR", "card.md", "flat"]));
}

// scenario: base-check/Missing papers folder
#[test]
fn missing_papers_dir() {
    let base = Base::new("no-papers");
    base.remove("papers");
    let report = base.report();
    assert_eq!(report.papers, 0);
    assert!(report.errors.iter().any(|e| e.message.contains("missing papers/ directory")));
}

// scenario: base-check/Clean base exits 0
// scenario: base-check/Errors exit 1
#[test]
fn main_exit_codes() {
    let base = Base::new("exit-codes");
    assert_eq!(base.run(&["check"]), (0, "OK: 1 papers checked\n".to_string()));
    base.edit_card("[flash, radiolysis, review]", "[bogus]");
    let (code, out) = base.run(&["check"]);
    assert_eq!(code, 1);
    assert!(
        out.contains("card.md")
            && out.lines().any(|l| l.starts_with("ERROR "))
            && out.ends_with("problem(s) in 1 papers\n"),
        "{out}"
    );
}

// ---- test_check.py: tasks -------------------------------------------------------------

#[test]
fn fixture_task_exists() {
    assert!(fixture().join(TASK).is_file());
}

#[test]
fn no_tasks_dir_is_valid() {
    let base = Base::new("no-tasks");
    base.remove("tasks");
    assert!(base.messages().is_empty());
}

#[test]
fn tasks_readme_ignored() {
    let base = Base::new("tasks-readme");
    base.write("tasks/README.md", "# Tasks\n");
    assert!(base.messages().is_empty());
}

// scenario: base-check/Task without frontmatter is reported
#[test]
fn task_no_frontmatter() {
    let base = Base::new("task-no-fm");
    base.write(TASK, "just text\n");
    assert!(has(&base.messages(), &["example_task.md", "no frontmatter"]));
}

// scenario: base-check/Task fields are checked
#[test]
fn invalid_task_field() {
    const ALLOWED: &str = "allowed: [papers/2099_Testauthor_synthetic_paper/card.md, notes/*.md]";
    let cases: [(&str, &str, &str); 13] = [
        ("status: queued\n", "", "missing field 'status'"),
        ("status: queued", "status: waiting", "bad status 'waiting'"),
        ("paper: 2099_Testauthor_synthetic_paper\n", "", "missing field 'paper'"),
        (&format!("{ALLOWED}\n"), "", "missing field 'allowed'"),
        (ALLOWED, "allowed: []", "missing field 'allowed'"),
        (ALLOWED, "allowed: notes/*.md", "'allowed' must be a list"),
        ("done: [merlit check]\n", "", "missing field 'done'"),
        ("done: [merlit check]", "done: pytest", "'done' must be a list"),
        ("ocr_pages: 0\n", "", "missing field 'ocr_pages'"),
        ("ocr_pages: 0", "ocr_pages: -1", "bad ocr_pages '-1'"),
        ("ocr_pages: 0", "ocr_pages: many", "bad ocr_pages 'many'"),
        ("web: [doi.org]", "web: doi.org", "'web' must be a list"),
        ("Read the card and write a short note about the paper.\n", "", "empty body"),
    ];
    let base = Base::new("task-fields");
    let original = base.read(TASK);
    for (old, new, msg) in cases {
        base.write(TASK, &original);
        base.edit(TASK, old, new);
        let errors = base.errors();
        assert!(
            errors.iter().any(|e| e.message.contains("example_task.md") && e.message.contains(msg) && e.kind == "task"),
            "{msg}: {errors:?}"
        );
    }
}

#[test]
fn task_web_optional() {
    let base = Base::new("task-web");
    base.edit(TASK, "web: [doi.org]\n", "");
    assert!(base.messages().is_empty());
}

// ---- test_check.py: issues ------------------------------------------------------------

const DECISION: &str = "\n## Decision\n\n**Ruling (user, 2026-11-24):** Checked against the PDF.\n";

fn decide_issue(base: &Base, extra: &str, status: &str) {
    let text = base.read(ISSUE).replace("status: open", &format!("status: {status}"));
    base.write(ISSUE, &format!("{}\n{extra}", text.trim_end_matches('\n')));
}

#[test]
fn fixture_issue_exists() {
    assert!(fixture().join(ISSUE).is_file());
}

#[test]
fn no_issues_dir_is_valid() {
    let base = Base::new("no-issues");
    base.remove("issues");
    assert!(base.messages().is_empty());
}

#[test]
fn issues_readme_ignored() {
    let base = Base::new("issues-readme");
    base.write("issues/README.md", "# Issues\n");
    assert!(base.messages().is_empty());
}

// scenario: base-check/Issue without frontmatter is reported
#[test]
fn issue_no_frontmatter() {
    let base = Base::new("issue-no-fm");
    base.write(ISSUE, "just text\n");
    assert!(has(&base.messages(), &["example_issue.md", "no frontmatter"]));
}

// scenario: base-check/Issue fields are checked
#[test]
fn invalid_issue_field() {
    let cases = [
        ("status: open\n", "", "missing field 'status'"),
        ("status: open", "status: waiting", "bad status 'waiting'"),
        ("paper: 2099_Testauthor_synthetic_paper\n", "", "missing field 'paper'"),
        ("task: example_task", "task: [a, b]", "'task' must be a single value"),
        ("task: example_task", "task:", "'task' must be a single value"),
        ("task: example_task", "task: example_task\nseverity: info", "bad severity 'info'"),
        ("# Example issue\n\nA value in the synthetic paper looks wrong.\n", "", "empty body"),
    ];
    let base = Base::new("issue-fields");
    let original = base.read(ISSUE);
    for (old, new, msg) in cases {
        base.write(ISSUE, &original);
        base.edit(ISSUE, old, new);
        let errors = base.errors();
        assert!(
            errors
                .iter()
                .any(|e| e.message.contains("example_issue.md") && e.message.contains(msg) && e.kind == "issue"),
            "{msg}: {errors:?}"
        );
    }
}

// scenario: base-check/Issue statuses are open, decided and done
#[test]
fn issue_statuses() {
    let base = Base::new("issue-statuses");
    let original = base.read(ISSUE);
    for status in ["open", "decided", "done"] {
        base.write(ISSUE, &original.replace("status: open", &format!("status: {status}")));
        assert!(base.messages().is_empty(), "{status}");
    }
}

// scenario: base-check/Issue severity is error or warning
#[test]
fn issue_severities() {
    let base = Base::new("issue-severities");
    let original = base.read(ISSUE);
    for severity in ["error", "warning"] {
        base.write(
            ISSUE,
            &original.replace("task: example_task", &format!("task: example_task\nseverity: {severity}")),
        );
        assert!(base.messages().is_empty(), "{severity}");
    }
}

#[test]
fn issue_task_optional() {
    let base = Base::new("issue-task");
    base.edit(ISSUE, "task: example_task\n", "");
    assert!(base.messages().is_empty());
}

#[test]
fn issue_decision_section_is_valid() {
    let base = Base::new("decision-valid");
    let original = base.read(ISSUE);
    for status in ["decided", "done"] {
        base.write(ISSUE, &original);
        decide_issue(&base, DECISION, status);
        assert!(base.messages().is_empty(), "{status}");
    }
}

#[test]
fn issue_decision_is_what_the_dashboard_writes() {
    // status flipped in place, section appended, everything else untouched
    let base = Base::new("decision-dashboard");
    decide_issue(&base, DECISION, "decided");
    let text = base.read(ISSUE);
    assert!(text.starts_with("---\nstatus: decided\npaper:"));
    assert!(text.ends_with("\n\n## Decision\n\n**Ruling (user, 2026-11-24):** Checked against the PDF.\n"));
    assert!(base.messages().is_empty());
}

// scenario: base-check/Decision on an open issue is refused
#[test]
fn issue_decision_on_open_issue() {
    let base = Base::new("decision-open");
    decide_issue(&base, DECISION, "open");
    assert!(has(&base.messages(), &["example_issue.md", "on an open issue"]));
}

// scenario: base-check/Decision section is one and not empty
#[test]
fn issue_decision_malformed() {
    let base = Base::new("decision-malformed");
    let original = base.read(ISSUE);
    let twice = format!("{DECISION}{DECISION}");
    for (extra, msg) in [
        ("\n## Decision\n", "empty '## Decision' section"),
        ("\n## Decision\n\n   \n", "empty '## Decision' section"),
        (twice.as_str(), "more than one '## Decision' section"),
    ] {
        base.write(ISSUE, &original);
        decide_issue(&base, extra, "decided");
        assert!(has(&base.messages(), &["example_issue.md", msg]), "{msg}");
    }
}

#[test]
fn issue_decision_in_code_fence_is_not_a_section() {
    let base = Base::new("decision-fence");
    decide_issue(&base, "\n```\n## Decision\n```\n", "decided");
    assert!(base.messages().is_empty());
}

#[test]
fn issue_decided_without_decision_section_is_valid() {
    let base = Base::new("decided-no-section");
    base.edit(ISSUE, "status: open", "status: decided");
    assert!(base.messages().is_empty());
}

#[test]
fn list_items_keep_inner_quotes() {
    let fm = merlit_core::frontmatter::parse_check(
        "---\ndone: [python -c \"raise SystemExit(3)\", \"quoted\", 'single']\n---\n",
    )
    .unwrap();
    let want: Vec<String> = ["python -c \"raise SystemExit(3)\"", "quoted", "single"].map(String::from).to_vec();
    assert_eq!(fm.get("done"), Some(&merlit_core::frontmatter::Value::List(want)));
}

// scenario: base-check/Paper is named by folder or key
#[test]
fn paper_option_accepts_card_key() {
    let base = Base::new("paper-key");
    assert_eq!(base.run(&["check", "--paper", KEY]).0, 0);
    let (code, out) = base.run(&["check", "--paper", "Nobody_1900"]);
    assert_eq!(code, 2);
    assert!(out.contains("no paper folder or key"), "{out}");
    assert_eq!(base.run(&["check", "--paper"]), (2, "error: --paper needs a folder name\n".to_string()));
}

// ---- test_check.py: records -------------------------------------------------------------

const V2_RECORD: &str = "schema_version: 2\nrecords:\n  - id: Testauthor_2099#finding-1\n    type: finding\n    page: 2\n    statement: \"A claim.\"\n";

fn put_records(base: &Base, text: &str) {
    base.write(&format!("{PAPER}/records.yaml"), text);
}

/// The records errors of the paper (check.py `records_errors(folder, key)`).
fn record_errors(base: &Base) -> Vec<String> {
    base.errors()
        .into_iter()
        .filter(|f| f.kind == "records" && f.paper.as_deref() == Some(FOLDER))
        .map(|f| f.message)
        .collect()
}

#[test]
fn v1_records_are_refused_with_the_migrate_hint() {
    let base = Base::new("records-v1");
    put_records(&base, &V2_RECORD.replace("schema_version: 2", "schema_version: 1"));
    let errors = record_errors(&base);
    assert!(
        errors.len() == 1
            && errors[0].contains("unsupported schema_version 1")
            && errors[0].contains("merlit build migrate"),
        "{errors:?}"
    );
}

#[test]
fn v2_source_and_figure_fields_are_validated() {
    let base = Base::new("records-v2-fields");
    put_records(&base, V2_RECORD);
    assert_eq!(record_errors(&base), Vec::<String>::new());
    put_records(
        &base,
        &format!("{V2_RECORD}    source: main\n    figure: {{name: \"Fig. 1\", file: \"fig-1.json\"}}\n"),
    );
    // the shape is fine; the file is missing (the digitised check of crates/core/src/digitise.rs)
    assert_eq!(
        record_errors(&base).into_iter().filter(|e| !e.contains("missing file digitised/fig-1.json")).count(),
        0
    );
    put_records(&base, &format!("{V2_RECORD}    source: appendix\n"));
    assert!(has(&record_errors(&base), &["unknown source 'appendix'"]));
    put_records(&base, &format!("{V2_RECORD}    figure: {{name: \"Fig. 1\", file: \"a/fig-1.json\"}}\n"));
    assert!(has(&record_errors(&base), &["figure file must be"]));
}

#[test]
fn si_records_are_checked_against_the_si_markers() {
    let base = Base::new("records-si");
    let si_record = format!("{V2_RECORD}    source: si\n");
    put_records(&base, &si_record); // the fixture SI has markers 1 and 2: page 2 is fine
    assert_eq!(record_errors(&base), Vec::<String>::new());
    put_records(&base, &si_record.replace("page: 2", "page: 9"));
    let errors = record_errors(&base);
    assert!(
        errors.len() == 1 && errors[0].contains("page 9 has no '<!-- page 9 -->' marker in the SI text"),
        "{errors:?}"
    );
    // a main record is judged against the main text, not the SI
    put_records(&base, &V2_RECORD.replace("page: 2", "page: 9"));
    assert!(record_errors(&base)[0].contains("marker in the .lite.md"));
}

#[test]
fn si_record_verified_page_is_checked_against_the_si_markers() {
    let base = Base::new("records-si-verified");
    put_records(&base, &format!("{V2_RECORD}    source: si\n    verified: {{date: 2026-11-24, page: 9}}\n"));
    let errors = record_errors(&base);
    assert!(errors.len() == 1 && errors[0].contains("SI text") && errors[0].contains("verified"), "{errors:?}");
}

#[test]
fn si_record_in_a_paper_without_si_text() {
    let base = Base::new("records-no-si");
    base.remove(&format!("{PAPER}/{SI}"));
    // the SI correction of the fixture then has no text: not a records error
    put_records(&base, &format!("{V2_RECORD}    source: si\n"));
    assert!(has(&record_errors(&base), &["SI text"]));
    put_records(&base, V2_RECORD); // main records are unaffected
    assert_eq!(record_errors(&base), Vec::<String>::new());
}

#[test]
fn digitised_records_are_checked_against_their_file() {
    let base = Base::new("records-digitised");
    std::fs::create_dir(base.paper("digitised")).unwrap();
    std::fs::copy(fixture().join("wpd").join("fig-1.json"), base.paper("digitised").join("fig-1.json")).unwrap();
    let text = |g: &str| {
        format!(
            "schema_version: 2\nrecords:\n  - id: Testauthor_2099#gvalue-1\n    type: gvalue\n    page: 2\n    figure: {{name: \"Fig. 1\", file: \"fig-1.json\"}}\n    species: OH\n    g: {{value: {g}, unit: u}}\n    dose: {{value: 4.2341567, unit: Gy}}\n"
        )
    };
    put_records(&base, &text("2.7183"));
    assert_eq!(record_errors(&base), Vec::<String>::new());
    put_records(&base, &text("2.8"));
    let errors = record_errors(&base);
    assert!(errors.len() == 1 && errors[0].contains("no point of digitised/fig-1.json matches g 2.8"), "{errors:?}");
    let records = resolved_root(&base.root).join("papers").join(FOLDER).join("records.yaml");
    assert!(errors[0].starts_with(&format!("{}: line ", records.display())), "{}", errors[0]);
}

// ---- figures.yaml (the Figure list) -------------------------------------------------------

const FIGURES_FILE: &str = "papers/2099_Testauthor_synthetic_paper/figures.yaml";

const FIG_RECORDS: &str = "schema_version: 2
records:
  - id: Testauthor_2099#gvalue-1
    type: gvalue
    page: 2
    figure: {name: \"Fig. 1\", file: \"fig-1.json\"}
    species: OH
    g: {value: 2.7183, unit: u}
    dose: {value: 4.2341567, unit: Gy}
";

const FIG_LIST: &str = "schema_version: 1
screened: 2026-12-10
figures:
  - id: \"img-0.jpeg\"
    page: 2
    name: \"Fig. 1\"
    kind: line
    panels: [\"a\"]
    hint: gvalue
    digitised:
      - panel: \"a\"
        export: \"fig-1.json\"
        overlay: \"fig-1.overlay.png\"
        figure_json: \"fig-1.figure.json\"
        image: \"fig-1.png\"
        method: auto
        by: \"claude\"
        tool: \"digiplot 1.0.0\"
        date: 2026-12-10
        x: {quantity: \"dose\", unit: \"Gy\"}
        y: {quantity: \"g\", unit: \"u\"}
        records: [\"Testauthor_2099#gvalue-1\"]
";

/// The fixture paper with a Figure list, its image, its digitised files and a matching record.
fn figures_base(name: &str) -> Base {
    let base = Base::new(name);
    std::fs::create_dir(base.paper("digitised")).unwrap();
    std::fs::copy(fixture().join("wpd").join("fig-1.json"), base.paper("digitised").join("fig-1.json")).unwrap();
    for f in ["fig-1.overlay.png", "fig-1.figure.json", "fig-1.png"] {
        std::fs::write(base.paper("digitised").join(f), b"x").unwrap();
    }
    std::fs::write(base.paper("assets").join("img-0.jpeg"), b"x").unwrap();
    put_records(&base, FIG_RECORDS);
    base.write(FIGURES_FILE, FIG_LIST);
    base.build_db(); // the db has a figures table, so build it after the list
    base
}

fn figures_errors(base: &Base) -> Vec<String> {
    base.of_kind(&["figures"])
}

// scenario: figure-digitisation/Good list passes
#[test]
fn figures_check_accepts_a_good_list() {
    let base = figures_base("figures-good");
    assert_eq!(base.messages(), Vec::<String>::new());
}

// scenario: figure-digitisation/Legacy records and empty lists are valid
#[test]
fn figures_check_ignores_a_paper_without_a_list_and_a_legacy_digitised_record() {
    // the digitised record has no `digitised` block anywhere: the Gao_2020 `fig-35` case
    let base = figures_base("figures-legacy");
    base.remove(FIGURES_FILE);
    base.build_db();
    assert_eq!(base.messages(), Vec::<String>::new());
    // an empty list is valid too
    base.write(FIGURES_FILE, "schema_version: 1\nfigures: []\n");
    assert_eq!(base.messages(), Vec::<String>::new());
}

// scenario: base-check/Figures error names file and line
#[test]
fn figures_check_reports_a_schema_error_with_path_and_line() {
    let base = figures_base("figures-schema");
    base.edit(FIGURES_FILE, "kind: line", "kind: pie");
    let errors = figures_errors(&base);
    let path = resolved_root(&base.root).join("papers").join(FOLDER).join("figures.yaml");
    assert!(errors.len() == 1 && errors[0].starts_with(&format!("{}: line 7: bad kind", path.display())), "{errors:?}");
    base.write(FIGURES_FILE, &FIG_LIST.replace("\"a\"]", "\"b\"]"));
    assert!(has(&figures_errors(&base), &["panel 'a' is not in the figure's panels"]));
    base.write(FIGURES_FILE, &FIG_LIST.replace("    kind: line\n", "    kind: line\n    extra: 1\n"));
    assert!(has(&figures_errors(&base), &["unknown key 'extra'"]));
    base.edit(FIGURES_FILE, "    extra: 1\n", "");
    base.edit(
        FIGURES_FILE,
        "  - id: \"img-0.jpeg\"",
        "  - id: \"img-0.jpeg\"\n    page: 1\n    name: \"x\"\n    kind: bar\n    hint: none\n  - id: \"img-0.jpeg\"",
    );
    assert!(has(&figures_errors(&base), &["duplicate id 'img-0.jpeg'"]));
}

// scenario: figure-digitisation/Image, page and files are required
#[test]
fn figures_check_requires_the_image_the_page_and_the_digitised_files() {
    let base = figures_base("figures-files");
    base.remove(&format!("{PAPER}/assets/img-0.jpeg"));
    assert!(has(&figures_errors(&base), &["figure img-0.jpeg: missing image assets/img-0.jpeg"]));
    std::fs::write(base.paper("assets").join("img-0.jpeg"), b"x").unwrap();
    base.edit(FIGURES_FILE, "page: 2\n    name", "page: 9\n    name");
    assert!(has(&figures_errors(&base), &["page 9 has no '<!-- page 9 -->' marker in the .lite.md"]));
    base.edit(FIGURES_FILE, "page: 9\n    name", "source: si\n    page: 3\n    name");
    assert!(has(&figures_errors(&base), &["page 3 has no '<!-- page 3 -->' marker in the SI text"]));
    base.edit(FIGURES_FILE, "source: si\n    page: 3", "page: 2");
    for f in ["fig-1.overlay.png", "fig-1.figure.json", "fig-1.png"] {
        base.remove(&format!("{PAPER}/digitised/{f}"));
        assert!(has(&figures_errors(&base), &[&format!("missing file digitised/{f}")]));
        std::fs::write(base.paper("digitised").join(f), b"x").unwrap();
    }
    assert_eq!(base.messages(), Vec::<String>::new());
}

#[test]
fn figures_check_matches_the_listed_records_with_the_export() {
    let base = figures_base("figures-records");
    base.edit(FIGURES_FILE, "gvalue-1\"]", "gvalue-2\"]");
    assert!(has(&figures_errors(&base), &["record Testauthor_2099#gvalue-2 of fig-1.json is not in records.yaml"]));
    base.edit(FIGURES_FILE, "gvalue-2\"]", "gvalue-1\"]");
    base.edit(FIGURES_FILE, "export: \"fig-1.json\"", "export: \"fig-2.json\"");
    std::fs::copy(base.paper("digitised").join("fig-1.json"), base.paper("digitised").join("fig-2.json")).unwrap();
    assert!(has(
        &figures_errors(&base),
        &["record Testauthor_2099#gvalue-1 has figure file fig-1.json, not the export fig-2.json"]
    ));
    base.remove(&format!("{PAPER}/records.yaml"));
    assert!(has(&figures_errors(&base), &["is not in records.yaml"]));
}

// ---- test_synthesis.py ------------------------------------------------------------------

const SYNTH_RECORDS: &str = "schema_version: 2
records:
  - id: Testauthor_2099#finding-1
    type: finding
    page: 1
    statement: \"A verified statement.\"
    verified: {date: 2026-11-24, page: 1}
  - id: Testauthor_2099#finding-2
    type: finding
    page: 2
    statement: \"An unverified statement.\"
";

fn synthesis_base(name: &str) -> Base {
    let base = Base::new(&format!("synthesis-{name}"));
    put_records(&base, SYNTH_RECORDS);
    std::fs::create_dir(base.path("synthesis")).unwrap();
    base
}

fn page(body: &str) -> String {
    format!("---\ntag: flash\nquestion: \"A test question\"\n---\n\n{body}\n")
}

fn write_page(base: &Base, body: &str) {
    base.write("synthesis/flash_test-question.md", &page(body));
}

/// The synthesis and records errors (the fixture has a records.yaml but no records.sql/sqlite here).
fn synthesis_messages(base: &Base) -> Vec<String> {
    base.of_kind(&["synthesis", "records"])
}

// scenario: base-check/Valid citations pass
// scenario: base-check/Citations in code are ignored
#[test]
fn synthesis_valid_citations() {
    let base = synthesis_base("valid");
    for body in [
        format!("Claim [@{KEY}#finding-1]."),
        format!("Claim [@{KEY}#finding-2, unverified]."),
        format!("Claim [@{KEY}, PDF p. 2, §Results]."),
        format!("Claim [@{KEY}, card, §Key findings]."),
        format!("Claim [@{KEY}, card]."),
        "Examples in code are ignored: `[@Nobody_1999#rate-1]`.\n\n```\n[@Nobody_1999]\n```".to_string(),
    ] {
        write_page(&base, &body);
        assert_eq!(synthesis_messages(&base), Vec::<String>::new(), "{body}");
    }
}

#[test]
fn synthesis_no_dir_is_valid() {
    let base = synthesis_base("no-dir");
    base.remove("synthesis");
    assert_eq!(synthesis_messages(&base), Vec::<String>::new());
}

#[test]
fn synthesis_readme_ignored() {
    let base = synthesis_base("readme");
    base.write("synthesis/README.md", "[@Nobody_1999#rate-1]");
    assert_eq!(synthesis_messages(&base), Vec::<String>::new());
}

// scenario: base-check/Bad citations are reported
// scenario: base-check/Verified state is marked
#[test]
fn synthesis_bad_citations() {
    let base = synthesis_base("bad");
    for (body, want) in [
        (format!("[@{KEY}#finding-9]"), "does not exist"),
        (format!("[@{KEY}#finding-2]"), "unverified"),
        (format!("[@{KEY}#finding-1, unverified]"), "record is verified"),
        (format!("[@{KEY}#finding-2, probably]"), "unverified"),
        ("[@Nobody_1999#finding-1]".to_string(), "no paper with card key"),
        (format!("[@{KEY}]"), "say where"),
        (format!("[@{KEY}, PDF p. 7]"), "no '<!-- page 7 -->' marker"),
        (format!("[@{KEY}, somewhere]"), "bad location"),
        (format!("[@{KEY}#finding-1"), "malformed"),
        ("[@]".to_string(), "malformed"),
    ] {
        write_page(&base, &format!("Claim {body}."));
        let errors = synthesis_messages(&base);
        assert!(errors.len() == 1 && errors[0].contains(want), "{body}: {errors:?}");
    }
}

#[test]
fn synthesis_record_in_paper_without_records() {
    let base = synthesis_base("no-records");
    base.remove(&format!("{PAPER}/records.yaml"));
    write_page(&base, &format!("[@{KEY}#finding-1]"));
    assert!(has(&synthesis_messages(&base), &["does not exist"]));
}

// scenario: base-check/Page name must give tag and question
#[test]
fn synthesis_bad_name() {
    let base = synthesis_base("bad-name");
    base.write("synthesis/oxygen.md", &page("text"));
    assert!(has(&synthesis_messages(&base), &["bad name"]));
    base.write("synthesis/pfas_Bad_Slug.md", &page("text"));
    assert!(has(&synthesis_messages(&base), &["pfas_Bad_Slug.md: bad name"]));
    base.write("synthesis/UHDR_old-topic.md", &page("text"));
    assert!(has(&synthesis_messages(&base), &["UHDR_old-topic.md: bad name"]));
}

// scenario: base-check/Page name must give tag and question
#[test]
fn synthesis_prefix_must_be_a_tag() {
    let base = synthesis_base("prefix");
    base.write("synthesis/nope_a-question.md", &page("text"));
    assert!(has(&synthesis_messages(&base), &["prefix 'nope' is not a tag"]));
    base.write("synthesis/geant4-dna_a-question.md", &page("text"));
    assert!(!has(&synthesis_messages(&base), &["geant4-dna_a-question.md: name prefix"]));
}

// scenario: base-check/Frontmatter is required
#[test]
fn synthesis_frontmatter_errors() {
    let base = synthesis_base("frontmatter");
    let name = "synthesis/flash_test-question.md";
    base.write(name, "no frontmatter");
    assert!(has(&synthesis_messages(&base), &["no frontmatter"]));
    base.write(name, "---\ntag: flash\n---\ntext\n");
    assert!(has(&synthesis_messages(&base), &["missing frontmatter field 'question'"]));
    base.write(name, "---\ntag: pfas\nquestion: q\n---\ntext\n");
    assert!(has(&synthesis_messages(&base), &["does not match the file name prefix"]));
    base.write(name, "---\ntopic: flash\nquestion: q\n---\ntext\n");
    let errors = synthesis_messages(&base);
    assert!(
        has(&errors, &["obsolete field 'topic'"]) && has(&errors, &["missing frontmatter field 'tag'"]),
        "{errors:?}"
    );
}

// scenario: base-check/Supplement citations are checked
#[test]
fn synthesis_valid_si_citations() {
    let base = synthesis_base("si-valid");
    for body in [format!("Claim [@{KEY}, SI p. 2]."), format!("Claim [@{KEY}, SI p. 1, §Table S1].")] {
        write_page(&base, &body);
        assert_eq!(synthesis_messages(&base), Vec::<String>::new(), "{body}");
    }
}

// scenario: base-check/Supplement citations are checked
#[test]
fn synthesis_bad_si_citations() {
    let base = synthesis_base("si-bad");
    for (body, want) in [
        (format!("[@{KEY}, SI p. 9]"), "the .si.lite.md has no '<!-- page 9 -->' marker"),
        (format!("[@{KEY}, SI 2]"), "bad location"),
    ] {
        write_page(&base, &format!("Claim {body}."));
        let errors = synthesis_messages(&base);
        assert!(errors.len() == 1 && errors[0].contains(want), "{body}: {errors:?}");
    }
}

// scenario: base-check/Supplement citations are checked
#[test]
fn synthesis_si_citation_in_a_paper_without_si_text() {
    let base = synthesis_base("si-none");
    base.remove(&format!("{PAPER}/{SI}"));
    write_page(&base, &format!("Claim [@{KEY}, SI p. 1]."));
    assert!(has(&synthesis_messages(&base), &["has no SI text"]));
}

// ---- test_build.py: INDEX.md and library.bib ---------------------------------------------

#[test]
fn generated_rebuild_is_stable_and_checks() {
    let base = Base::new("generated-stable");
    base.write("library.bib", "@article{Testauthor_2099, volume={7}, title={x}}\n");
    for kind in ["index", "bib"] {
        assert_eq!(base.run(&["build", kind]).0, 0);
    }
    let first = std::fs::read(base.path("library.bib")).unwrap();
    for kind in ["index", "bib"] {
        assert_eq!(base.run(&["build", kind]).0, 0);
    }
    assert_eq!(std::fs::read(base.path("library.bib")).unwrap(), first);
    assert!(base.messages().is_empty(), "{:?}", base.messages());
}

// scenario: generated-files/Hand edit is reported
// scenario: generated-files/Missing file is reported
#[test]
fn generated_file_stale_or_missing() {
    for name in ["INDEX.md", "library.bib"] {
        let base = Base::new(&format!("generated-{name}"));
        let text = base.read(name);
        base.write(name, &format!("{text}\nhand edit\n"));
        let errors = base.errors();
        assert!(
            errors
                .iter()
                .any(|e| e.message.contains(name) && e.message.contains("fresh build") && e.kind == "generated"),
            "{errors:?}"
        );
        base.remove(name);
        assert!(has(&base.messages(), &[name, "missing"]));
    }
}

// scenario: generated-files/Card changed without a rebuild is reported
#[test]
fn generated_card_changed_without_rebuild() {
    let base = Base::new("generated-card");
    base.edit_card("[flash, radiolysis, review]", "[flash]");
    assert!(has(&base.messages(), &["INDEX.md"]));
}

// ---- test_records.py and test_migrate.py: the records check ------------------------------

const VALID_RECORDS: &str = r#"# a comment
schema_version: 2
records:
  - id: Testauthor_2099#rate-1
    type: rate
    page: 2
    reaction: "e-aq + O2 -> O2.-"
    k: {value: 1.9e10, unit: "M-1 s-1"}
    o2: {value: 21, unit: "%"}   # trailing comment
    ph: {value: 7, unit: pH}
    verified: {date: 2026-11-24, page: 2}
    note: 'it''s "measured"'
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
    pulse_length: {value: 1, unit: "µs"}
    frequency: {value: 100, unit: Hz}
    dose_rate: {value: 1e6, unit: Gy/s}
  - id: Testauthor_2099#finding-1
    type: finding
    page: 2
    statement: "Oxygen is depleted within the pulse."
"#;

#[test]
fn records_check_ignores_a_paper_without_records() {
    let base = Base::new("records-none");
    assert!(!base.paper("records.yaml").exists());
    assert!(base.messages().is_empty());
}

#[test]
fn records_check_accepts_valid_records() {
    let base = Base::new("records-valid");
    put_records(&base, VALID_RECORDS);
    base.build_db(); // the check also wants the generated records.sql / records.sqlite
    assert!(base.messages().is_empty(), "{:?}", base.messages());
}

// scenario: base-check/Records error names file and line
#[test]
fn records_check_reports_parse_error_with_path_and_line() {
    let base = Base::new("records-parse");
    put_records(&base, "schema_version: 2\nrecords:\n  - id: x\n    k: {value 1}\n");
    let errors: Vec<Failure> = base.errors().into_iter().filter(|f| f.kind == "records").collect();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].paper.as_deref(), Some(FOLDER));
    assert!(errors[0].message.contains("records.yaml: line 4: k:"), "{}", errors[0].message);
}

#[test]
fn records_check_reports_wrong_version() {
    let base = Base::new("records-version");
    put_records(&base, "schema_version: 1\nrecords: []\n");
    assert!(has(&record_errors(&base), &["unsupported schema_version 1", "merlit build migrate"]));
}

#[test]
fn records_check_rejects_a_schema_version_other_than_current() {
    let base = Base::new("records-versions");
    for version in [0, 1, 3] {
        put_records(&base, &format!("schema_version: {version}\nrecords: []\n"));
        assert!(has(&record_errors(&base), &["unsupported schema_version"]), "{version}");
    }
}

// scenario: records/Id names card key and type
#[test]
fn records_check_matches_ids_against_the_card_key() {
    let base = Base::new("records-key");
    put_records(&base, &VALID_RECORDS.replace("Testauthor_2099#rate-1", "Someone_2000#rate-1"));
    assert!(has(&record_errors(&base), &["does not start with the card key 'Testauthor_2099'"]));
}

#[test]
fn records_check_reports_duplicate_ids() {
    let base = Base::new("records-duplicate");
    put_records(&base, &VALID_RECORDS.replace("gvalue-1", "rate-1").replace("type: gvalue", "type: rate"));
    assert!(has(&record_errors(&base), &["duplicate id"]));
}

// scenario: records/Page has a marker
#[test]
fn records_check_requires_the_page_among_the_lite_markers() {
    let base = Base::new("records-page");
    put_records(&base, &VALID_RECORDS.replace("page: 1\n    species", "page: 7\n    species"));
    let errors = record_errors(&base);
    assert!(errors.len() == 1 && errors[0].contains("page 7 has no '<!-- page 7 -->' marker"), "{errors:?}");
}

#[test]
fn records_check_requires_the_verified_page_among_the_markers() {
    let base = Base::new("records-verified-page");
    put_records(
        &base,
        &VALID_RECORDS.replace("verified: {date: 2026-11-24, page: 2}", "verified: {date: 2026-11-24, page: 8}"),
    );
    assert!(has(&record_errors(&base), &["verified page 8 has no"]));
}

#[test]
fn records_check_paper_filter_keeps_record_errors() {
    let base = Base::new("records-filter");
    put_records(&base, "records: []\n");
    let errors: Vec<String> =
        base.errors().into_iter().filter(|f| f.paper.as_deref() == Some(FOLDER)).map(|f| f.message).collect();
    assert!(has(&errors, &["missing 'schema_version'"]), "{errors:?}");
    let (code, out) = base.run(&["check", "--paper", FOLDER]);
    assert!(code == 1 && out.contains("missing 'schema_version'"), "{out}");
}

// ---- test_records_db.py: records.sql and records.sqlite ------------------------------------

const DB_TEXT: &str = "\
schema_version: 2
records:
  - id: Testauthor_2099#rate-1
    type: rate
    page: 2
    reaction: \"e-aq + O2 -> O2.-\"
    k: {value: 1.9e10, unit: \"M-1 s-1\"}
    o2: {value: 21, unit: \"%\"}
    ph: {value: 7, unit: pH}
    verified: {date: 2026-11-24, page: 2}
    note: 'it''s \"measured\"'
  - id: Testauthor_2099#rate-10
    type: rate
    page: 1
    reaction: \"A + B -> C\"
    k: {value: 2, unit: \"M-1 s-1\"}
  - id: Testauthor_2099#rate-2
    type: rate
    page: 1
    reaction: \"A -> B\"
    k: {value: 3.5, unit: s-1}
  - id: Testauthor_2099#beam-1
    type: beam
    page: 2
    particle: electron
    energy: {value: 6, unit: MeV}
";

/// A copy whose records.yaml is [`DB_TEXT`] and whose records files are freshly built.
fn fresh(name: &str) -> Base {
    let base = Base::new(&format!("db-{name}"));
    put_records(&base, DB_TEXT);
    base.build_db();
    base
}

/// check.py `records_db_errors`: the failures about records.sql and records.sqlite.
fn db_errors(base: &Base) -> Vec<String> {
    base.errors()
        .into_iter()
        .filter(|f| f.kind == "generated" && f.message.contains("records.sql"))
        .map(|f| f.message)
        .collect()
}

#[test]
fn db_check_passes_when_the_files_are_fresh() {
    let base = fresh("fresh");
    assert!(base.messages().is_empty(), "{:?}", base.messages());
}

#[test]
fn db_check_needs_nothing_without_records_or_files() {
    let base = Base::new("db-nothing");
    assert_eq!(db_errors(&base), Vec::<String>::new());
}

// scenario: generated-files/Missing records database is reported
#[test]
fn db_check_fails_when_the_files_are_missing() {
    let base = Base::new("db-missing");
    put_records(&base, DB_TEXT);
    let errors = db_errors(&base);
    assert!(has(&errors, &["records.sql: missing"]) && has(&errors, &["records.sqlite: missing"]), "{errors:?}");
    assert!(errors.iter().all(|e| e.contains("merlit build db")), "{errors:?}");
}

#[test]
fn db_check_fails_when_records_sql_differs() {
    let base = fresh("sql-differs");
    let sql = base.read("records.sql").replace("'electron'", "'proton'");
    base.write("records.sql", &sql);
    let errors = db_errors(&base);
    assert!(errors.len() == 1 && errors[0].contains("records.sql: differs from a fresh dump"), "{errors:?}");
}

// scenario: generated-files/Stale records database is reported
#[test]
fn db_check_fails_when_a_record_changed_after_the_build() {
    let base = fresh("record-changed");
    put_records(&base, &DB_TEXT.replace("value: 3.5", "value: 3.6"));
    let errors = db_errors(&base);
    assert!(
        errors.len() == 2
            && errors[0].contains("records.sql: differs")
            && errors[1].contains("records.sqlite: content differs"),
        "{errors:?}"
    );
}

#[test]
fn db_check_fails_when_a_records_yaml_is_removed() {
    let base = fresh("yaml-removed");
    base.remove(&format!("{PAPER}/records.yaml"));
    assert!(has(&db_errors(&base), &["records.sql: differs"]));
}

#[test]
fn db_check_fails_when_the_sqlite_content_differs() {
    let base = fresh("sqlite-differs");
    let conn = rusqlite::Connection::open(base.path("records.sqlite")).unwrap();
    conn.execute("UPDATE records SET page = 1 WHERE id = 'Testauthor_2099#rate-1'", []).unwrap();
    drop(conn);
    let errors = db_errors(&base);
    assert!(errors.len() == 1 && errors[0].contains("records.sqlite: content differs"), "{errors:?}");
}

#[test]
fn db_check_fails_when_the_sqlite_is_not_a_database() {
    let base = fresh("sqlite-garbage");
    std::fs::write(base.path("records.sqlite"), "not a database".repeat(100)).unwrap();
    let errors = db_errors(&base);
    assert!(errors.len() == 1 && errors[0].contains("records.sqlite: not a readable records database"), "{errors:?}");
}

#[test]
fn db_the_sqlite_header_is_not_compared() {
    // the file change counter and version fields differ between SQLite versions; the content does not
    let base = fresh("sqlite-header");
    let mut data = std::fs::read(base.path("records.sqlite")).unwrap();
    data[24..28].copy_from_slice(&7u32.to_be_bytes()); // file change counter
    data[92..96].copy_from_slice(&7u32.to_be_bytes()); // version-valid-for
    data[96..100].copy_from_slice(&7u32.to_be_bytes()); // SQLite version number
    std::fs::write(base.path("records.sqlite"), data).unwrap();
    assert_eq!(db_errors(&base), Vec::<String>::new());
}

#[test]
fn db_invalid_records_are_reported_once_not_as_a_stale_db() {
    let base = fresh("invalid-records");
    put_records(&base, "schema_version: 2\nrecords:\n  - id: x\n    k: {value 1}\n");
    assert_eq!(db_errors(&base), Vec::<String>::new());
    assert!(base.errors().iter().any(|e| e.kind == "records"));
}

#[test]
fn db_errors_are_not_about_a_paper() {
    let base = Base::new("db-no-paper");
    put_records(&base, DB_TEXT);
    let errors: Vec<Failure> = base.errors().into_iter().filter(|f| f.message.contains("records.sql")).collect();
    assert!(!errors.is_empty() && errors.iter().all(|e| e.paper.is_none() && e.kind == "generated"), "{errors:?}");
}

#[test]
fn db_check_fails_when_authors_toml_changed_after_the_build() {
    let base = fresh("authors-toml");
    assert_eq!(db_errors(&base), Vec::<String>::new());
    base.write("authors.toml", "[\"Testauthor A.\"]\nemail = \"a@example.org\"\n");
    assert_ne!(db_errors(&base), Vec::<String>::new());
    base.build_db();
    assert_eq!(db_errors(&base), Vec::<String>::new());
}

#[test]
fn db_check_fails_when_the_authors_tables_are_stale() {
    let base = fresh("authors-tables");
    assert_eq!(db_errors(&base), Vec::<String>::new());
    base.edit_card("Example B.", "Newcomer N.");
    assert_ne!(db_errors(&base), Vec::<String>::new());
    base.build_db();
    assert_eq!(db_errors(&base), Vec::<String>::new());
}

// ---- test_authors.py: authors.toml --------------------------------------------------------

fn authors_of(base: &Base) -> (Vec<Failure>, Vec<String>) {
    let root = resolved_root(&base.root);
    merlit_core::check::authors_problems(&DiskSource::new(&root), &paths_of(&root))
}

// scenario: authors/Missing file means no details
#[test]
fn authors_load_of_a_missing_file_is_empty() {
    let base = Base::new("authors-missing");
    assert!(!base.path("authors.toml").exists());
    let root = resolved_root(&base.root);
    assert!(load_authors(&DiskSource::new(&root), &paths_of(&root)).unwrap().is_empty());
}

#[test]
fn authors_check_passes_with_a_good_file() {
    let base = Base::new("authors-good");
    base.write("authors.toml", &format!("[\"Testauthor A.\"]\norcid = \"{GOOD_ORCID}\"\norcid_source = \"manual\"\n"));
    assert!(!has(&base.messages(), &["authors.toml"]));
    let (errors, warnings) = authors_of(&base);
    assert!(errors.is_empty() && warnings.is_empty(), "{errors:?} {warnings:?}");
}

// scenario: base-check/Bad author list is an error
#[test]
fn authors_check_fails_on_a_bad_orcid() {
    let base = Base::new("authors-bad-orcid");
    base.write("authors.toml", &format!("[\"Testauthor A.\"]\norcid = \"{BAD_ORCID}\"\n"));
    assert!(has(&base.messages(), &["authors.toml", "checksum"]));
}

// scenario: base-check/Bad author list is an error
#[test]
fn authors_check_fails_on_malformed_toml() {
    let base = Base::new("authors-malformed");
    base.write("authors.toml", "[\"Testauthor A.\"\n");
    assert!(has(&base.messages(), &["authors.toml", "not valid TOML"]));
}

// scenario: base-check/Unlisted author is a warning
#[test]
fn authors_check_warns_about_an_orphan_without_failing() {
    let base = Base::new("authors-orphan");
    base.write("authors.toml", &format!("[\"Nobody N.\"]\norcid = \"{GOOD_ORCID}\"\n"));
    assert!(!has(&base.messages(), &["authors.toml"]));
    let (_, warnings) = authors_of(&base);
    assert!(warnings.len() == 1 && warnings[0].contains("Nobody N."), "{warnings:?}");
}

// scenario: base-check/Unlisted author is a warning
#[test]
fn authors_check_main_prints_the_warning_and_still_passes() {
    let base = Base::new("authors-warning");
    base.write("authors.toml", &format!("[\"Nobody N.\"]\norcid = \"{GOOD_ORCID}\"\n"));
    let (code, out) = base.run(&["check"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("WARNING") && out.contains("Nobody N.") && out.contains("OK:"), "{out}");
    // a filtered run prints no warning
    let (code, out) = base.run(&["check", "--paper", FOLDER]);
    assert!(code == 0 && !out.contains("WARNING"), "{out}");
}

// ---- test_lite.py: page markers -------------------------------------------------------------

/// The errors with the paper's text set to `text` (its corrections.yaml removed: these cases are
/// about markers only).
fn check_with(base: &Base, text: &str) -> Vec<String> {
    let _ = std::fs::remove_file(base.paper("corrections.yaml"));
    std::fs::write(base.paper(LITE), text).unwrap();
    base.messages()
}

#[test]
fn markers_fixture_accepted() {
    let base = Base::new("markers-fixture");
    assert!(base.messages().is_empty());
}

// scenario: base-check/Missing markers are reported
#[test]
fn markers_required() {
    let base = Base::new("markers-required");
    assert!(has(&check_with(&base, "# Synthetic paper\n\nBody.\n"), &["no page markers"]));
}

// scenario: base-check/Markers must increase
#[test]
fn markers_strictly_increasing() {
    let base = Base::new("markers-increasing");
    for pages in [&[2, 2][..], &[3, 2], &[1, 5, 4]] {
        let text: String = pages.iter().map(|n| format!("<!-- page {n} -->\n\ntext\n\n")).collect();
        assert!(has(&check_with(&base, &text), &["strictly increasing"]), "{pages:?}");
    }
}

// scenario: base-check/Gaps are allowed
// scenario: base-check/Malformed marker is rejected
#[test]
fn markers_gaps_allowed_malformed_rejected() {
    let base = Base::new("markers-gaps");
    assert_eq!(check_with(&base, "<!-- page 1 -->\n\na\n\n<!-- page 9 -->\n\nb\n"), Vec::<String>::new());
    assert!(has(&check_with(&base, "<!-- page one -->\n\na\n"), &["malformed"]));
    assert!(has(&check_with(&base, "<!-- page 0 -->\n\na\n"), &["PDF page indexes start at 1"]));
}

// scenario: base-check/Supplement markers are checked
#[test]
fn markers_of_the_si_are_validated() {
    let base = Base::new("markers-si");
    assert!(base.messages().is_empty());
    std::fs::write(base.paper(SI), "# Supplementary\n\nno markers\n").unwrap();
    assert!(has(&base.messages(), &["no page markers", ".si.lite.md"]));
    std::fs::write(base.paper(SI), "<!-- page 2 -->\n\na\n\n<!-- page 2 -->\n\nb\n").unwrap();
    assert!(has(&base.messages(), &["strictly increasing", ".si.lite.md"]));
}

// scenario: base-check/Supplement is named after the folder
#[test]
fn si_named_after_the_folder() {
    let base = Base::new("si-name");
    std::fs::rename(base.paper(SI), base.paper("other.si.lite.md")).unwrap();
    assert!(has(&base.messages(), &["must be named", "other.si.lite.md"]));
}

// ---- test_corrections.py: the call -----------------------------------------------------------

// scenario: base-check/Unreadable corrections are one failure
#[test]
fn a_corrections_file_that_does_not_read_is_one_failure() {
    let base = Base::new("corrections-unreadable");
    std::fs::write(base.paper("corrections.yaml"), b"- wrong: \"\xff\"\n").unwrap();
    let errors: Vec<Failure> = base.errors().into_iter().filter(|f| f.paper.as_deref() == Some(FOLDER)).collect();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].kind, "correction");
    assert!(
        errors[0].message.contains("corrections not checked") && errors[0].message.contains("not UTF-8"),
        "{}",
        errors[0].message
    );
}

#[test]
fn a_paper_without_corrections_is_not_checked() {
    let base = Base::new("corrections-none");
    base.remove(&format!("{PAPER}/corrections.yaml"));
    base.remove(&format!("{PAPER}/assets/ocr.json"));
    assert!(base.messages().is_empty(), "{:?}", base.messages());
}

// ---- the JSON output ------------------------------------------------------------------------

/// `--json` gives the papers, the errors with their paper and kind, and the warnings, with the
/// text output's exit codes; `--paper` and `--added-since` filter it as they filter the text.
// scenario: base-check/Json carries paper and kind
#[test]
fn json_output_carries_paper_and_kind() {
    let base = Base::new("json");
    let (code, out) = base.run(&["check", "--json"]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&out).unwrap(),
        serde_json::json!({"papers": 1, "errors": [], "warnings": []})
    );
    base.edit_card("doi: 10.0000/fixture.2099.001\n", "");
    base.edit_card("[flash, radiolysis, review]", "[flash]"); // INDEX.md goes stale: an error about no paper
    base.write("authors.toml", &format!("[\"Nobody N.\"]\norcid = \"{GOOD_ORCID}\"\n"));
    let (code, out) = base.run(&["check", "--json"]);
    assert_eq!(code, 1);
    let got: serde_json::Value = serde_json::from_str(&out).unwrap();
    let errors = got["errors"].as_array().unwrap();
    assert!(
        errors.iter().any(|e| e["kind"] == "card-field"
            && e["paper"] == FOLDER
            && e["message"].as_str().unwrap().contains("missing field 'doi'")),
        "{out}"
    );
    assert!(errors.iter().any(|e| e["kind"] == "generated" && e["paper"].is_null()), "{out}");
    assert_eq!(got["warnings"].as_array().unwrap().len(), 1);
    let (code, out) = base.run(&["check", "--json", "--paper", FOLDER]);
    let got: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(code == 1 && got["papers"] == 1 && got["warnings"] == serde_json::json!([]), "{out}");
    assert!(got["errors"].as_array().unwrap().iter().all(|e| e["paper"] == FOLDER), "{out}");
}

// ---- collections.toml ---------------------------------------------------------------------

// scenario: base-check/Invalid collections file is an error
#[test]
fn collections_check_fails_on_an_invalid_file_and_passes_without_one() {
    let base = Base::new("collections-invalid");
    assert!(!base.path("collections.toml").exists());
    assert_eq!(base.run(&["check"]).0, 0);
    base.write("collections.toml", "[[collections]]\nid = \"a\"\nname = \"To read\"\nparent = \"b\"\npapers = []\n");
    let (code, out) = base.run(&["check"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("ERROR ") && out.contains("collections.toml: collection 'To read': its parent 'b' does not exist"),
        "{out}"
    );
}

// scenario: base-check/Missing paper is a warning
#[test]
fn collections_check_warns_about_a_missing_paper_and_still_passes() {
    let base = Base::new("collections-missing-paper");
    base.write(
        "collections.toml",
        &format!("[[collections]]\nid = \"a\"\nname = \"To read\"\npapers = [\"{FOLDER}\", \"1999_Gone\"]\n"),
    );
    let (code, out) = base.run(&["check"]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("WARNING ") && out.contains("collections.toml: collection 'To read': no paper folder '1999_Gone'"),
        "{out}"
    );
    assert!(!out.contains(&format!("no paper folder '{FOLDER}'")), "{out}");
}

// ---- references.bib -----------------------------------------------------------------------

// scenario: base-check/Invalid references file is an error
#[test]
fn references_check_fails_on_an_invalid_file_and_passes_without_one() {
    let base = Base::new("references-invalid");
    assert!(!base.path("references.bib").exists());
    assert_eq!(base.run(&["check"]).0, 0);
    base.write("references.bib", "@misc{Roe_2019, title={Z}}\n@misc{Roe_2019, title={Y}}\n");
    let (code, out) = base.run(&["check"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("references.bib: line 2: the key 'Roe_2019' is used twice (first at line 1)"), "{out}");
    base.write("references.bib", "@misc{Testauthor_2099, title={X}}\n");
    let (code, out) = base.run(&["check"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("references.bib: the key 'Testauthor_2099' is also the key of the card in"), "{out}");
}

// scenario: base-check/Reference that became a paper is a warning
#[test]
fn references_check_warns_about_a_reference_that_became_a_paper_and_still_passes() {
    let base = Base::new("references-paper");
    base.write("references.bib", "@article{Roe_2019, title={Z}, doi={10.0000/FIXTURE.2099.001}}\n");
    let (code, out) = base.run(&["check"]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("WARNING ")
            && out.contains("references.bib: 'Roe_2019' has the DOI of the paper 'Testauthor_2099'"),
        "{out}"
    );
}
