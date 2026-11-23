import importlib.util
import shutil
from pathlib import Path

import pytest

TESTS = Path(__file__).resolve().parent
FIXTURE = TESTS / "fixture"
spec = importlib.util.spec_from_file_location("check", TESTS.parent / "tools" / "base" / "check.py")
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)

PAPER = "papers/2099_Testauthor_synthetic_paper"
LITE = "2099_Testauthor_synthetic_paper.lite.md"


@pytest.fixture
def root(tmp_path):
    dst = tmp_path / "base"
    shutil.copytree(FIXTURE, dst)
    return dst


def paper(root):
    return root / PAPER


def edit_card(root, old, new):
    card = paper(root) / "card.md"
    text = card.read_text(encoding="utf-8")
    assert old in text
    card.write_text(text.replace(old, new), encoding="utf-8")
    return card


def test_fixture_passes():
    errors, n = check.check(FIXTURE)
    assert errors == [] and n == 1


def test_bad_tag(root):
    edit_card(root, "[flash, radiolysis, review]", "[flash, notatag]")
    errors, _ = check.check(root)
    assert any("card.md" in e and "notatag" in e for e in errors)


def test_missing_field(root):
    edit_card(root, "doi: 10.0000/fixture.2099.001\n", "")
    errors, _ = check.check(root)
    assert any("card.md" in e and "missing field 'doi'" in e for e in errors)


def test_duplicate_key(root):
    other = root / "papers" / "2099_Testauthor_copy"
    shutil.copytree(paper(root), other)
    (other / LITE).rename(other / "2099_Testauthor_copy.lite.md")
    errors, _ = check.check(root)
    assert any("duplicate key" in e and "card.md" in e for e in errors)


def test_bad_key_shape(root):
    edit_card(root, "key: Testauthor_2099", "key: testauthor2099")
    errors, _ = check.check(root)
    assert any("card.md" in e and "key shape" in e for e in errors)


def test_misnamed_lite(root):
    (paper(root) / LITE).rename(paper(root) / "wrong_name.lite.md")
    errors, _ = check.check(root)
    assert any(LITE in e for e in errors)


def test_missing_assets(root):
    shutil.rmtree(paper(root) / "assets")
    errors, _ = check.check(root)
    assert any("assets" in e for e in errors)


def test_unknown_topic(root):
    edit_card(root, "topic: UHDR", "topic: NOPE")
    errors, _ = check.check(root)
    assert any("card.md" in e and "unknown topic 'NOPE'" in e for e in errors)


def test_legacy_topic_folder(root):
    (root / "UHDR").mkdir()
    errors, _ = check.check(root)
    assert any("legacy topic folder" in e and "UHDR" in e for e in errors)


def test_paper_folder_outside_papers(root):
    shutil.copytree(paper(root), root / "stray" / "2099_Testauthor_synthetic_paper")
    errors, _ = check.check(root)
    assert any("stray" in e and "outside papers/" in e for e in errors)


def test_topic_level_inside_papers(root):
    nested = root / "papers" / "UHDR"
    nested.mkdir()
    shutil.move(str(paper(root)), str(nested / "2099_Testauthor_synthetic_paper"))
    errors, _ = check.check(root)
    assert any("UHDR" in e and "card.md" in e and "flat" in e for e in errors)


def test_missing_papers_dir(root):
    shutil.rmtree(root / "papers")
    errors, n = check.check(root)
    assert n == 0 and any("missing papers/ directory" in e for e in errors)


def test_main_exit_codes(root, capsys):
    assert check.main(["check.py", str(root)]) == 0
    edit_card(root, "[flash, radiolysis, review]", "[bogus]")
    assert check.main(["check.py", str(root)]) == 1
    assert "card.md" in capsys.readouterr().out
