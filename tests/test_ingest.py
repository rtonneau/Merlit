"""The ingest steps on the fixture, with no Mistral call: a loose PDF is converted
from the fixture's saved OCR response (--from-json), a card is written, INDEX.md
and library.bib are built, and the check passes."""
import importlib.util
import re
import shutil
from pathlib import Path

import pytest

TESTS = Path(__file__).resolve().parent
FIXTURE = TESTS / "fixture"
TOOLS = TESTS.parent / "tools"
SKILL = TESTS.parent / ".claude" / "skills" / "ingest-papers"


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


check = load("check", TOOLS / "base" / "check.py")
build = load("build", TOOLS / "base" / "build.py")
converter = load("mistral_ocr", TOOLS / "ocr" / "mistral-ocr.py")
scan = load("scan", SKILL / "scan.py")

SAVED_OCR = FIXTURE / "papers" / "2099_Testauthor_synthetic_paper" / "assets" / "ocr.json"
NEW = "2098_Newauthor_ingested_paper"
CARD = f"""---
key: Newauthor_2098
title: "An ingested paper for testing the ingest steps"
authors: [Newauthor A.]
year: 2098
journal: "Journal of Fixtures"
doi: none
topic: PFAS
tags: [pfas, flash, electron-beam]
type: article
---

## One-line summary
Synthetic card written by the ingest test.

## Known issues
none spotted
"""


@pytest.fixture
def root(tmp_path):
    dst = tmp_path / "base"
    shutil.copytree(FIXTURE, dst)
    return dst


def convert(root, name=NEW):
    """Run the converter on a loose papers/<name>.pdf from the saved response."""
    code = converter.main([str(root / "papers" / f"{name}.pdf"), "--from-json", str(SAVED_OCR),
                           "--no-rename", "--no-resolve", "--no-color"])
    assert code == 0
    return root / "papers" / name


def test_convert_writes_flat_folder_with_markers(root):
    folder = convert(root)
    lite = (folder / f"{NEW}.lite.md").read_text(encoding="utf-8")
    assert re.findall(r"^<!-- page (\d+) -->$", lite, re.M) == ["1", "2"]
    assert (folder / "assets" / "ocr.json").is_file()
    assert not (root / "UHDR").exists() and not (root / "PFAS").exists()


def test_ingested_paper_passes_check(root):
    folder = convert(root)
    (folder / "card.md").write_text(CARD, encoding="utf-8")
    build.main(["build.py", "index", str(root)])
    build.main(["build.py", "bib", str(root)])
    errors, n = check.check(root)
    assert errors == [] and n == 2
    index = (root / "INDEX.md").read_text(encoding="utf-8")
    assert "[@Newauthor_2098]" in index and "| PFAS |" in index
    assert "@" in (root / "library.bib").read_text(encoding="utf-8") and "Newauthor_2098" in (
        root / "library.bib").read_text(encoding="utf-8")


def test_check_fails_without_regenerated_index(root):
    folder = convert(root)
    (folder / "card.md").write_text(CARD, encoding="utf-8")
    errors, _ = check.check(root)
    assert any("INDEX.md" in e for e in errors)


def test_scan_lists_loose_pdfs_in_papers(root, capsys):
    (root / "papers" / "loose.pdf").write_bytes(b"%PDF-1.4\n")
    (root / "papers" / NEW).mkdir()
    (root / "papers" / NEW / "inside.pdf").write_bytes(b"%PDF-1.4\n")
    found = scan.loose_pdfs(root, [])
    assert [p.name for p in found] == ["loose.pdf"]
    assert scan.loose_pdfs(root, ["papers/loose.pdf"]) == found
    assert scan.loose_pdfs(root, ["papers/missing.pdf"]) == []
    capsys.readouterr()


def test_scan_backfill_lists_folders_without_card(root):
    nocard = root / "papers" / NEW
    nocard.mkdir()
    (nocard / f"{NEW}.lite.md").write_text("<!-- page 1 -->\n\nx\n", encoding="utf-8")
    assert [p.name for p in scan.needs_backfill(root)] == [NEW]
