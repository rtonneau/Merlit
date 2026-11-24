import importlib.util
import json
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

TESTS = Path(__file__).resolve().parent
FIXTURE = TESTS / "fixture"
SCRIPT = TESTS.parent / "tools" / "base" / "review.py"
spec = importlib.util.spec_from_file_location("review", SCRIPT)
review = importlib.util.module_from_spec(spec)
spec.loader.exec_module(review)

KEY = "Testauthor_2099"
RECORDS = """schema_version: 1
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
  - id: Testauthor_2099#rate-1
    type: rate
    page: 2
    reaction: "A + B -> C"
    k: {value: 1.5, unit: "M-1 s-1"}
    ph: {value: 7, unit: "pH"}
"""


@pytest.fixture
def root(tmp_path):
    dst = tmp_path / "base"
    shutil.copytree(FIXTURE, dst)
    (dst / "papers/2099_Testauthor_synthetic_paper/records.yaml").write_text(RECORDS, encoding="utf-8")
    return dst


@pytest.fixture
def draft(tmp_path):
    d = tmp_path / "outside" / "draft.md"
    d.parent.mkdir()
    shutil.copy(FIXTURE / "draft.md", d)
    return d


def by_raw(items):
    return {i["raw"]: i for i in items}


def test_extract_forms(draft):
    items = review.extract_citations(draft.read_text(encoding="utf-8"))
    assert [i["raw"] for i in items] == [
        f"[@{KEY}#finding-1]", f"[@{KEY}#finding-2, unverified]", f"[@{KEY}, PDF p. 2, §Results]",
        f"[@{KEY}, card]", f"[@{KEY}, proposed]", f"[@{KEY}#finding-1]", f"[@{KEY}, card]",
        "[@Nobody_1999, card]", f"[@{KEY}#finding-9]", f"[@{KEY}, PDF p. 9]", f"[@{KEY} broken.",
    ]
    a, b, c, d, e = items[:5]
    assert (a["key"], a["record"], a["suffix"], a["line"]) == (KEY, "finding-1", None, 3)
    assert (b["record"], b["suffix"]) == ("finding-2", "unverified")
    assert (c["record"], c["suffix"]) == (None, "PDF p. 2, §Results")
    assert d["suffix"] == "card" and e["suffix"] == "proposed"
    assert a["sentence"] == f"First claim is verified [@{KEY}#finding-1]."
    assert b["sentence"].startswith("Second claim is not")
    assert items[4]["line"] == items[5]["line"] == items[6]["line"] == 5
    assert items[-1]["key"] is None


def test_extract_ignores_code(draft):
    items = review.extract_citations(draft.read_text(encoding="utf-8"))
    assert not any("Nobody_1999#rate-1" in i["raw"] or i["raw"] == "[@Nobody_1999]" for i in items)


def test_resolve_ok(root, draft):
    items = by_raw(review.resolve_citations(draft.read_text(encoding="utf-8"), root))
    rec = items[f"[@{KEY}#finding-1]"]
    assert rec["errors"] == [] and rec["folder"] == "2099_Testauthor_synthetic_paper"
    assert rec["card"].endswith("card.md")
    assert rec["record_data"]["statement"] == "A verified statement."
    assert rec["record_data"]["verified"] == {"date": "2026-11-24", "page": 1}
    assert items[f"[@{KEY}#finding-2, unverified]"]["record_data"]["verified"] is None
    pdf = items[f"[@{KEY}, PDF p. 2, §Results]"]
    assert pdf["errors"] == [] and pdf["page"] == 2
    assert pdf["page_text"] == "Body text of the synthetic fixture paper."
    card = items[f"[@{KEY}, card]"]
    assert card["errors"] == [] and card["record_data"] is None and card["page_text"] is None
    assert items[f"[@{KEY}, proposed]"]["errors"] == []


def test_resolve_rate_record(root):
    (item,) = review.resolve_citations(f"x [@{KEY}#rate-1].", root)
    d = item["record_data"]
    assert d["type"] == "rate" and d["reaction"] == "A + B -> C"
    assert d["quantities"] == {"k": {"value": 1.5, "unit": "M-1 s-1"}}
    assert d["conditions"] == {"ph": {"value": 7, "unit": "pH"}}
    assert d["page"] == 2 and "_line" not in d


def test_resolve_errors(root, draft):
    items = by_raw(review.resolve_citations(draft.read_text(encoding="utf-8"), root))
    assert "unknown key" in items["[@Nobody_1999, card]"]["errors"][0]
    assert "unknown record" in items[f"[@{KEY}#finding-9]"]["errors"][0]
    assert "missing page" in items[f"[@{KEY}, PDF p. 9]"]["errors"][0]
    assert "malformed" in items[f"[@{KEY} broken."]["errors"][0]


def test_cli_outside_repo(root, draft):
    for cmd in ("extract", "resolve"):
        run = subprocess.run([sys.executable, str(SCRIPT), cmd, str(draft), "--root", str(root)],
                             capture_output=True, encoding="utf-8")
        assert run.returncode == 0, run.stderr
        data = json.loads(run.stdout)
        assert len(data) == 11
        assert ("errors" in data[0]) == (cmd == "resolve")


def test_cli_default_root_is_repo(draft):
    run = subprocess.run([sys.executable, str(SCRIPT), "resolve", str(draft)], capture_output=True, encoding="utf-8")
    assert run.returncode == 0
    assert all("unknown key" in i["errors"][0] for i in json.loads(run.stdout)[:7])


def test_cli_missing_draft(tmp_path):
    run = subprocess.run([sys.executable, str(SCRIPT), "extract", str(tmp_path / "nope.md")],
                         capture_output=True, encoding="utf-8")
    assert run.returncode == 2


def build_db(root):
    records = review.records
    docs = []
    for card in sorted((root / "papers").glob("*/card.md")):
        doc, errs = records.load_records(card.parent)
        assert not errs
        if doc:
            docs.append((KEY, doc))
    conn = records.build_db(docs)
    (root / records.DB_NAME).write_bytes(records.db_bytes(conn))
    conn.close()


def test_search_record_hit(root):
    build_db(root)
    out = review.search(["unverified", "STATEMENT"], root)
    assert [r["id"] for r in out["records"]] == ["Testauthor_2099#finding-2", "Testauthor_2099#finding-1"]
    top = out["records"][0]
    assert (top["paper"], top["type"], top["text"], top["verified"], top["matched"]) == (
        KEY, "finding", "An unverified statement.", False, 2)
    assert out["records"][1]["verified"] is True and out["records"][1]["matched"] == 1


def test_search_card_hit_and_limit(root):
    build_db(root)
    out = review.search(["synthetic", "fixture"], root)
    card = out["cards"][0]
    assert (card["key"], card["matched"]) == (KEY, 2)
    assert card["folder"] == "2099_Testauthor_synthetic_paper"
    assert card["title"] == "A synthetic paper for testing the base check"
    assert any("Synthetic card" in ln["text"] for ln in card["lines"])
    assert review.search(["a"], root, limit=1)["records"].__len__() == 1


def test_search_no_hit(root):
    build_db(root)
    out = review.search(["zzzqqq"], root)
    assert out["records"] == [] and out["cards"] == []


def test_search_cli(root):
    build_db(root)
    r = subprocess.run([sys.executable, str(SCRIPT), "search", "A", "+", "B", "--limit", "1", "--root", str(root)],
                       capture_output=True, text=True, encoding="utf-8")
    assert r.returncode == 0
    data = json.loads(r.stdout)
    assert len(data["records"]) == 1 and data["records"][0]["id"].endswith("rate-1")
    bad = subprocess.run([sys.executable, str(SCRIPT), "search"], capture_output=True, text=True)
    assert bad.returncode == 2
