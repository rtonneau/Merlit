import hashlib
import importlib.util
import json
import shutil
from pathlib import Path

import pytest

TESTS = Path(__file__).resolve().parent
FIXTURE = TESTS / "fixture"
TOOLS = TESTS.parent / "tools"


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


check = load("check", TOOLS / "base" / "check.py")
build = load("build", TOOLS / "base" / "build.py")

FOLDER = "2099_Testauthor_synthetic_paper"
PAPER = f"papers/{FOLDER}"
CORRECTED = (
    "<!-- page 1 -->\n\n# Synthetic paper\n\n<!-- page 2 -->\n\nBody text of the synthetic fixture paper.\n"
)
RAW = CORRECTED.replace("Body text", "Body tcxt")
YAML = '- wrong: "Body tcxt of"\n  right: "Body text of"\n  page: 2\n'


@pytest.fixture
def root(tmp_path):
    dst = tmp_path / "base"
    shutil.copytree(FIXTURE, dst)
    return dst


def folder(root):
    return root / PAPER


def lite_path(root):
    return folder(root) / f"{FOLDER}.lite.md"


def read(path):
    return path.read_bytes().decode("utf-8")


def set_yaml(root, text):
    (folder(root) / "corrections.yaml").write_bytes(text.encode("utf-8"))


def set_page2(root, markdown):
    """Replace the OCR text of page 2 (raw ocr.json of the tmp copy)."""
    path = folder(root) / "assets" / "ocr.json"
    doc = json.loads(read(path))
    doc["pages"][1]["markdown"] = markdown
    path.write_bytes(json.dumps(doc).encode("utf-8"))


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


# ---- the file format ------------------------------------------------------

def test_parse_accepts_plain_single_and_double_quoted_text():
    text = (
        "# a comment\n"
        '- wrong: "line one\\nline two"   # trailing comment\n'
        "  right: 'it''s fixed'\n"
        "  page: 3\n"
        "\n"
        "- wrong: plain text # not part of it\n"
        '  right: ""\n'
        "  page: 12\n"
    )
    entries, errors = build.parse_corrections(text)
    assert errors == []
    assert [(e["wrong"], e["right"], e["page"]) for e in entries] == [
        ("line one\nline two", "it's fixed", 3),
        ("plain text", "", 12),
    ]


@pytest.mark.parametrize("text, fragment", [
    ('- wrong: "a"\n  page: 1\n', "missing right"),
    ('- wrong: "a"\n  right: "b"\n  page: 0\n', "page must be"),
    ('- wrong: "a"\n  right: "b"\n  page: two\n', "page must be"),
    ('- wrong: "a"\n  right: "a"\n  page: 1\n', "the same"),
    ('- wrong: ""\n  right: "a"\n  page: 1\n', "wrong is empty"),
    ('- wrong: "a"\n  right: "b"\n  page: 1\n  why: "x"\n', "unknown key 'why'"),
    ('- wrong: "a\\qb"\n  right: "b"\n  page: 1\n', "bad escape"),
    ('- wrong: "a" extra\n  right: "b"\n  page: 1\n', "trailing text"),
    ('- wrong: |\n  right: "b"\n  page: 1\n', "unsupported YAML"),
    ('  wrong: "a"\n', "outside a '- ' entry"),
    ('- wrong: "a"\n  wrong: "b"\n  right: "c"\n  page: 1\n', "given twice"),
    ("not yaml at all\n", "expected"),
])
def test_parse_reports_bad_entries(text, fragment):
    entries, errors = build.parse_corrections(text)
    assert any(fragment in e for e in errors), errors


def test_an_empty_list_is_no_correction():
    assert build.parse_corrections("# nothing yet\n[]\n") == ([], [])


# ---- applying -------------------------------------------------------------

def test_applies_on_its_page_only():
    text = "<!-- page 1 -->\n\nfoo bar\n\n<!-- page 2 -->\n\nfoo baz\n"
    corr = [{"wrong": "foo", "right": "qux", "page": 2, "line": 1}]
    states, problems = build.apply_corrections(text, corr)
    assert problems == []
    assert states[-1] == "<!-- page 1 -->\n\nfoo bar\n\n<!-- page 2 -->\n\nqux baz\n"
    assert states[0] == text and len(states) == 2


def test_unmatched_correction_is_reported_and_skipped():
    text = "<!-- page 1 -->\n\nfoo\n\n<!-- page 2 -->\n\nbar\n"
    corr = [{"wrong": "foo", "right": "x", "page": 2, "line": 4},   # on page 1, not page 2
            {"wrong": "bar", "right": "y", "page": 9, "line": 8}]  # no such page
    states, problems = build.apply_corrections(text, corr)
    assert states == [text]
    assert "line 4" in problems[0] and "not found on the page" in problems[0]
    assert "line 8" in problems[1] and "page 9 has no text" in problems[1]


def test_ambiguous_correction_is_reported_and_not_applied():
    text = "<!-- page 1 -->\n\nab ab\n"
    states, problems = build.apply_corrections(text, [{"wrong": "ab", "right": "c", "page": 1, "line": 1}])
    assert states == [text]
    assert "found 2 times" in problems[0] and "ambiguous" in problems[0]
    # context makes it unique
    states, problems = build.apply_corrections(text, [{"wrong": "ab a", "right": "c a", "page": 1, "line": 1}])
    assert problems == [] and states[-1] == "<!-- page 1 -->\n\nc ab\n"


def test_overlapping_matches_count_as_ambiguous():
    _, problems = build.apply_corrections("<!-- page 1 -->\n\naaa\n", [{"wrong": "aa", "right": "b", "page": 1, "line": 1}])
    assert "found 2 times" in problems[0]


def test_corrections_apply_in_file_order():
    text = "<!-- page 1 -->\n\none\n"
    corr = [{"wrong": "one", "right": "two", "page": 1, "line": 1},
            {"wrong": "two", "right": "three", "page": 1, "line": 4}]
    states, problems = build.apply_corrections(text, corr)
    assert problems == [] and states[-1].endswith("three\n") and len(states) == 3


# ---- the rebuild ----------------------------------------------------------

def test_fixture_carries_a_correction_and_a_known_issue():
    entries, errors = build.load_corrections(FIXTURE / PAPER)
    assert errors == [] and len(build.of_source(entries)) == 1  # plus one `source: si` entry
    assert "## Known issues" in read(FIXTURE / PAPER / "card.md")
    assert check.check(FIXTURE)[0] == []


def test_rebuild_applies_the_correction_and_leaves_ocr_json_alone(root):
    ocr = folder(root) / "assets" / "ocr.json"
    before = digest(ocr)
    assert "Body tcxt" in read(ocr)
    lite_path(root).write_bytes(RAW.encode("utf-8"))
    assert build.rebuild_lite(root, FOLDER)[0] == "written"
    assert read(lite_path(root)) == CORRECTED
    assert digest(ocr) == before and "Body tcxt" in read(ocr)


def test_rebuild_is_idempotent(root):
    lite_path(root).write_bytes(RAW.encode("utf-8"))
    assert build.rebuild_lite(root, FOLDER)[0] == "written"
    written = lite_path(root).read_bytes()
    for _ in range(2):
        assert build.rebuild_lite(root, FOLDER)[0] == "unchanged"
        assert lite_path(root).read_bytes() == written
    assert build.main(["build.py", "lite", "--all", str(root)]) == 0


def test_applied_corrections_are_not_a_difference_but_hand_edits_are(root):
    # the committed fixture text already carries the correction: unchanged
    assert build.rebuild_lite(root, FOLDER)[0] == "unchanged"
    edited = CORRECTED.replace("fixture", "edited")
    lite_path(root).write_bytes(edited.encode("utf-8"))
    status, details = build.rebuild_lite(root, FOLDER)
    assert status == "differs" and "corrections" in details[0]
    assert read(lite_path(root)) == edited


def test_a_correction_added_later_is_applied(root):
    set_page2(root, "Body tcxt of the synthetic fixture papr.")
    lite_path(root).write_bytes(RAW.replace("paper.", "papr.").encode("utf-8"))
    assert build.rebuild_lite(root, FOLDER)[0] == "written"  # raw text -> first correction applied
    assert "Body text of the synthetic fixture papr." in read(lite_path(root))
    set_yaml(root, YAML + '- wrong: "papr."\n  right: "paper."\n  page: 2\n')
    assert build.rebuild_lite(root, FOLDER)[0] == "written"  # the new one applies on top
    assert read(lite_path(root)) == CORRECTED
    assert build.rebuild_lite(root, FOLDER)[0] == "unchanged"


def test_unmatched_correction_blocks_the_rebuild(root, capsys):
    set_yaml(root, YAML.replace("Body tcxt of", "Body zzzz of"))
    lite_path(root).write_bytes(RAW.encode("utf-8"))
    status, details = build.rebuild_lite(root, FOLDER)
    assert status == "corrections" and "not found on the page" in details[0]
    assert read(lite_path(root)) == RAW
    assert build.main(["build.py", "lite", "--all", str(root)]) == 1
    assert "not found on the page" in capsys.readouterr().out


def test_ambiguous_correction_blocks_the_rebuild(root):
    set_page2(root, "Body tcxt of one. Body tcxt of two.")
    lite_path(root).write_bytes(b"x\n")
    status, details = build.rebuild_lite(root, FOLDER)
    assert status == "corrections" and "found 2 times" in details[0]
    assert read(lite_path(root)) == "x\n"


def test_unparsable_corrections_block_the_rebuild(root):
    set_yaml(root, "- wrong: nonsense\n")
    assert build.rebuild_lite(root, FOLDER)[0] == "corrections"


# ---- the check ------------------------------------------------------------

def test_check_accepts_the_fixture_with_and_without_known_issues(root):
    assert check.check(root)[0] == []
    card = folder(root) / "card.md"
    card.write_bytes(read(card).split("## Known issues")[0].rstrip().encode("utf-8") + b"\n")
    assert check.check(root)[0] == []


def test_check_fails_on_an_unmatched_correction(root):
    set_yaml(root, YAML.replace("Body tcxt of", "Body zzzz of"))
    errors = check.check(root)[0]
    assert any("corrections.yaml" in e and "not found on the page" in e for e in errors)


def test_check_fails_on_an_ambiguous_correction(root):
    set_page2(root, "Body tcxt of one. Body tcxt of two.")
    errors = check.check(root)[0]
    assert any("found 2 times" in e for e in errors)


def test_check_fails_on_an_unparsable_file(root):
    set_yaml(root, "- wrong: \"a\"\n  page: 1\n")
    assert any("corrections.yaml" in e and "missing right" in e for e in check.check(root)[0])


def test_check_fails_when_the_lite_text_lacks_the_corrections(root):
    lite_path(root).write_bytes(RAW.encode("utf-8"))
    errors = check.check(root)[0]
    assert any("differs from a rebuild" in e and "build.py lite" in e for e in errors)


def test_check_without_ocr_json_reads_the_committed_text(root):
    (folder(root) / "assets" / "ocr.json").unlink()
    assert check.check(root)[0] == []  # applied: the right text is on page 2
    lite_path(root).write_bytes(RAW.encode("utf-8"))
    assert any("not applied" in e for e in check.check(root)[0])
    set_yaml(root, YAML.replace("Body tcxt of", "Body zzzz of").replace("Body text of", "Body zzzz of the"))
    lite_path(root).write_bytes(CORRECTED.encode("utf-8"))
    assert any("unmatched" in e for e in check.check(root)[0])
    set_yaml(root, YAML.replace("page: 2", "page: 7"))
    assert any("page 7 has no text" in e for e in check.check(root)[0])


def test_check_without_ocr_json_accepts_chained_corrections_on_one_page(root):
    (folder(root) / "assets" / "ocr.json").unlink()
    si_path(root).unlink()  # this test is about the main text; its SI carries a correction of its own
    set_yaml(root, '- wrong: "one"\n  right: "two"\n  page: 2\n- wrong: "two"\n  right: "three"\n  page: 2\n')
    page = "<!-- page 1 -->\n\n# T\n\n<!-- page 2 -->\n\n{}\n"
    lite_path(root).write_bytes(page.format("three").encode("utf-8"))
    assert check.check(root)[0] == []
    lite_path(root).write_bytes(page.format("one").encode("utf-8"))
    assert any("not applied" in e and "line 1" in e for e in check.check(root)[0])
    lite_path(root).write_bytes(page.format("two").encode("utf-8"))  # second entry still pending
    errors = check.check(root)[0]
    assert len(errors) == 1 and "line 4" in errors[0] and "not applied" in errors[0]
    lite_path(root).write_bytes(page.format("zzz").encode("utf-8"))
    assert any("unmatched" in e for e in check.check(root)[0])


# ---- retracting and editing -----------------------------------------------

def test_retracting_a_correction_needs_force(root, capsys):
    set_yaml(root, "# retracted\n")
    status, details = build.rebuild_lite(root, FOLDER)
    assert status == "differs" and "--force" in details[-1]
    assert read(lite_path(root)) == CORRECTED
    assert any("--force" in e for e in check.check(root)[0])
    assert build.main(["build.py", "lite", FOLDER, str(root)]) == 1
    assert build.main(["build.py", "lite", "--force", FOLDER, str(root)]) == 0
    out = capsys.readouterr().out
    assert "forced" in out and "-Body text of" in out and "+Body tcxt of" in out  # the printed diff
    assert read(lite_path(root)) == RAW
    assert build.rebuild_lite(root, FOLDER)[0] == "unchanged"
    assert check.check(root)[0] == []


def test_editing_a_correction_needs_force(root):
    set_yaml(root, YAML.replace("Body text of", "Body textt of"))
    assert build.rebuild_lite(root, FOLDER)[0] == "differs"
    assert build.rebuild_lite(root, FOLDER, force=True)[0] == "forced"
    assert "Body textt of" in read(lite_path(root))
    assert build.rebuild_lite(root, FOLDER)[0] == "unchanged"


def test_force_does_not_override_a_broken_correction(root):
    set_yaml(root, YAML.replace("Body tcxt of", "Body zzzz of"))
    assert build.rebuild_lite(root, FOLDER, force=True)[0] == "corrections"
    assert read(lite_path(root)) == CORRECTED


# ---- entries added anywhere in the list -----------------------------------

def three_errors(root):
    path = folder(root) / "assets" / "ocr.json"
    doc = json.loads(read(path))
    doc["pages"] = [{"index": i, "markdown": t, "images": [], "tables": []}
                    for i, t in enumerate(["# T", "aa bb cc", "dd"])]
    path.write_bytes(json.dumps(doc).encode("utf-8"))


def entry(wrong, right, page):
    return f'- wrong: "{wrong}"\n  right: "{right}"\n  page: {page}\n'


E1, E2, E3 = entry("aa", "AA", 2), entry("bb", "BB", 2), entry("dd", "DD", 3)


def test_an_entry_inserted_in_the_middle_of_the_list_is_applied(root):
    three_errors(root)
    set_yaml(root, E1 + E3)
    raw = build.corrected_lite(root, FOLDER)[0][0]
    lite_path(root).write_bytes(raw.encode("utf-8"))
    assert build.rebuild_lite(root, FOLDER)[0] == "written"
    assert "AA bb cc" in read(lite_path(root)) and "DD" in read(lite_path(root))
    set_yaml(root, E1 + E2 + E3)  # between two applied entries, same page as the first
    assert build.rebuild_lite(root, FOLDER)[0] == "written"
    assert "AA BB cc" in read(lite_path(root))
    set_yaml(root, E2 + E1 + E3)  # reordering is harmless too
    assert build.rebuild_lite(root, FOLDER)[0] == "unchanged"
    set_yaml(root, E3 + E2 + E1)
    assert build.rebuild_lite(root, FOLDER)[0] == "unchanged"


def test_a_hand_edit_is_still_refused_next_to_a_new_entry(root):
    three_errors(root)
    set_yaml(root, E1 + E3)
    lite_path(root).write_bytes(build.corrected_lite(root, FOLDER)[0][0].encode("utf-8"))
    assert build.rebuild_lite(root, FOLDER)[0] == "written"
    edited = read(lite_path(root)).replace("cc", "xx")
    lite_path(root).write_bytes(edited.encode("utf-8"))
    set_yaml(root, E1 + E2 + E3)
    assert build.rebuild_lite(root, FOLDER)[0] == "differs"
    assert read(lite_path(root)) == edited


def test_a_marker_free_text_is_accepted_with_pending_corrections(root):
    lite_path(root).write_bytes(b"# Synthetic paper\n\nBody tcxt of the synthetic fixture paper.\n")
    assert build.rebuild_lite(root, FOLDER)[0] == "written"
    assert read(lite_path(root)) == CORRECTED


# ---- the YAML subset: quoting ---------------------------------------------

def test_single_quotes_keep_backslashes_double_quotes_do_not():
    entries, errors = build.parse_corrections("- wrong: '\\alpha'\n  right: \"\\t\"\n  page: 1\n")
    assert errors == []
    assert entries[0]["wrong"] == "\\alpha" and entries[0]["right"] == "\t"


@pytest.mark.parametrize("quote", ['"', "'"])
def test_a_literal_tab_has_its_own_error(quote):
    text = f"- wrong: {quote}a\tb{quote}\n  right: {quote}c{quote}\n  page: 1\n"
    errors = build.parse_corrections(text)[1]
    assert "literal tab" in errors[0]


def test_right_may_not_contain_a_page_marker():
    text = '- wrong: "a"\n  right: "x\\n<!-- page 3 -->\\ny"\n  page: 1\n'
    errors = build.parse_corrections(text)[1]
    assert len(errors) == 1 and "page marker" in errors[0]
    # a comment that only looks similar is fine
    assert build.parse_corrections('- wrong: "a"\n  right: "<!-- page 3 --> b"\n  page: 1\n')[1] == []


# ---- corrections of the supplement text (source: si) ----------------------

SI_RAW = ("<!-- page 1 -->\n\n# Supplementary information\n\n<!-- page 2 -->\n\n"
          "Supplementary tcxt of the synthetic fixture paper.\n")
SI_CORRECTED = SI_RAW.replace("tcxt", "text")
SI_ENTRY = '- wrong: "Supplementary tcxt of"\n  right: "Supplementary text of"\n  page: 2\n  source: si\n'


def si_path(root):
    return folder(root) / f"{FOLDER}.si.lite.md"


def test_source_defaults_to_main_and_accepts_si():
    entries, errors = build.parse_corrections(YAML + SI_ENTRY)
    assert errors == [] and [e["source"] for e in entries] == ["main", "si"]
    assert build.of_source(entries) == entries[:1] and build.of_source(entries, si=True) == entries[1:]
    assert build.parse_corrections('- wrong: "a"\n  right: "b"\n  page: 1\n  source: main\n')[1] == []
    errors = build.parse_corrections('- wrong: "a"\n  right: "b"\n  page: 1\n  source: appendix\n')[1]
    assert any("source must be one of main, si" in e for e in errors)


def test_the_same_page_number_means_the_main_or_the_si_page_by_source(root):
    # both fixture entries are on page 2: each applies to its own text only
    assert build.corrected_lite(root, FOLDER)[0][-1] == CORRECTED
    assert build.corrected_lite(root, FOLDER, si=True)[0][-1] == SI_CORRECTED
    set_yaml(root, YAML)  # no SI entry: the SI rebuild is the raw text
    assert build.corrected_lite(root, FOLDER, si=True)[0][-1] == SI_RAW


def test_an_si_correction_is_applied_on_rebuild(root):
    si_path(root).write_bytes(SI_RAW.encode("utf-8"))
    assert any("differs from a rebuild" in e and ".si.lite.md" in e for e in check.check(root)[0])
    assert build.rebuild_lite(root, FOLDER, si=True)[0] == "written"
    assert read(si_path(root)) == SI_CORRECTED
    assert build.rebuild_lite(root, FOLDER, si=True)[0] == "unchanged"
    assert check.check(root)[0] == []
    assert "Supplementary tcxt" in read(folder(root) / "assets" / "ocr.si.json")  # raw OCR untouched


def test_an_unmatched_si_correction_blocks_the_si_rebuild_only(root):
    set_yaml(root, YAML + SI_ENTRY.replace("Supplementary tcxt of", "Supplementary zzzz of"))
    status, details = build.rebuild_lite(root, FOLDER, si=True)
    assert status == "corrections" and "SI page 2" in details[0] and "not found on the page" in details[0]
    assert build.rebuild_lite(root, FOLDER)[0] == "unchanged"
    assert any("not found on the page" in e for e in check.check(root)[0])


def test_retracting_an_si_correction_needs_force(root):
    set_yaml(root, YAML)
    status, details = build.rebuild_lite(root, FOLDER, si=True)
    assert status == "differs" and "--force" in details[-1]
    assert build.rebuild_lite(root, FOLDER, si=True, force=True)[0] == "forced"
    assert read(si_path(root)) == SI_RAW
    assert check.check(root)[0] == []


def test_an_si_correction_without_an_si_text_is_an_error(root):
    si_path(root).unlink()
    errors = [e for e in check.check(root)[0] if e.kind == "correction"]
    assert len(errors) == 1 and "source: si" in errors[0] and f"no {FOLDER}.si.lite.md" in errors[0]


def test_the_si_heuristic_runs_without_ocr_si_json(root):
    (folder(root) / "assets" / "ocr.si.json").unlink()
    assert check.check(root)[0] == []  # the committed SI text carries the correction
    si_path(root).write_bytes(SI_RAW.encode("utf-8"))
    errors = check.check(root)[0]
    assert len(errors) == 1 and "SI page 2" in errors[0] and "not applied" in errors[0]
    assert errors[0].kind == check.KIND_CORRECTION_STALE
