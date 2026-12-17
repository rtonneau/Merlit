//! `merlit build lite` and the corrections part of `merlit check` on temp copies of
//! tests/fixture, ported from the rebuild, command and corrections-check cases of tests/test_lite.py
//! and tests/test_corrections.py (build.py `lite` and check.py are gone). A Python
//! `rebuild_lite(root, FOLDER, ...)` call is [`rebuild`] here (the library function the command runs
//! per text), `build.main(["lite", ...])` is the command, and the corrections part of
//! `check.check(root)` is the core's `correction_errors` (what `merlit check` runs per paper).
//!
//! Python test (at the ticket base) → Rust test here:
//! - test_lite.py test_fixture_lite_equals_a_rebuild_from_its_ocr_json → `fixture_lite_equals_a_rebuild_from_its_ocr_json`
//! - test_rebuild_inserts_markers_into_a_marker_free_text → `rebuild_inserts_markers_into_a_marker_free_text`
//! - test_rebuild_refuses_to_change_other_text → `rebuild_refuses_to_change_other_text`
//! - test_rebuild_falls_back_to_the_store_copy → `rebuild_without_the_ocr_response_is_skipped` (the store copy is retired)
//! - test_lite_command_all → `lite_command_all`
//! - test_fixture_si_lite_equals_a_rebuild_from_its_ocr_si_json → `fixture_si_lite_equals_a_rebuild_from_its_ocr_si_json`
//! - test_si_rebuild_inserts_markers_and_applies_its_correction → `si_rebuild_inserts_markers_and_applies_its_correction`
//! - test_si_rebuild_refuses_to_change_other_text → `si_rebuild_refuses_to_change_other_text`
//! - test_si_text_is_created_from_the_ocr_response → `si_text_is_created_from_the_ocr_response`
//! - test_si_falls_back_to_the_store_copy → `si_without_its_ocr_response_is_skipped` (the store copy is retired)
//! - test_lite_command_rebuilds_the_si_on_its_own_line → `lite_command_rebuilds_the_si_on_its_own_line`
//! - test_a_paper_without_si_is_built_as_before → `a_paper_without_si_is_built_as_before`
//! - test_corrections.py test_fixture_carries_a_correction_and_a_known_issue → `fixture_carries_a_correction_and_a_known_issue`
//! - test_rebuild_applies_the_correction_and_leaves_ocr_json_alone → `rebuild_applies_the_correction_and_leaves_ocr_json_alone`
//! - test_rebuild_is_idempotent → `rebuild_is_idempotent`
//! - test_applied_corrections_are_not_a_difference_but_hand_edits_are → `applied_corrections_are_not_a_difference_but_hand_edits_are`
//! - test_a_correction_added_later_is_applied → `a_correction_added_later_is_applied`
//! - test_unmatched_correction_blocks_the_rebuild → `unmatched_correction_blocks_the_rebuild`
//! - test_ambiguous_correction_blocks_the_rebuild → `ambiguous_correction_blocks_the_rebuild`
//! - test_unparsable_corrections_block_the_rebuild → `unparsable_corrections_block_the_rebuild`
//! - test_check_accepts_the_fixture_with_and_without_known_issues → `check_accepts_the_fixture_with_and_without_known_issues`
//! - test_check_fails_on_an_unmatched_correction → `check_fails_on_an_unmatched_correction`
//! - test_check_fails_on_an_ambiguous_correction → `check_fails_on_an_ambiguous_correction`
//! - test_check_fails_on_an_unparsable_file → `check_fails_on_an_unparsable_file`
//! - test_check_fails_when_the_lite_text_lacks_the_corrections → `check_fails_when_the_lite_text_lacks_the_corrections`
//! - test_check_without_ocr_json_reads_the_committed_text → `check_without_ocr_json_reads_the_committed_text`
//! - test_check_without_ocr_json_accepts_chained_corrections_on_one_page → `check_without_ocr_json_accepts_chained_corrections_on_one_page`
//! - test_retracting_a_correction_needs_force → `retracting_a_correction_needs_force`
//! - test_editing_a_correction_needs_force → `editing_a_correction_needs_force`
//! - test_force_does_not_override_a_broken_correction → `force_does_not_override_a_broken_correction`
//! - test_an_entry_inserted_in_the_middle_of_the_list_is_applied → `an_entry_inserted_in_the_middle_of_the_list_is_applied`
//! - test_a_hand_edit_is_still_refused_next_to_a_new_entry → `a_hand_edit_is_still_refused_next_to_a_new_entry`
//! - test_a_marker_free_text_is_accepted_with_pending_corrections → `a_marker_free_text_is_accepted_with_pending_corrections`
//! - test_the_same_page_number_means_the_main_or_the_si_page_by_source → `the_same_page_number_means_the_main_or_the_si_page_by_source`
//! - test_an_si_correction_is_applied_on_rebuild → `an_si_correction_is_applied_on_rebuild`
//! - test_an_unmatched_si_correction_blocks_the_si_rebuild_only → `an_unmatched_si_correction_blocks_the_si_rebuild_only`
//! - test_retracting_an_si_correction_needs_force → `retracting_an_si_correction_needs_force`
//! - test_an_si_correction_without_an_si_text_is_an_error → `an_si_correction_without_an_si_text_is_an_error`
//! - test_the_si_heuristic_runs_without_ocr_si_json → `the_si_heuristic_runs_without_ocr_si_json`
//!
//! - test_corrections.py test_a_check_that_cannot_run_is_a_failure and
//!   test_a_paper_without_corrections_is_not_checked → crates/merlit/tests/check.rs
//!
//! The file-format, apply and mdtrim cases are unit tests of the core (`corrections.rs`,
//! `mdtrim.rs`, `lite.rs`). The marker and SI-naming cases of test_lite.py are in
//! crates/merlit/tests/check.rs.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use merlit_cli::build::lite;
use merlit_cli::check::{paths_of, resolved_root};
use merlit_cli::source::DiskSource;
use merlit_core::check::{correction_errors, KIND_CORRECTION, KIND_CORRECTION_STALE};
use merlit_core::corrections;
use merlit_core::lite::Status;
use merlit_core::mdtrim::strip_markers;

const FOLDER: &str = "2099_Testauthor_synthetic_paper";
const CORRECTED: &str =
    "<!-- page 1 -->\n\n# Synthetic paper\n\n<!-- page 2 -->\n\nBody text of the synthetic fixture paper.\n";
const YAML: &str = "- wrong: \"Body tcxt of\"\n  right: \"Body text of\"\n  page: 2\n";
const SI_CORRECTED: &str =
    "<!-- page 1 -->\n\n# Supplementary information\n\n<!-- page 2 -->\n\nSupplementary text of the synthetic fixture paper.\n";
const SI_ENTRY: &str =
    "- wrong: \"Supplementary tcxt of\"\n  right: \"Supplementary text of\"\n  page: 2\n  source: si\n";
/// The machine name the command runs as in these tests (its settings file is env/LITETEST/).
const MACHINE: &str = "LITETEST";

fn raw() -> String {
    CORRECTED.replace("Body text", "Body tcxt")
}

fn si_raw() -> String {
    SI_CORRECTED.replace("Supplementary text", "Supplementary tcxt")
}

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

/// A temp copy of the fixture base .
fn base(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("merlit-lite-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy_dir(&fixture(), &dir.join("base"));
    dir.join("base")
}

fn paper(root: &Path) -> PathBuf {
    root.join("papers").join(FOLDER)
}

fn lite_path(root: &Path) -> PathBuf {
    paper(root).join(format!("{FOLDER}.lite.md"))
}

fn si_path(root: &Path) -> PathBuf {
    paper(root).join(format!("{FOLDER}.si.lite.md"))
}

fn read(path: &Path) -> String {
    String::from_utf8(std::fs::read(path).unwrap()).unwrap()
}

fn write(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
}

fn set_yaml(root: &Path, text: &str) {
    write(&paper(root).join("corrections.yaml"), text);
}

/// Replace the OCR text of page 2 (raw ocr.json of the tmp copy).
fn set_page2(root: &Path, markdown: &str) {
    let path = paper(root).join("assets").join("ocr.json");
    let mut doc: serde_json::Value = serde_json::from_str(&read(&path)).unwrap();
    doc["pages"][1]["markdown"] = markdown.into();
    write(&path, &doc.to_string());
}

/// build.py `rebuild_lite(root, FOLDER, force, si)`: the status of one text and its details.
fn rebuild_with(root: &Path, si: bool, force: bool) -> (Status, Vec<String>) {
    lite::rebuild_lite(root, FOLDER, force, si).unwrap()
}

fn rebuild(root: &Path) -> Status {
    rebuild_with(root, false, false).0
}

fn rebuild_si(root: &Path) -> Status {
    rebuild_with(root, true, false).0
}

/// build.py `corrected_lite(root, FOLDER, si=si)`: the states of the corrections applied to the raw
/// rebuild (states[0] the raw text, the last one the result).
fn corrected(root: &Path, si: bool) -> Vec<String> {
    let ocr = paper(root).join("assets").join(merlit_core::lite::ocr_name(si));
    let (raw, _) = lite::raw_lite(&ocr, si).unwrap();
    let all = lite::load_corrections(root, FOLDER).unwrap().unwrap();
    let (states, problems) = corrections::apply(&raw, &corrections::of_source(&all, si));
    assert!(problems.is_empty(), "{problems:?}");
    states
}

/// The corrections errors of the paper as `merlit check` reports them: (kind, message).
fn check(root: &Path) -> Vec<(&'static str, String)> {
    let root = resolved_root(root);
    correction_errors(&DiskSource::new(&root), &paths_of(&root), FOLDER)
        .into_iter()
        .map(|f| (f.kind, f.message))
        .collect()
}

fn messages(root: &Path) -> Vec<String> {
    check(root).into_iter().map(|(_, m)| m).collect()
}

fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_merlit"))
        .env("COMPUTERNAME", MACHINE)
        .arg("--root")
        .arg(root)
        .args(args)
        .output()
        .unwrap()
}

/// The exit code and the standard output of `merlit --root <root> build lite <args>`.
fn lite_command(root: &Path, args: &[&str]) -> (i32, String) {
    let out = run(root, &[&["build", "lite"], args].concat());
    assert!(out.stderr.is_empty(), "{}", String::from_utf8_lossy(&out.stderr));
    (out.status.code().unwrap(), String::from_utf8(out.stdout).unwrap())
}

// ---- tests/test_lite.py: the rebuild ----------------------------------------------

#[test]
fn fixture_lite_equals_a_rebuild_from_its_ocr_json() {
    let states = corrected(&fixture(), false);
    assert_eq!(states[0], raw()); // the planted OCR error, fixed by corrections.yaml
    assert_eq!(states.last().unwrap(), CORRECTED);
    assert_eq!(read(&lite_path(&fixture())), CORRECTED);
}

#[test]
fn rebuild_inserts_markers_into_a_marker_free_text() {
    let root = base("markers");
    write(&lite_path(&root), &strip_markers(CORRECTED));
    assert_eq!(rebuild(&root), Status::Written);
    assert_eq!(read(&lite_path(&root)), CORRECTED);
    assert_eq!(rebuild(&root), Status::Unchanged);
}

// scenario: paper-conversion/Hand edit is refused
#[test]
fn rebuild_refuses_to_change_other_text() {
    let root = base("other");
    let changed = CORRECTED.replace("Body text", "Edited text");
    write(&lite_path(&root), &changed);
    let (status, details) = rebuild_with(&root, false, false);
    assert!(status == Status::Differs && details[0].contains("differs apart from page markers"), "{details:?}");
    assert_eq!(read(&lite_path(&root)), changed);
}

// scenario: paper-conversion/Missing response skips the rebuild
#[test]
fn rebuild_without_the_ocr_response_is_skipped() {
    let root = base("no-ocr");
    std::fs::remove_file(paper(&root).join("assets").join("ocr.json")).unwrap();
    write(&lite_path(&root), &strip_markers(CORRECTED));
    assert_eq!(rebuild(&root), Status::Skipped);
}

#[test]
fn lite_command_all() {
    let root = base("all");
    write(&lite_path(&root), &strip_markers(CORRECTED));
    let (code, out) = lite_command(&root, &["--all"]);
    assert!(code == 0 && out.contains("1 written"), "{out}");
    assert_eq!(lite_command(&root, &[FOLDER]).0, 0);
    write(&lite_path(&root), "Something else\n");
    assert_eq!(lite_command(&root, &["--all"]).0, 1);
}

// ---- tests/test_lite.py: the supplement (SI) text ---------------------------------

#[test]
fn fixture_si_lite_equals_a_rebuild_from_its_ocr_si_json() {
    let states = corrected(&fixture(), true);
    assert_eq!(states[0], si_raw()); // planted OCR error
    assert_eq!(states.last().unwrap(), SI_CORRECTED); // fixed by `source: si`
    assert_eq!(read(&si_path(&fixture())), SI_CORRECTED);
}

#[test]
fn si_rebuild_inserts_markers_and_applies_its_correction() {
    let root = base("si-markers");
    write(&si_path(&root), &strip_markers(SI_CORRECTED));
    assert_eq!(rebuild_si(&root), Status::Written);
    assert_eq!(read(&si_path(&root)), SI_CORRECTED);
    assert_eq!(rebuild_si(&root), Status::Unchanged);
    // the main text is a separate target: its corrections do not touch the SI and vice versa
    assert_eq!(rebuild(&root), Status::Unchanged);
    let main = read(&lite_path(&root));
    assert!(main.contains("Body text") && !main.contains("Supplementary"));
}

#[test]
fn si_rebuild_refuses_to_change_other_text() {
    let root = base("si-other");
    let changed = SI_CORRECTED.replace("synthetic", "edited");
    write(&si_path(&root), &changed);
    let (status, details) = rebuild_with(&root, true, false);
    assert!(status == Status::Differs && details[0].contains("differs apart from page markers"), "{details:?}");
    assert_eq!(read(&si_path(&root)), changed);
}

#[test]
fn si_text_is_created_from_the_ocr_response() {
    let root = base("si-new");
    std::fs::remove_file(si_path(&root)).unwrap();
    assert_eq!(rebuild_si(&root), Status::Written);
    assert_eq!(read(&si_path(&root)), SI_CORRECTED);
}

#[test]
fn si_without_its_ocr_response_is_skipped() {
    let root = base("si-no-ocr");
    std::fs::remove_file(paper(&root).join("assets").join("ocr.si.json")).unwrap();
    write(&si_path(&root), &strip_markers(SI_CORRECTED));
    let (status, details) = rebuild_with(&root, true, false);
    assert!(status == Status::Skipped && details[0].contains("ocr.si.json"), "{details:?}");
}

#[test]
fn lite_command_rebuilds_the_si_on_its_own_line() {
    let root = base("si-line");
    write(&si_path(&root), &strip_markers(SI_CORRECTED));
    let (code, out) = lite_command(&root, &["--all"]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains(&format!("written   {FOLDER} (SI)")) && out.contains(&format!("unchanged {FOLDER}\n")),
        "{out}"
    );
    assert_eq!(read(&si_path(&root)), SI_CORRECTED);
}

#[test]
fn a_paper_without_si_is_built_as_before() {
    let root = base("no-si");
    std::fs::remove_file(si_path(&root)).unwrap();
    std::fs::remove_file(paper(&root).join("assets").join("ocr.si.json")).unwrap();
    set_yaml(&root, YAML);
    let (code, out) = lite_command(&root, &["--all"]);
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("(SI)") && out.contains("1 unchanged (1 papers)"), "{out}");
    assert!(check(&root).is_empty());
}

// ---- tests/test_corrections.py: the rebuild ---------------------------------------

#[test]
fn fixture_carries_a_correction_and_a_known_issue() {
    let all = lite::load_corrections(&fixture(), FOLDER).unwrap().unwrap();
    assert_eq!(corrections::of_source(&all, false).len(), 1); // plus one `source: si` entry
    assert!(read(&paper(&fixture()).join("card.md")).contains("## Known issues"));
    assert!(check(&fixture()).is_empty());
}

// scenario: paper-conversion/Rebuild applies the Correction
#[test]
fn rebuild_applies_the_correction_and_leaves_ocr_json_alone() {
    let root = base("applies");
    let ocr = paper(&root).join("assets").join("ocr.json");
    let before = std::fs::read(&ocr).unwrap();
    assert!(read(&ocr).contains("Body tcxt"));
    write(&lite_path(&root), &raw());
    assert_eq!(rebuild(&root), Status::Written);
    assert_eq!(read(&lite_path(&root)), CORRECTED);
    assert_eq!(std::fs::read(&ocr).unwrap(), before);
}

// scenario: paper-conversion/Rebuilding again changes nothing
#[test]
fn rebuild_is_idempotent() {
    let root = base("idempotent");
    write(&lite_path(&root), &raw());
    assert_eq!(rebuild(&root), Status::Written);
    let written = std::fs::read(lite_path(&root)).unwrap();
    for _ in 0..2 {
        assert_eq!(rebuild(&root), Status::Unchanged);
        assert_eq!(std::fs::read(lite_path(&root)).unwrap(), written);
    }
    assert_eq!(lite_command(&root, &["--all"]).0, 0);
}

#[test]
fn applied_corrections_are_not_a_difference_but_hand_edits_are() {
    let root = base("hand-edit");
    // the committed fixture text already carries the correction: unchanged
    assert_eq!(rebuild(&root), Status::Unchanged);
    let edited = CORRECTED.replace("fixture", "edited");
    write(&lite_path(&root), &edited);
    let (status, details) = rebuild_with(&root, false, false);
    assert!(status == Status::Differs && details[0].contains("corrections"), "{details:?}");
    assert_eq!(read(&lite_path(&root)), edited);
}

#[test]
fn a_correction_added_later_is_applied() {
    let root = base("added-later");
    set_page2(&root, "Body tcxt of the synthetic fixture papr.");
    write(&lite_path(&root), &raw().replace("paper.", "papr."));
    assert_eq!(rebuild(&root), Status::Written); // raw text -> first correction applied
    assert!(read(&lite_path(&root)).contains("Body text of the synthetic fixture papr."));
    set_yaml(&root, &format!("{YAML}- wrong: \"papr.\"\n  right: \"paper.\"\n  page: 2\n"));
    assert_eq!(rebuild(&root), Status::Written); // the new one applies on top
    assert_eq!(read(&lite_path(&root)), CORRECTED);
    assert_eq!(rebuild(&root), Status::Unchanged);
}

// scenario: paper-conversion/Unmatched Correction blocks the rebuild
#[test]
fn unmatched_correction_blocks_the_rebuild() {
    let root = base("unmatched");
    set_yaml(&root, &YAML.replace("Body tcxt of", "Body zzzz of"));
    write(&lite_path(&root), &raw());
    let (status, details) = rebuild_with(&root, false, false);
    assert!(status == Status::Corrections && details[0].contains("not found on the page"), "{details:?}");
    assert_eq!(read(&lite_path(&root)), raw());
    let (code, out) = lite_command(&root, &["--all"]);
    assert!(code == 1 && out.contains("not found on the page"), "{out}");
}

// scenario: paper-conversion/Ambiguous Correction blocks the rebuild
#[test]
fn ambiguous_correction_blocks_the_rebuild() {
    let root = base("ambiguous");
    set_page2(&root, "Body tcxt of one. Body tcxt of two.");
    write(&lite_path(&root), "x\n");
    let (status, details) = rebuild_with(&root, false, false);
    assert!(status == Status::Corrections && details[0].contains("found 2 times"), "{details:?}");
    assert_eq!(read(&lite_path(&root)), "x\n");
}

#[test]
fn unparsable_corrections_block_the_rebuild() {
    let root = base("unparsable");
    set_yaml(&root, "- wrong: nonsense\n");
    assert_eq!(rebuild(&root), Status::Corrections);
}

// ---- tests/test_corrections.py: the check ------------------------------------------

#[test]
fn check_accepts_the_fixture_with_and_without_known_issues() {
    let root = base("check-fixture");
    assert!(check(&root).is_empty());
    let card = paper(&root).join("card.md");
    let text = read(&card);
    write(&card, &format!("{}\n", text.split("## Known issues").next().unwrap().trim_end()));
    assert!(check(&root).is_empty());
}

#[test]
fn check_fails_on_an_unmatched_correction() {
    let root = base("check-unmatched");
    set_yaml(&root, &YAML.replace("Body tcxt of", "Body zzzz of"));
    assert!(messages(&root).iter().any(|e| e.contains("corrections.yaml") && e.contains("not found on the page")));
}

#[test]
fn check_fails_on_an_ambiguous_correction() {
    let root = base("check-ambiguous");
    set_page2(&root, "Body tcxt of one. Body tcxt of two.");
    assert!(messages(&root).iter().any(|e| e.contains("found 2 times")));
}

#[test]
fn check_fails_on_an_unparsable_file() {
    let root = base("check-unparsable");
    set_yaml(&root, "- wrong: \"a\"\n  page: 1\n");
    assert!(messages(&root).iter().any(|e| e.contains("corrections.yaml") && e.contains("missing right")));
}

#[test]
fn check_fails_when_the_lite_text_lacks_the_corrections() {
    let root = base("check-lacks");
    write(&lite_path(&root), &raw());
    let found = check(&root);
    assert!(
        found.iter().any(|(k, e)| *k == KIND_CORRECTION_STALE
            && e.contains("differs from a rebuild")
            && e.contains(&format!("`merlit build lite {FOLDER}`"))),
        "{found:?}"
    );
}

#[test]
fn check_without_ocr_json_reads_the_committed_text() {
    let root = base("check-no-ocr");
    std::fs::remove_file(paper(&root).join("assets").join("ocr.json")).unwrap();
    assert!(check(&root).is_empty()); // applied: the right text is on page 2
    write(&lite_path(&root), &raw());
    assert!(messages(&root).iter().any(|e| e.contains("not applied")));
    set_yaml(&root, &YAML.replace("Body tcxt of", "Body zzzz of").replace("Body text of", "Body zzzz of the"));
    write(&lite_path(&root), CORRECTED);
    assert!(messages(&root).iter().any(|e| e.contains("unmatched")));
    set_yaml(&root, &YAML.replace("page: 2", "page: 7"));
    assert!(messages(&root).iter().any(|e| e.contains("page 7 has no text")));
}

#[test]
fn check_without_ocr_json_accepts_chained_corrections_on_one_page() {
    let root = base("check-chained");
    std::fs::remove_file(paper(&root).join("assets").join("ocr.json")).unwrap();
    std::fs::remove_file(si_path(&root)).unwrap(); // this test is about the main text; its SI carries a correction of its own
    set_yaml(&root, "- wrong: \"one\"\n  right: \"two\"\n  page: 2\n- wrong: \"two\"\n  right: \"three\"\n  page: 2\n");
    let page = |body: &str| format!("<!-- page 1 -->\n\n# T\n\n<!-- page 2 -->\n\n{body}\n");
    write(&lite_path(&root), &page("three"));
    assert!(check(&root).is_empty());
    write(&lite_path(&root), &page("one"));
    assert!(messages(&root).iter().any(|e| e.contains("not applied") && e.contains("line 1")));
    write(&lite_path(&root), &page("two")); // second entry still pending
    let errors = messages(&root);
    assert!(errors.len() == 1 && errors[0].contains("line 4") && errors[0].contains("not applied"), "{errors:?}");
    write(&lite_path(&root), &page("zzz"));
    assert!(messages(&root).iter().any(|e| e.contains("unmatched")));
}

// ---- tests/test_corrections.py: retracting and editing ----------------------------

// scenario: paper-conversion/Retracting a Correction needs force
#[test]
fn retracting_a_correction_needs_force() {
    let root = base("retract");
    set_yaml(&root, "# retracted\n");
    let (status, details) = rebuild_with(&root, false, false);
    assert!(status == Status::Differs && details.last().unwrap().contains("--force"), "{details:?}");
    assert_eq!(read(&lite_path(&root)), CORRECTED);
    assert!(messages(&root).iter().any(|e| e.contains("--force")));
    assert_eq!(lite_command(&root, &[FOLDER]).0, 1);
    let (code, out) = lite_command(&root, &["--force", FOLDER]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("forced") && out.contains("-Body text of") && out.contains("+Body tcxt of"), "{out}"); // the printed diff
    assert_eq!(read(&lite_path(&root)), raw());
    assert_eq!(rebuild(&root), Status::Unchanged);
    assert!(check(&root).is_empty());
}

#[test]
fn editing_a_correction_needs_force() {
    let root = base("edit");
    set_yaml(&root, &YAML.replace("Body text of", "Body textt of"));
    assert_eq!(rebuild(&root), Status::Differs);
    assert_eq!(rebuild_with(&root, false, true).0, Status::Forced);
    assert!(read(&lite_path(&root)).contains("Body textt of"));
    assert_eq!(rebuild(&root), Status::Unchanged);
}

#[test]
fn force_does_not_override_a_broken_correction() {
    let root = base("force-broken");
    set_yaml(&root, &YAML.replace("Body tcxt of", "Body zzzz of"));
    assert_eq!(rebuild_with(&root, false, true).0, Status::Corrections);
    assert_eq!(read(&lite_path(&root)), CORRECTED);
}

// ---- tests/test_corrections.py: entries added anywhere in the list ----------------

fn three_errors(root: &Path) {
    let path = paper(root).join("assets").join("ocr.json");
    let mut doc: serde_json::Value = serde_json::from_str(&read(&path)).unwrap();
    doc["pages"] = ["# T", "aa bb cc", "dd"]
        .iter()
        .enumerate()
        .map(|(i, t)| serde_json::json!({"index": i, "markdown": t, "images": [], "tables": []}))
        .collect();
    write(&path, &doc.to_string());
}

fn entry(wrong: &str, right: &str, page: u32) -> String {
    format!("- wrong: \"{wrong}\"\n  right: \"{right}\"\n  page: {page}\n")
}

fn entries() -> [String; 3] {
    [entry("aa", "AA", 2), entry("bb", "BB", 2), entry("dd", "DD", 3)]
}

#[test]
fn an_entry_inserted_in_the_middle_of_the_list_is_applied() {
    let root = base("inserted");
    let [e1, e2, e3] = entries();
    three_errors(&root);
    set_yaml(&root, &(e1.clone() + &e3));
    write(&lite_path(&root), &corrected(&root, false)[0]);
    assert_eq!(rebuild(&root), Status::Written);
    assert!(read(&lite_path(&root)).contains("AA bb cc") && read(&lite_path(&root)).contains("DD"));
    set_yaml(&root, &(e1.clone() + &e2 + &e3)); // between two applied entries, same page as the first
    assert_eq!(rebuild(&root), Status::Written);
    assert!(read(&lite_path(&root)).contains("AA BB cc"));
    set_yaml(&root, &(e2.clone() + &e1 + &e3)); // reordering is harmless too
    assert_eq!(rebuild(&root), Status::Unchanged);
    set_yaml(&root, &(e3 + &e2 + &e1));
    assert_eq!(rebuild(&root), Status::Unchanged);
}

#[test]
fn a_hand_edit_is_still_refused_next_to_a_new_entry() {
    let root = base("hand-edit-new");
    let [e1, e2, e3] = entries();
    three_errors(&root);
    set_yaml(&root, &(e1.clone() + &e3));
    write(&lite_path(&root), &corrected(&root, false)[0]);
    assert_eq!(rebuild(&root), Status::Written);
    let edited = read(&lite_path(&root)).replace("cc", "xx");
    write(&lite_path(&root), &edited);
    set_yaml(&root, &(e1 + &e2 + &e3));
    assert_eq!(rebuild(&root), Status::Differs);
    assert_eq!(read(&lite_path(&root)), edited);
}

#[test]
fn a_marker_free_text_is_accepted_with_pending_corrections() {
    let root = base("marker-free");
    write(&lite_path(&root), "# Synthetic paper\n\nBody tcxt of the synthetic fixture paper.\n");
    assert_eq!(rebuild(&root), Status::Written);
    assert_eq!(read(&lite_path(&root)), CORRECTED);
}

// ---- tests/test_corrections.py: corrections of the supplement text (source: si) ---

#[test]
fn the_same_page_number_means_the_main_or_the_si_page_by_source() {
    let root = base("si-pages");
    // both fixture entries are on page 2: each applies to its own text only
    assert_eq!(corrected(&root, false).last().unwrap(), CORRECTED);
    assert_eq!(corrected(&root, true).last().unwrap(), SI_CORRECTED);
    set_yaml(&root, YAML); // no SI entry: the SI rebuild is the raw text
    assert_eq!(corrected(&root, true).last().unwrap(), &si_raw());
}

#[test]
fn an_si_correction_is_applied_on_rebuild() {
    let root = base("si-applied");
    write(&si_path(&root), &si_raw());
    assert!(messages(&root).iter().any(|e| e.contains("differs from a rebuild") && e.contains(".si.lite.md")));
    assert_eq!(rebuild_si(&root), Status::Written);
    assert_eq!(read(&si_path(&root)), SI_CORRECTED);
    assert_eq!(rebuild_si(&root), Status::Unchanged);
    assert!(check(&root).is_empty());
    assert!(read(&paper(&root).join("assets").join("ocr.si.json")).contains("Supplementary tcxt"));
    // raw OCR untouched
}

#[test]
fn an_unmatched_si_correction_blocks_the_si_rebuild_only() {
    let root = base("si-unmatched");
    set_yaml(&root, &format!("{YAML}{}", SI_ENTRY.replace("Supplementary tcxt of", "Supplementary zzzz of")));
    let (status, details) = rebuild_with(&root, true, false);
    assert!(
        status == Status::Corrections
            && details[0].contains("SI page 2")
            && details[0].contains("not found on the page"),
        "{details:?}"
    );
    assert_eq!(rebuild(&root), Status::Unchanged);
    assert!(messages(&root).iter().any(|e| e.contains("not found on the page")));
}

#[test]
fn retracting_an_si_correction_needs_force() {
    let root = base("si-retract");
    set_yaml(&root, YAML);
    let (status, details) = rebuild_with(&root, true, false);
    assert!(status == Status::Differs && details.last().unwrap().contains("--force"), "{details:?}");
    assert_eq!(rebuild_with(&root, true, true).0, Status::Forced);
    assert_eq!(read(&si_path(&root)), si_raw());
    assert!(check(&root).is_empty());
}

#[test]
fn an_si_correction_without_an_si_text_is_an_error() {
    let root = base("si-missing");
    std::fs::remove_file(si_path(&root)).unwrap();
    let errors: Vec<String> = check(&root).into_iter().filter(|(k, _)| *k == KIND_CORRECTION).map(|(_, m)| m).collect();
    assert!(
        errors.len() == 1 && errors[0].contains("source: si") && errors[0].contains(&format!("no {FOLDER}.si.lite.md")),
        "{errors:?}"
    );
}

#[test]
fn the_si_heuristic_runs_without_ocr_si_json() {
    let root = base("si-heuristic");
    std::fs::remove_file(paper(&root).join("assets").join("ocr.si.json")).unwrap();
    assert!(check(&root).is_empty()); // the committed SI text carries the correction
    write(&si_path(&root), &si_raw());
    let found = check(&root);
    assert!(found.len() == 1 && found[0].1.contains("SI page 2") && found[0].1.contains("not applied"), "{found:?}");
    assert_eq!(found[0].0, KIND_CORRECTION_STALE);
}

// ---- the command's arguments and the check's JSON output --------------------------

/// A folder given as papers/<folder> names the root (build.py did the same); `--all` and a folder
/// do not go together, and one of them is needed.
#[test]
fn a_folder_path_names_the_root_and_the_arguments_are_checked() {
    let root = base("args");
    write(&lite_path(&root), &strip_markers(CORRECTED));
    let out = Command::new(env!("CARGO_BIN_EXE_merlit"))
        .env("COMPUTERNAME", MACHINE)
        .current_dir(std::env::temp_dir())
        .args(["build", "lite"])
        .arg(paper(&root))
        .output()
        .unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success() && stdout.starts_with(&format!("written   {FOLDER}\n")), "{stdout}");
    assert_eq!(read(&lite_path(&root)), CORRECTED);
    for args in [&["build", "lite"][..], &["build", "lite", "--all", FOLDER]] {
        let out = run(&root, args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
    }
}

/// `merlit check --json` gives each finding with its paper and kind (exit 1), and no error on
/// the fixture (exit 0); formerly `corrections-check`'s JSON list of [kind, message].
#[test]
fn check_json_gives_the_kind_and_message_of_a_correction_finding() {
    let root = base("check-json");
    let out = run(&root, &["check", "--json", "--paper", FOLDER]);
    let got: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!((out.status.code(), got["errors"].clone()), (Some(0), serde_json::json!([])));
    write(&lite_path(&root), &raw());
    let out = run(&root, &["check", "--json", "--paper", FOLDER]);
    assert_eq!(out.status.code(), Some(1));
    let got: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let lite = resolved_root(&root).join("papers").join(FOLDER).join(format!("{FOLDER}.lite.md"));
    assert_eq!(
        got["errors"],
        serde_json::json!([{
            "message": format!(
                "{}: differs from a rebuild with corrections.yaml; run `merlit build lite {FOLDER}` (add --force when it reports a difference, e.g. after retracting a correction)",
                lite.display()
            ),
            "paper": FOLDER,
            "kind": KIND_CORRECTION_STALE,
        }])
    );
}

// ---- a batch's Staging copy: the OCR responses are read from the source Data root --------------

/// A copy of `root` as a batch's Staging copy has it: without the OCR responses.
fn staging_copy(root: &Path) -> PathBuf {
    let copy = root.with_file_name("copy");
    copy_dir(root, &copy);
    for name in ["ocr.json", "ocr.si.json"] {
        let _ = std::fs::remove_file(paper(&copy).join("assets").join(name));
    }
    copy
}

/// `merlit --root <root> <args>` with `MERLIT_SOURCE_DATA` set to `source`, or unset.
fn run_from(root: &Path, source: Option<&Path>, args: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_merlit"));
    cmd.env("COMPUTERNAME", MACHINE).env_remove("MERLIT_SOURCE_DATA").arg("--root").arg(root).args(args);
    if let Some(s) = source {
        cmd.env("MERLIT_SOURCE_DATA", s);
    }
    cmd.output().unwrap()
}

#[test]
fn build_lite_in_a_staging_copy_reads_the_ocr_response_from_the_source_data_root() {
    let source = base("stage-lite");
    let copy = staging_copy(&source);
    write(&lite_path(&copy), &strip_markers(CORRECTED));
    let ocr_before = std::fs::read(paper(&source).join("assets").join("ocr.json")).unwrap();
    // alone, the copy has no OCR response to rebuild from
    let o = run_from(&copy, None, &["build", "lite", FOLDER]);
    assert!(
        String::from_utf8_lossy(&o.stdout).contains("no assets/ocr.json"),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    assert_eq!(read(&lite_path(&copy)), strip_markers(CORRECTED));
    // with the source, it rebuilds the text in the copy, and writes nothing in the source or an OCR response in the copy
    let o = run_from(&copy, Some(&source), &["build", "lite", FOLDER]);
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    assert_eq!(read(&lite_path(&copy)), CORRECTED);
    assert!(!paper(&copy).join("assets").join("ocr.json").exists());
    assert_eq!(std::fs::read(paper(&source).join("assets").join("ocr.json")).unwrap(), ocr_before);
    assert_eq!(read(&lite_path(&source)), CORRECTED);
}

#[test]
fn check_in_a_staging_copy_reads_the_ocr_response_from_the_source_data_root() {
    let source = base("stage-check");
    let copy = staging_copy(&source);
    write(&lite_path(&copy), &raw()); // the correction is not applied
    let said = |source: Option<&Path>| {
        String::from_utf8_lossy(&run_from(&copy, source, &["check", "--paper", FOLDER]).stdout).into_owned()
    };
    // alone: the heuristic on the committed text
    let alone = said(None);
    assert!(alone.contains("not applied") && !alone.contains("differs from a rebuild"), "{alone}");
    // with the source: the rebuild decides, as it does in the Data root itself
    let with = said(Some(&source));
    assert!(with.contains("differs from a rebuild") && !with.contains("not applied"), "{with}");
    let in_source =
        String::from_utf8_lossy(&run_from(&source, None, &["check", "--paper", FOLDER]).stdout).into_owned();
    assert!(in_source.starts_with("OK"), "{in_source}");
}
