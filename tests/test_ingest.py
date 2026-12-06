"""The ingest steps on the fixture, with no Mistral call: a loose PDF is converted
from the fixture's saved OCR response (--from-json), a card is written, INDEX.md
and library.bib are built, and the check passes."""
import importlib.util
import json
import re
import shutil
import subprocess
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


tasks = load("tasks", TOOLS / "base" / "tasks.py")
converter = load("mistral_ocr", TOOLS / "ocr" / "mistral-ocr.py")
scan = load("scan", SKILL / "scan.py")

SAVED_OCR = FIXTURE / "papers" / "2099_Testauthor_synthetic_paper" / "assets" / "ocr.json"
NEW = "2098_Newauthor_ingested_paper"
CARD = f"""---
key: Newauthor_2098
title: "An ingested paper for testing the ingest steps"
authors: [Newauthor A.]
year: 2098
added: 2026-11-25
journal: "Journal of Fixtures"
doi: none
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


def check(root):
    """`literarthur check --json` on the test root: (the error messages, the number of papers)."""
    run = subprocess.run([tasks.literarthur_bin(), "--root", str(root), "check", "--json"], capture_output=True)
    assert run.returncode in (0, 1), run.stderr
    found = json.loads(run.stdout.decode("utf-8"))
    return [e["message"] for e in found["errors"]], found["papers"]


def build_lite(root, folder):
    """The stdout of `literarthur build lite <folder>` on the test root."""
    run = subprocess.run([tasks.literarthur_bin(), "--root", str(root), "build", "lite", folder],
                         capture_output=True, encoding="utf-8")
    assert run.stderr == "", run.stderr
    return run.stdout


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
    for kind in ("index", "bib"):
        run = subprocess.run([tasks.literarthur_bin(), "--root", str(root), "build", kind], capture_output=True, text=True)
        assert run.returncode == 0, run.stderr
    errors, n = check(root)
    assert errors == [] and n == 2
    index = (root / "INDEX.md").read_text(encoding="utf-8")
    assert "[@Newauthor_2098]" in index and "| pfas, flash, electron-beam |" in index
    assert "@" in (root / "library.bib").read_text(encoding="utf-8") and "Newauthor_2098" in (
        root / "library.bib").read_text(encoding="utf-8")


def test_check_fails_without_regenerated_index(root):
    folder = convert(root)
    (folder / "card.md").write_text(CARD, encoding="utf-8")
    errors, _ = check(root)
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


# ---- supplement (SI) ingest

PAPER = "2099_Testauthor_synthetic_paper"
SI_JSON = FIXTURE / "papers" / PAPER / "assets" / "ocr.si.json"


def si_root(root):
    """A copy of the fixture whose paper has no SI text yet, and a loose SI PDF in its folder."""
    folder = root / "papers" / PAPER
    (folder / f"{PAPER}.si.lite.md").unlink()
    (folder / "assets" / "ocr.si.json").unlink()
    (folder / "supplement.pdf").write_bytes(b"%PDF-1.4\n")
    return folder


def convert_si(args, *extra):
    return converter.main(["--si", *map(str, args), *map(str, extra), "--no-color"])


def test_scan_lists_si_separately(root, capsys):
    folder = si_root(root)
    (root / "papers" / "loose.pdf").write_bytes(b"%PDF-1.4\n")
    (folder / "not_to_use").mkdir()
    (folder / "not_to_use" / "main.pdf").write_bytes(b"%PDF-1.4\n")
    assert [p.name for p in scan.loose_pdfs(root, [])] == ["loose.pdf"]
    assert [p.name for p in scan.si_pdfs(root, [])] == ["supplement.pdf"]
    assert [p.name for p in scan.si_pdfs(root, [f"papers/{PAPER}/supplement.pdf"])] == ["supplement.pdf"]
    assert scan.loose_pdfs(root, [f"papers/{PAPER}/supplement.pdf"]) == []
    assert scan.main(["--root", str(root)]) == 0
    out = capsys.readouterr().out
    assert "Loose papers" in out and "Supplements" in out
    assert out.index("Loose papers") < out.index("loose.pdf") < out.index("Supplements") < out.index("supplement.pdf")
    assert "USD" in out.split("Supplements")[1]


def test_si_from_json_matches_build_lite(root):
    folder = si_root(root)
    main_before = (folder / f"{PAPER}.lite.md").read_bytes()
    assert convert_si([folder / "supplement.pdf"], "--from-json", SI_JSON) == 0
    assert (folder / "assets" / "ocr.si.json").read_text(encoding="utf-8") == SI_JSON.read_text(encoding="utf-8")
    si = (folder / f"{PAPER}.si.lite.md").read_text(encoding="utf-8")
    assert re.findall(r"^<!-- page (\d+) -->$", si, re.M) == ["1", "2"]
    assert (folder / f"{PAPER}.lite.md").read_bytes() == main_before
    assert (folder / "assets" / "ocr.json").is_file() and folder.name == PAPER
    # exactly what `literarthur build lite` rebuilds (the fixture's SI correction aside: it would apply it)
    (folder / "corrections.yaml").unlink()
    assert f"unchanged {PAPER} (SI)\n" in build_lite(root, PAPER)
    assert (folder / f"{PAPER}.si.lite.md").read_text(encoding="utf-8") == si
    errors, _ = check(root)
    assert errors == []


def test_si_refuses_overwrite_without_force(root):
    folder = si_root(root)
    assert convert_si([folder / "supplement.pdf"], "--from-json", SI_JSON) == 0
    assert convert_si([folder / "supplement.pdf"], "--from-json", SI_JSON) == 1
    assert convert_si([folder / "supplement.pdf"], "--from-json", SI_JSON, "--force") == 0
    assert convert_si([folder / "supplement.pdf"]) == 0  # already done: no API call


def test_si_dry_run_writes_nothing(root, capsys):
    folder = si_root(root)
    assert convert_si([folder / "supplement.pdf"], "--dry-run") == 0
    out = capsys.readouterr().out
    assert "si.lite.md" in out and "ocr.si.json" in out and "supplement.pdf" in out
    assert not (folder / f"{PAPER}.si.lite.md").exists()
    assert not (folder / "assets" / "ocr.si.json").exists()
    assert (folder / "supplement.pdf").is_file()


def test_si_needs_existing_paper_folder(root):
    (root / "papers" / "loose.pdf").write_bytes(b"%PDF-1.4\n")
    assert convert_si([root / "papers" / "loose.pdf"], "--dry-run") == 1


def test_si_pdf_in_not_to_use_finds_folder(root):
    folder = si_root(root)
    (folder / "not_to_use").mkdir()
    pdf = folder / "not_to_use" / "supplement.pdf"
    (folder / "supplement.pdf").rename(pdf)
    assert convert_si([pdf], "--from-json", SI_JSON) == 0
    assert (folder / f"{PAPER}.si.lite.md").is_file()


def test_si_figures_get_si_prefix_and_match_build_lite(root, tmp_path):
    import base64
    import json
    folder = si_root(root)
    (folder / "corrections.yaml").unlink()
    main_figure = folder / "assets" / "img-0.jpeg"
    main_figure.write_bytes(b"MAIN FIGURE")
    blob = "data:image/jpeg;base64," + base64.b64encode(b"SI FIGURE").decode()
    doc = {"pages": [{"index": 0, "markdown": "Fig.\n\n![img-0.jpeg](img-0.jpeg)",
                      "images": [{"id": "img-0.jpeg", "image_base64": blob}], "tables": []}]}
    saved = tmp_path / "si.json"
    saved.write_text(json.dumps(doc), encoding="utf-8")
    assert convert_si([folder / "supplement.pdf"], "--from-json", saved) == 0
    si = (folder / f"{PAPER}.si.lite.md").read_text(encoding="utf-8")
    assert re.findall(r"\]\(([^)]*)\)", si) == ["assets/si-img-0.jpeg"]
    assert (folder / "assets" / "si-img-0.jpeg").read_bytes() == b"SI FIGURE"
    assert main_figure.read_bytes() == b"MAIN FIGURE"
    # the saved response keeps Mistral's own ids; `literarthur build lite` reproduces the converter's text
    # (prefixing the SI's ids, not the main text's: crates/core/src/lite.rs si_figures_get_the_si_prefix)
    assert json.loads((folder / "assets" / "ocr.si.json").read_text(encoding="utf-8")) == doc
    assert f"unchanged {PAPER} (SI)\n" in build_lite(root, PAPER)
    assert (folder / f"{PAPER}.si.lite.md").read_text(encoding="utf-8") == si
