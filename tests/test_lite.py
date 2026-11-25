import importlib.util
import json
import shutil
import sys
from pathlib import Path

import pytest

TESTS = Path(__file__).resolve().parent
FIXTURE = TESTS / "fixture"
TOOLS = TESTS.parent / "tools"
sys.path.insert(0, str(TOOLS / "ocr"))
import mdtrim  # noqa: E402


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


check = load("check", TOOLS / "base" / "check.py")
build = load("build", TOOLS / "base" / "build.py")
settings = build.settings


def set_store(root, store):
    """Write the machine settings of a test repo root with its pdf_store (None: no file)."""
    path = settings.settings_path(root)
    if store is None:
        path.unlink(missing_ok=True)
        return
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(f"pdf_store = '{Path(store).as_posix()}'\n", encoding="utf-8")
converter = load("mistral_ocr", TOOLS / "ocr" / "mistral-ocr.py")

FOLDER = "2099_Testauthor_synthetic_paper"
PAPER = f"papers/{FOLDER}"
FIXTURE_LITE = (
    "<!-- page 1 -->\n\n# Synthetic paper\n\n<!-- page 2 -->\n\nBody text of the synthetic fixture paper.\n"
)


@pytest.fixture
def root(tmp_path):
    dst = tmp_path / "base"
    shutil.copytree(FIXTURE, dst)
    return dst


def lite_path(root):
    return root / PAPER / f"{FOLDER}.lite.md"


def read(path):
    return path.read_bytes().decode("utf-8")


def pages(*texts, first=0):
    return {"pages": [{"index": first + i, "markdown": t, "images": [], "tables": []}
                      for i, t in enumerate(texts)]}


# ---- mdtrim ---------------------------------------------------------------

def test_marker_and_strip_markers():
    assert mdtrim.page_marker(7) == "<!-- page 7 -->"
    assert mdtrim.is_marker("<!-- page 12 -->") and not mdtrim.is_marker("<!-- page x -->")
    text = "<!-- page 1 -->\n\nA\n\n<!-- page 2 -->\n\nB\n"
    assert mdtrim.strip_markers(text) == "A\n\nB\n"


def test_markers_do_not_count_toward_the_back_matter_threshold():
    body = [f"line {i}" for i in range(10)]
    plain = body + ["## Acknowledgements", "thanks"]
    marked = []
    for i, ln in enumerate(plain):
        marked += [f"<!-- page {i + 1} -->", "", ln]  # markers triple the line count
    keep_plain, cut_plain = mdtrim.strip_back_matter(plain)
    keep_marked, cut_marked = mdtrim.strip_back_matter(marked)
    assert cut_plain == cut_marked == ["## Acknowledgements"]
    assert [ln for ln in keep_marked if not mdtrim.is_marker(ln) and ln] == keep_plain


def test_cut_keeps_the_marker_of_the_page_the_text_resumes_on():
    body = "\n".join(f"line {i}" for i in range(8))
    text = (f"<!-- page 1 -->\n\n{body}\n\n<!-- page 2 -->\n\nmore\n\n## Acknowledgements\n\nthanks\n\n"
            "<!-- page 3 -->\n\n## Appendix A\n\nextra\n")
    out = mdtrim.trim(text)[0]
    assert "thanks" not in out
    assert out.index("<!-- page 3 -->") < out.index("## Appendix A")
    assert out.count("<!-- page 2 -->") == 1


def test_trim_matches_the_old_output_apart_from_markers():
    pages_ = ["# T\n\nl1\nl2\nl3", "l4\nl5\nl6", "## Acknowledgements\n\nthanks"]
    plain = "\n\n".join(pages_)
    marked = "\n\n".join(f"<!-- page {i + 1} -->\n\n{t}" for i, t in enumerate(pages_))
    assert "Acknowledgements" not in mdtrim.trim(plain)[0]
    assert mdtrim.strip_markers(mdtrim.trim(marked)[0]) == mdtrim.trim(plain)[0]


# ---- converter ------------------------------------------------------------

def test_assemble_pages_uses_one_based_pdf_page_index():
    conv = converter.Conversion()
    text = converter.assemble_pages(pages("first", "second", first=4), conv, build._Quiet())
    assert text == "<!-- page 5 -->\n\nfirst\n\n<!-- page 6 -->\n\nsecond"


def test_references_section_ignores_markers_and_keeps_the_page_it_runs_into():
    doc = pages("# Intro\n\nbody", "## References\n\n[1] Doe A. First.", "[2] Roe B. Second.\n\n## Appendix\n\nextra")
    conv = converter.convert(doc, build._Quiet())
    assert [n for n, _ in conv.references] == [1, 2]
    assert all("page" not in t for _, t in conv.references)
    md = conv.markdown
    assert md.index("<!-- page 3 -->") < md.index("## Appendix")
    assert md.count("<!-- page 3 -->") == 1


def test_full_markdown_copy_has_no_markers():
    assert "<!--" not in converter.from_originals("<!-- page 1 -->\n\n![a](assets/x.jpeg)\n")


# ---- rebuild --------------------------------------------------------------

def test_fixture_lite_equals_a_rebuild_from_its_ocr_json():
    doc = json.loads((FIXTURE / PAPER / "assets" / "ocr.json").read_text(encoding="utf-8"))
    raw = build.lite_text(doc)[0]
    assert raw == FIXTURE_LITE.replace("Body text", "Body tcxt")  # the planted OCR error, fixed by corrections.yaml
    assert build.corrected_lite(FIXTURE, FOLDER)[0][-1] == FIXTURE_LITE
    assert read(FIXTURE / PAPER / f"{FOLDER}.lite.md") == FIXTURE_LITE


def test_rebuild_inserts_markers_into_a_marker_free_text(root):
    lite_path(root).write_bytes(mdtrim.strip_markers(FIXTURE_LITE).encode("utf-8"))
    assert build.rebuild_lite(root, FOLDER)[0] == "written"
    assert read(lite_path(root)) == FIXTURE_LITE
    assert build.rebuild_lite(root, FOLDER)[0] == "unchanged"


def test_rebuild_refuses_to_change_other_text(root):
    changed = FIXTURE_LITE.replace("Body text", "Edited text")
    lite_path(root).write_bytes(changed.encode("utf-8"))
    status, details = build.rebuild_lite(root, FOLDER)
    assert status == "differs" and "differs apart from page markers" in details[0]
    assert read(lite_path(root)) == changed


def test_rebuild_falls_back_to_the_store_copy(root, tmp_path, monkeypatch):
    store = tmp_path / "store" / PAPER / "assets"
    store.mkdir(parents=True)
    shutil.move(str(root / PAPER / "assets" / "ocr.json"), str(store / "ocr.json"))
    lite_path(root).write_bytes(mdtrim.strip_markers(FIXTURE_LITE).encode("utf-8"))
    set_store(root, tmp_path / "store")
    assert build.rebuild_lite(root, FOLDER)[0] == "written"
    set_store(root, None)
    (store / "ocr.json").unlink()
    assert build.rebuild_lite(root, FOLDER)[0] == "skipped"


def test_lite_command_all(root, capsys):
    lite_path(root).write_bytes(mdtrim.strip_markers(FIXTURE_LITE).encode("utf-8"))
    assert build.main(["build.py", "lite", "--all", str(root)]) == 0
    assert "1 written" in capsys.readouterr().out
    assert build.main(["build.py", "lite", FOLDER, str(root)]) == 0
    lite_path(root).write_bytes(b"Something else\n")
    assert build.main(["build.py", "lite", "--all", str(root)]) == 1


# ---- check ----------------------------------------------------------------

def check_with(root, text):
    (root / PAPER / "corrections.yaml").unlink(missing_ok=True)  # these tests are about markers only
    lite_path(root).write_bytes(text.encode("utf-8"))
    return check.check(root)[0]


def test_check_accepts_the_fixture_markers(root):
    assert check.check(root)[0] == []


def test_check_requires_markers(root):
    errors = check_with(root, "# Synthetic paper\n\nBody.\n")
    assert any("no page markers" in e for e in errors)


@pytest.mark.parametrize("pages_", [(2, 2), (3, 2), (1, 5, 4)])
def test_check_requires_strictly_increasing_markers(root, pages_):
    text = "".join(f"<!-- page {n} -->\n\ntext\n\n" for n in pages_)
    assert any("strictly increasing" in e for e in check_with(root, text))


def test_check_allows_gaps_and_rejects_malformed_markers(root):
    assert check_with(root, "<!-- page 1 -->\n\na\n\n<!-- page 9 -->\n\nb\n") == []
    assert any("malformed" in e for e in check_with(root, "<!-- page one -->\n\na\n"))
    assert any("PDF page indexes start at 1" in e for e in check_with(root, "<!-- page 0 -->\n\na\n"))


# ---- supplement (SI) text -------------------------------------------------

FIXTURE_SI_LITE = (
    "<!-- page 1 -->\n\n# Supplementary information\n\n<!-- page 2 -->\n\n"
    "Supplementary text of the synthetic fixture paper.\n"
)


def si_path(root):
    return root / PAPER / f"{FOLDER}.si.lite.md"


def test_fixture_si_lite_equals_a_rebuild_from_its_ocr_si_json():
    doc = json.loads((FIXTURE / PAPER / "assets" / "ocr.si.json").read_text(encoding="utf-8"))
    raw = build.lite_text(doc)[0]
    assert raw == FIXTURE_SI_LITE.replace("Supplementary text", "Supplementary tcxt")  # planted OCR error
    assert build.corrected_lite(FIXTURE, FOLDER, si=True)[0][-1] == FIXTURE_SI_LITE  # fixed by `source: si`
    assert read(si_path(FIXTURE)) == FIXTURE_SI_LITE


def test_si_rebuild_inserts_markers_and_applies_its_correction(root):
    si_path(root).write_bytes(mdtrim.strip_markers(FIXTURE_SI_LITE).encode("utf-8"))
    assert build.rebuild_lite(root, FOLDER, si=True)[0] == "written"
    assert read(si_path(root)) == FIXTURE_SI_LITE
    assert build.rebuild_lite(root, FOLDER, si=True)[0] == "unchanged"
    # the main text is a separate target: its corrections do not touch the SI and vice versa
    assert build.rebuild_lite(root, FOLDER)[0] == "unchanged"
    assert "Body text" in read(lite_path(root)) and "Supplementary" not in read(lite_path(root))


def test_si_rebuild_refuses_to_change_other_text(root):
    changed = FIXTURE_SI_LITE.replace("synthetic", "edited")
    si_path(root).write_bytes(changed.encode("utf-8"))
    status, details = build.rebuild_lite(root, FOLDER, si=True)
    assert status == "differs" and "differs apart from page markers" in details[0]
    assert read(si_path(root)) == changed


def test_si_text_is_created_from_the_ocr_response(root):
    si_path(root).unlink()
    assert build.rebuild_lite(root, FOLDER, si=True)[0] == "written"
    assert read(si_path(root)) == FIXTURE_SI_LITE


def test_si_falls_back_to_the_store_copy(root, tmp_path, monkeypatch):
    store = tmp_path / "store" / PAPER / "assets"
    store.mkdir(parents=True)
    shutil.move(str(root / PAPER / "assets" / "ocr.si.json"), str(store / "ocr.si.json"))
    si_path(root).write_bytes(mdtrim.strip_markers(FIXTURE_SI_LITE).encode("utf-8"))
    set_store(root, tmp_path / "store")
    assert build.rebuild_lite(root, FOLDER, si=True)[0] == "written"
    set_store(root, None)
    (store / "ocr.si.json").unlink()
    status, details = build.rebuild_lite(root, FOLDER, si=True)
    assert status == "skipped" and "ocr.si.json" in details[0]


def test_lite_command_rebuilds_the_si_on_its_own_line(root, capsys):
    si_path(root).write_bytes(mdtrim.strip_markers(FIXTURE_SI_LITE).encode("utf-8"))
    assert build.main(["build.py", "lite", "--all", str(root)]) == 0
    out = capsys.readouterr().out
    assert f"written   {FOLDER} (SI)" in out and f"unchanged {FOLDER}\n" in out
    assert read(si_path(root)) == FIXTURE_SI_LITE


def test_a_paper_without_si_is_built_as_before(root, capsys):
    si_path(root).unlink()
    (root / PAPER / "assets" / "ocr.si.json").unlink()
    (root / PAPER / "corrections.yaml").write_bytes(
        b'- wrong: "Body tcxt of"\n  right: "Body text of"\n  page: 2\n')
    assert build.main(["build.py", "lite", "--all", str(root)]) == 0
    out = capsys.readouterr().out
    assert "(SI)" not in out and "1 unchanged (1 papers)" in out
    assert check.check(root)[0] == []


def test_check_validates_the_si_markers(root):
    assert check.check(root)[0] == []
    si_path(root).write_bytes(b"# Supplementary\n\nno markers\n")
    errors = check.check(root)[0]
    assert any("no page markers" in e and ".si.lite.md" in e for e in errors)
    si_path(root).write_bytes(b"<!-- page 2 -->\n\na\n\n<!-- page 2 -->\n\nb\n")
    assert any("strictly increasing" in e and ".si.lite.md" in e for e in check.check(root)[0])


def test_check_wants_the_si_named_after_the_folder(root):
    si_path(root).rename(root / PAPER / "other.si.lite.md")
    assert any("must be named" in e and "other.si.lite.md" in e for e in check.check(root)[0])


def test_ocr_si_json_is_never_tracked_by_git():
    ignore = (TESTS.parent / ".gitignore").read_text(encoding="utf-8").splitlines()
    assert "ocr.si.json" in ignore and "!tests/fixture/papers/*/assets/ocr.si.json" in ignore
