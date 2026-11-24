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
build = load("build")
check = load("check")

FOLDER = "2099_Testauthor_synthetic_paper"
PAPER = f"papers/{FOLDER}"
PILOTS = sorted((REPO / "papers").glob("*/records.yaml"))


def step_2_to_3(doc):
    """Test-only v2 -> v3 (there is no v3): `note` becomes `comment`, `page` is kept."""
    for rec in doc["records"]:
        if "note" in rec:
            rec["comment"] = rec.pop("note")
    return doc


REGISTRY = {2: step_2_to_3}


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
        assert "#" not in text.replace("#rate", "").replace("#gvalue", "").replace("#beam", "").replace("#finding", "")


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


def test_migrate_doc_runs_the_registered_steps_in_order():
    doc = parse("schema_version: 1\nrecords:\n  - id: K_2000#finding-1\n    type: finding\n    page: 1\n"
                "    statement: s\n    note: n\n")
    seen = []
    registry = {1: lambda d: (seen.append(1), step_2_to_3(d))[1], 2: lambda d: (seen.append(2), d)[1]}
    new, passed = records.migrate_doc(doc, 3, registry)
    assert passed == [1, 2] and seen == [1, 2] and new["schema_version"] == 3
    assert new["records"][0]["comment"] == "n" and "note" not in new["records"][0]
    with pytest.raises(ValueError, match="no migration from schema_version 1"):
        records.migrate_doc(doc, 2, {})
    with pytest.raises(ValueError, match="cannot be migrated"):
        records.migrate_doc(parse("schema_version: 5\nrecords: []\n"), 2, registry)


def test_registry_holds_the_v1_to_v2_step():
    assert records.SCHEMA_VERSION == 2
    assert sorted(records.MIGRATIONS) == [1]


def test_v1_to_v2_step_leaves_the_records_alone():
    doc = parse("schema_version: 1\nrecords:\n  - id: K_2000#finding-1\n    type: finding\n    page: 1\n    statement: s\n")
    new, passed = records.migrate_doc(doc)
    assert passed == [1] and new["schema_version"] == 2
    assert new["records"] == [{"id": "K_2000#finding-1", "type": "finding", "page": 1, "statement": "s"}]


def test_real_migration_upgrades_v1_copies_of_the_pilot_files(root):
    originals = {}
    for path in PILOTS:
        folder = root / "papers" / path.parent.name
        folder.mkdir(parents=True, exist_ok=True)
        shutil.copy(REPO / "papers" / path.parent.name / "card.md", folder / "card.md")
        text = path.read_bytes().decode("utf-8")
        v1 = re.sub(r"^schema_version: 2", "schema_version: 1", text, count=1, flags=re.M)
        assert v1 != text
        (folder / "records.yaml").write_bytes(v1.encode("utf-8"))
        originals[path.parent.name] = records.plain_doc(parse(text))
    first = parse((root / "papers" / next(iter(originals)) / "records.yaml").read_bytes().decode("utf-8"))
    assert any("build.py migrate" in e for e in records.validate_records(first))  # v1 is refused
    assert build.migrate_main(root) == 0
    for name, before in originals.items():
        text = (root / "papers" / name / "records.yaml").read_bytes().decode("utf-8")
        after = parse(text)
        assert after["schema_version"] == 2 and records.validate_records(after) == []
        assert records.plain_doc(after)["records"] == before["records"]
        assert records.dump_records(after) == text
    assert build.migrate_main(root) == 0  # nothing left to do


def test_custom_registry_migrates_copies_of_the_pilot_files(root):
    originals = {}
    for path in PILOTS:
        folder = root / "papers" / path.parent.name
        folder.mkdir(parents=True, exist_ok=True)
        shutil.copy(REPO / "papers" / path.parent.name / "card.md", folder / "card.md")
        shutil.copy(path, folder / "records.yaml")
        originals[path.parent.name] = parse(path.read_bytes().decode("utf-8"))
    assert build.migrate_main(root, REGISTRY, 3) == 0
    for name, before in originals.items():
        text = (root / "papers" / name / "records.yaml").read_bytes().decode("utf-8")
        after = parse(text)
        assert after["schema_version"] == 3
        assert len(after["records"]) == len(before["records"])
        for old, new in zip(before["records"], after["records"]):
            assert new.get("comment") == old.get("note") and "note" not in new
            assert {k: v for k, v in new.items() if not k.startswith("_") and k != "comment"} == \
                   {k: v for k, v in old.items() if not k.startswith("_") and k != "note"}
        assert records.dump_records(after) == text
    # a second run finds nothing left to do
    assert build.migrate_main(root, REGISTRY, 3) == 0


def test_migrate_leaves_current_files_and_unknown_versions_alone(root, capsys):
    path = root / PAPER / "records.yaml"
    current = "# kept\nschema_version: 2\nrecords: []\n"
    path.write_bytes(current.encode())
    assert build.migrate_main(root) == 0
    assert path.read_bytes().decode() == current
    newer = "schema_version: 3\nrecords: []\n"
    path.write_bytes(newer.encode())
    assert build.migrate_main(root) == 1
    assert path.read_bytes().decode() == newer
    assert "cannot be migrated" in capsys.readouterr().out


def test_migrate_writes_nothing_when_one_file_fails(root):
    path = root / PAPER / "records.yaml"
    path.write_bytes(b"schema_version: 1\nrecords: []\n")
    other = root / "papers" / "2098_Other_x"
    other.mkdir()
    shutil.copy(root / PAPER / "card.md", other / "card.md")
    (other / "records.yaml").write_bytes(b"schema_version: 1\nrecords:\n  - bad line\n")
    assert build.migrate_main(root, REGISTRY, 2) == 1
    assert path.read_bytes() == b"schema_version: 1\nrecords: []\n"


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
