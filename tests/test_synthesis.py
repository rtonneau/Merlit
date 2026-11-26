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
KEY = "Testauthor_2099"

RECORDS = """schema_version: 2
records:
  - id: Testauthor_2099#finding-1
    type: finding
    page: 1
    statement: "A verified statement."
    verified: {date: 2026-11-24, page: 1}
  - id: Testauthor_2099#finding-2
    type: finding
    page: 2
    statement: "An unverified statement."
"""

PAGE = """---
tag: flash
question: "A test question"
---

{body}
"""


@pytest.fixture
def root(tmp_path):
    dst = tmp_path / "base"
    shutil.copytree(FIXTURE, dst)
    (dst / PAPER / "records.yaml").write_text(RECORDS, encoding="utf-8")
    (dst / "synthesis").mkdir()
    return dst


def write(root, body, name="flash_test-question.md", raw=False):
    f = root / "synthesis" / name
    f.write_text(body if raw else PAGE.format(body=body), encoding="utf-8")
    return f


def messages(root):
    errors, _ = check.check(root)
    # the fixture has records.yaml but no records.sql/sqlite: only the synthesis and records errors matter here
    return [str(e) for e in errors if e.kind in ("synthesis", "records")]


@pytest.mark.parametrize("body", [
    f"Claim [@{KEY}#finding-1].",
    f"Claim [@{KEY}#finding-2, unverified].",
    f"Claim [@{KEY}, PDF p. 2, §Results].",
    f"Claim [@{KEY}, card, §Key findings].",
    f"Claim [@{KEY}, card].",
    "Examples in code are ignored: `[@Nobody_1999#rate-1]`.\n\n```\n[@Nobody_1999]\n```",
])
def test_valid_citations(root, body):
    write(root, body)
    assert messages(root) == []


def test_no_synthesis_dir_is_valid(root):
    shutil.rmtree(root / "synthesis")
    assert messages(root) == []


def test_readme_ignored(root):
    write(root, "[@Nobody_1999#rate-1]", name="README.md", raw=True)
    assert messages(root) == []


@pytest.mark.parametrize("body, want", [
    (f"[@{KEY}#finding-9]", "does not exist"),
    (f"[@{KEY}#finding-2]", "unverified"),
    (f"[@{KEY}#finding-1, unverified]", "record is verified"),
    (f"[@{KEY}#finding-2, probably]", "unverified"),
    ("[@Nobody_1999#finding-1]", "no paper with card key"),
    (f"[@{KEY}]", "say where"),
    (f"[@{KEY}, PDF p. 7]", "no '<!-- page 7 -->' marker"),
    (f"[@{KEY}, somewhere]", "bad location"),
    (f"[@{KEY}#finding-1", "malformed"),
    ("[@]", "malformed"),
])
def test_bad_citations(root, body, want):
    write(root, f"Claim {body}.")
    errors = messages(root)
    assert len(errors) == 1 and want in errors[0], errors


def test_record_in_paper_without_records(root):
    (root / PAPER / "records.yaml").unlink()
    write(root, f"[@{KEY}#finding-1]")
    assert any("does not exist" in e for e in messages(root))


def test_bad_name(root):
    write(root, "text", name="oxygen.md")
    assert any("bad name" in e for e in messages(root))
    write(root, "text", name="pfas_Bad_Slug.md")
    assert any("pfas_Bad_Slug.md: bad name" in e for e in messages(root))
    write(root, "text", name="UHDR_old-topic.md")
    assert any("UHDR_old-topic.md: bad name" in e for e in messages(root))


def test_prefix_must_be_a_tag(root):
    write(root, "text", name="nope_a-question.md")
    assert any("prefix 'nope' is not a tag" in e for e in messages(root))
    write(root, "text", name="geant4-dna_a-question.md")
    assert not any("geant4-dna_a-question.md: name prefix" in e for e in messages(root))


def test_frontmatter_errors(root):
    write(root, "no frontmatter", raw=True)
    assert any("no frontmatter" in e for e in messages(root))
    write(root, "---\ntag: flash\n---\ntext\n", raw=True)
    assert any("missing frontmatter field 'question'" in e for e in messages(root))
    write(root, "---\ntag: pfas\nquestion: q\n---\ntext\n", raw=True)
    assert any("does not match the file name prefix" in e for e in messages(root))
    write(root, "---\ntopic: flash\nquestion: q\n---\ntext\n", raw=True)
    msgs = messages(root)
    assert any("obsolete field 'topic'" in e for e in msgs) and any("missing frontmatter field 'tag'" in e for e in msgs)


def test_repository_pages_pass():
    errors, _ = check.check(TESTS.parent)
    assert [e for e in errors if e.kind == "synthesis"] == []


@pytest.mark.parametrize("body", [
    f"Claim [@{KEY}, SI p. 2].",
    f"Claim [@{KEY}, SI p. 1, §Table S1].",
])
def test_valid_si_citations(root, body):
    write(root, body)
    assert messages(root) == []


@pytest.mark.parametrize("body, want", [
    (f"[@{KEY}, SI p. 9]", "the .si.lite.md has no '<!-- page 9 -->' marker"),
    (f"[@{KEY}, SI 2]", "bad location"),
])
def test_bad_si_citations(root, body, want):
    write(root, f"Claim {body}.")
    errors = messages(root)
    assert len(errors) == 1 and want in errors[0], errors


def test_si_citation_in_a_paper_without_si_text(root):
    (root / PAPER / "2099_Testauthor_synthetic_paper.si.lite.md").unlink()
    write(root, f"Claim [@{KEY}, SI p. 1].")
    assert any("has no SI text" in e for e in messages(root))
