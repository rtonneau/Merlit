"""Page markers: mdtrim.py and the converter (mistral-ocr.py, both kept until ticket 23 and ported to
crates/core/src/mdtrim.rs and lite.rs, whose unit tests port the cases here). The rebuild (`literarthur
build lite`, formerly build.py lite) is tested in crates/cli/tests/build_lite.rs, and the marker checks
(formerly check.py's, the "check" cases here) in crates/cli/tests/check.rs; both list the cases moved there."""
import importlib.util
import sys
from pathlib import Path

import pytest

TESTS = Path(__file__).resolve().parent
TOOLS = TESTS.parent / "tools"
sys.path.insert(0, str(TOOLS / "ocr"))
import mdtrim  # noqa: E402


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


converter = load("mistral_ocr", TOOLS / "ocr" / "mistral-ocr.py")


class Quiet:
    """Stand-in for the converter's terminal UI: keeps its warnings."""

    def __init__(self):
        self.warnings = []

    def warn(self, text):
        self.warnings.append(text)

    def ok(self, text):
        pass

    plan = status = error = ok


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


# ---- supplement (SI) text -------------------------------------------------

def test_ocr_si_json_is_never_tracked_by_git():
    ignore = (TESTS.parent / ".gitignore").read_text(encoding="utf-8").splitlines()
    assert "ocr.si.json" in ignore and "!tests/fixture/papers/*/assets/ocr.si.json" in ignore
