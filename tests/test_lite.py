"""Page markers: mdtrim.py and the converter (mistral-ocr.py, both kept until ticket 23 and ported to
crates/core/src/mdtrim.rs and lite.rs, whose unit tests port the cases here), and check.py's marker
checks. The rebuild (`literarthur build lite`, formerly build.py lite) is tested in
crates/cli/tests/build_lite.rs, which lists the cases moved there."""
import importlib.util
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
converter = load("mistral_ocr", TOOLS / "ocr" / "mistral-ocr.py")

FOLDER = "2099_Testauthor_synthetic_paper"
PAPER = f"papers/{FOLDER}"


class Quiet:
    """Stand-in for the converter's terminal UI: keeps its warnings."""

    def __init__(self):
        self.warnings = []

    def warn(self, text):
        self.warnings.append(text)

    def ok(self, text):
        pass

    plan = status = error = ok


@pytest.fixture
def root(tmp_path):
    dst = tmp_path / "base"
    shutil.copytree(FIXTURE, dst)
    return dst


def lite_path(root):
    return root / PAPER / f"{FOLDER}.lite.md"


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
    text = converter.assemble_pages(pages("first", "second", first=4), conv, Quiet())
    assert text == "<!-- page 5 -->\n\nfirst\n\n<!-- page 6 -->\n\nsecond"


def test_references_section_ignores_markers_and_keeps_the_page_it_runs_into():
    doc = pages("# Intro\n\nbody", "## References\n\n[1] Doe A. First.", "[2] Roe B. Second.\n\n## Appendix\n\nextra")
    conv = converter.convert(doc, Quiet())
    assert [n for n, _ in conv.references] == [1, 2]
    assert all("page" not in t for _, t in conv.references)
    md = conv.markdown
    assert md.index("<!-- page 3 -->") < md.index("## Appendix")
    assert md.count("<!-- page 3 -->") == 1


def test_full_markdown_copy_has_no_markers():
    assert "<!--" not in converter.from_originals("<!-- page 1 -->\n\n![a](assets/x.jpeg)\n")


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

def si_path(root):
    return root / PAPER / f"{FOLDER}.si.lite.md"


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
