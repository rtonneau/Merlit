"""check.py's corrections check: corrections.yaml unparsable, unmatched, ambiguous or not applied. It
runs `literarthur corrections-check` (crates/cli/src/build/lite.rs) until check.py is ported (ticket 22);
these tests cover check.py's side of it (the messages and the Failure kinds tasks.py reads). The file
format, applying and the rebuild (`literarthur build lite`, formerly build.py lite) are tested in
crates/core/src/corrections.rs and crates/cli/tests/build_lite.rs, which list the cases moved there."""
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

FOLDER = "2099_Testauthor_synthetic_paper"
PAPER = f"papers/{FOLDER}"
CORRECTED = (
    "<!-- page 1 -->\n\n# Synthetic paper\n\n<!-- page 2 -->\n\nBody text of the synthetic fixture paper.\n"
)
RAW = CORRECTED.replace("Body text", "Body tcxt")
YAML = '- wrong: "Body tcxt of"\n  right: "Body text of"\n  page: 2\n'
SI_RAW = ("<!-- page 1 -->\n\n# Supplementary information\n\n<!-- page 2 -->\n\n"
          "Supplementary tcxt of the synthetic fixture paper.\n")


@pytest.fixture
def root(tmp_path):
    dst = tmp_path / "base"
    shutil.copytree(FIXTURE, dst)
    return dst


def folder(root):
    return root / PAPER


def lite_path(root):
    return folder(root) / f"{FOLDER}.lite.md"


def si_path(root):
    return folder(root) / f"{FOLDER}.si.lite.md"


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
    assert any("differs from a rebuild" in e and f"`literarthur build lite {FOLDER}`" in e for e in errors)
    assert [e.kind for e in errors] == [check.KIND_CORRECTION_STALE]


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


# ---- corrections of the supplement text (source: si) ----------------------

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


# ---- the call -------------------------------------------------------------

def test_a_check_that_cannot_run_is_a_failure(root, monkeypatch):
    (folder(root) / "corrections.yaml").write_bytes(b'- wrong: "\xff"\n')  # not UTF-8: the command stops
    errors = [e for e in check.check(root)[0] if e.paper == FOLDER]
    assert len(errors) == 1 and errors[0].kind == "correction", errors
    assert "corrections not checked: `literarthur corrections-check` failed" in errors[0] and "not UTF-8" in errors[0]
    monkeypatch.setenv("LITERARTHUR_BIN", str(root / "no-such-literarthur"))
    errors = [e for e in check.check(root)[0] if e.paper == FOLDER]
    assert len(errors) == 1 and "corrections not checked" in errors[0], errors
    assert errors[0].kind == "tooling" and "install.ps1" in errors[0], errors


def test_a_paper_without_corrections_is_not_checked(root, monkeypatch):
    (folder(root) / "corrections.yaml").unlink()
    monkeypatch.setenv("LITERARTHUR_BIN", str(root / "no-such-literarthur"))  # the command is never run
    assert check.check(root)[0] == []
