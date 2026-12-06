"""The canonical records.yaml writer of records.py (still used by digitise.py) and the schema-version check.

`literarthur build migrate` replaced `build.py migrate`: the migration tests (the steps, the registry, the
command on copies of the pilot files) are cargo tests now, crates/core/src/records.rs and
crates/cli/tests/migrate.rs.
"""
import importlib.util
import re
import shutil
from pathlib import Path

import pytest

TESTS = Path(__file__).resolve().parent
FIXTURE = TESTS / "fixture"
TOOLS = TESTS.parent / "tools" / "base"
REPO = TESTS.parent


def load(name):
    spec = importlib.util.spec_from_file_location(name, TOOLS / f"{name}.py")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


records = load("records")
check = load("check")

FOLDER = "2099_Testauthor_synthetic_paper"
PAPER = f"papers/{FOLDER}"
PILOTS = sorted((REPO / "papers").glob("*/records.yaml"))


def parse(text):
    doc, errors = records.parse_records(text)
    assert errors == []
    return doc


@pytest.fixture
def root(tmp_path):
    dst = tmp_path / "base"
    shutil.copytree(FIXTURE, dst)
    return dst


def test_canonical_writer_round_trips_the_pilot_files():
    assert PILOTS, "the pilot records.yaml files are gone"
    for path in PILOTS:
        doc = parse(path.read_bytes().decode("utf-8"))
        text = records.dump_records(doc)
        again = parse(text)
        assert records.plain_doc(again) == records.plain_doc(doc)
        assert records.dump_records(again) == text
        assert records.validate_records(again) == []
        # no comment: every text value, IDs included, is double-quoted, and a `#` inside one (a note's
        # "site #4") is text; a comment could only sit outside the quotes
        assert "#" not in re.sub(r'"(?:[^"\\]|\\.)*"', '""', text)


def test_writer_orders_keys_and_quotes_strings():
    text = ('schema_version: 2\nrecords:\n  - note: it\'s "x"\n    o2: {unit: "%", value: 21}\n'
            '    k: {value: 1.9e10, unit: M-1 s-1}\n    reaction: "A -> B"\n    page: 2\n    type: rate\n'
            '    id: K_2000#rate-1\n    verified: {date: 2026-11-24, page: 2}\n')
    out = records.dump_records(parse(text))
    assert out == ('schema_version: 2\nrecords:\n  - id: "K_2000#rate-1"\n    type: "rate"\n    page: 2\n'
                   '    reaction: "A -> B"\n    k: {value: 19000000000.0, unit: "M-1 s-1"}\n'
                   '    o2: {unit: "%", value: 21}\n    verified: {date: 2026-11-24, page: 2}\n'
                   '    note: "it\'s \\"x\\""\n')
    assert records.dump_records(parse("schema_version: 2\nrecords: []\n")) == "schema_version: 2\nrecords: []\n"


def test_check_rejects_a_schema_version_other_than_current(root):
    folder = root / PAPER
    for version in (0, 1, 3):
        (folder / "records.yaml").write_bytes(f"schema_version: {version}\nrecords: []\n".encode())
        errors = [str(e) for e in check.records_errors(folder, "Testauthor_2099")]
        assert any("unsupported schema_version" in e for e in errors), errors


def test_writer_escapes_line_separator_characters():
    for ch in ("\u0085", "\u2028", "\u2029"):
        doc = {"schema_version": 2, "records": [{"id": "X_2020#finding-1", "type": "finding", "page": 1, "note": "a" + ch + "b"}]}
        text = records.dump_records(doc)
        assert ch not in text
        again, errors = records.parse_records(text)
        assert not errors
        assert again["records"][0]["note"] == "a" + ch + "b"


def test_writer_refuses_an_empty_record():
    import pytest
    with pytest.raises(ValueError):
        records.dump_records({"schema_version": 2, "records": [{}]})
