import importlib.util
import json
import shutil
from pathlib import Path

import pytest

TESTS = Path(__file__).resolve().parent
FIXTURE = TESTS / "fixture"
TOOLS = TESTS.parent / "tools" / "base"
WPD = FIXTURE / "wpd" / "fig-1.json"


def load(name):
    spec = importlib.util.spec_from_file_location(name, TOOLS / f"{name}.py")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


check = load("check")
digitise = load("digitise")
records = load("records")

FOLDER = "2099_Testauthor_synthetic_paper"
KEY = "Testauthor_2099"
BASE_ARGS = ["digitise.py", FOLDER]
OPTIONS = ["--page", "2", "--type", "gvalue", "--x", "dose", "--x-unit", "Gy", "--y-unit", "molecules/100 eV"]


@pytest.fixture
def root(tmp_path):
    dst = tmp_path / "base"
    shutil.copytree(FIXTURE, dst)
    return dst


def paper(root):
    return root / "papers" / FOLDER


def run(root, *extra, files=(WPD,)):
    return digitise.main(BASE_ARGS + [str(f) for f in files] + OPTIONS + ["--root", str(root)] + list(extra))


def records_of(root):
    doc, errors = records.load_records(paper(root))
    assert errors == []
    return doc["records"]


def check_errors(root):
    return [str(e) for e in check.records_errors(paper(root), KEY)]


def test_read_wpd_returns_calibrated_points_per_dataset():
    data = digitise.read_wpd(WPD.read_text(encoding="utf-8"))
    assert data == {"OH": [(0, 0.3), (4.2341567, 2.7183), (10, 4.5)], "H2O2": [(2, 1.1)]}  # empty dataset dropped


@pytest.mark.parametrize("text, message", [
    ("{", "not valid JSON"),
    ("[]", "not a WebPlotDigitizer export"),
    ('{"datasetColl": []}', "no axis calibration"),
    ('{"axesColl": [], "datasetColl": []}', "no axis calibration"),
    ('{"axesColl": [{}]}', "no datasetColl"),
    ('{"axesColl": [{}], "datasetColl": [{"data": []}]}', "has no name"),
    ('{"axesColl": [{}], "datasetColl": [{"name": "a", "data": [{"value": [1]}]}]}', "two finite numbers"),
    ('{"axesColl": [{}], "datasetColl": [{"name": "a", "data": [{"value": [1, null]}]}]}', "two finite numbers"),
])
def test_read_wpd_rejects(text, message):
    with pytest.raises(digitise.DigitiseError, match=message):
        digitise.read_wpd(text)


def test_import_appends_canonical_unverified_records(root, capsys):
    assert run(root) == 0
    assert "added 4 record(s)" in capsys.readouterr().out
    recs = records_of(root)
    assert [r["id"] for r in recs] == [f"{KEY}#gvalue-{n}" for n in (1, 2, 3, 4)]
    first, second = recs[0], recs[1]
    assert first["figure"] == {"name": "fig-1", "file": "fig-1.json"}
    assert first["species"] == "OH" and recs[3]["species"] == "H2O2"
    assert first["g"] == {"value": 0.3, "unit": "molecules/100 eV"}
    assert second["dose"] == {"value": 4.2341567, "unit": "Gy"} and second["g"]["value"] == 2.7183
    assert first["page"] == 2 and all("verified" not in r and "source" not in r for r in recs)
    assert (paper(root) / "digitised" / "fig-1.json").read_bytes() == WPD.read_bytes()
    text = (paper(root) / "records.yaml").read_text(encoding="utf-8")
    assert records.dump_records(records.parse_records(text)[0]) == text  # canonical
    assert check_errors(root) == []


def test_ids_continue_after_existing_records(root):
    (paper(root) / "records.yaml").write_text(
        "schema_version: 2\nrecords:\n  - id: Testauthor_2099#gvalue-7\n    type: gvalue\n    page: 1\n"
        "    species: \"X\"\n    g: {value: 1, unit: \"u\"}\n"
        "  - id: Testauthor_2099#rate-2\n    type: rate\n    page: 1\n"
        "    reaction: \"A + B -> C\"\n    k: {value: 1, unit: \"u\"}\n", encoding="utf-8")
    assert run(root, "--dataset", "H2O2") == 0
    assert [r["id"] for r in records_of(root)][2:] == [f"{KEY}#gvalue-8"]


def test_options_figure_dataset_species_source_note(root):
    assert run(root, "--figure", "Fig. 35", "--dataset", "OH", "--species", "OH radical",
               "--source", "si", "--note", "read-off +-2 %") == 0
    recs = records_of(root)
    assert len(recs) == 3
    assert all(r["figure"] == {"name": "Fig. 35", "file": "fig-1.json"} and r["species"] == "OH radical"
               and r["source"] == "si" and r["note"] == "read-off +-2 %" for r in recs)
    assert check_errors(root) == []


def test_other_types_use_their_own_quantity_and_text(root):
    assert digitise.main(["digitise.py", FOLDER, str(WPD), "--page", "1", "--type", "rate", "--x", "time", "--x-unit", "ns",
                          "--y-unit", "M-1 s-1", "--dataset", "H2O2", "--reaction", "A + B -> C", "--root", str(root)]) == 0
    rec = records_of(root)[0]
    assert rec["id"] == f"{KEY}#rate-1" and rec["reaction"] == "A + B -> C"
    assert rec["k"] == {"value": 1.1, "unit": "M-1 s-1"} and rec["time"] == {"value": 2, "unit": "ns"}
    assert check_errors(root) == []


def test_import_twice_adds_nothing(root, capsys):
    assert run(root) == 0
    before = (paper(root) / "records.yaml").read_bytes()
    capsys.readouterr()
    assert run(root) == 0
    assert "added 0 record(s), skipped 4" in capsys.readouterr().out
    assert (paper(root) / "records.yaml").read_bytes() == before


def test_file_without_calibration_is_rejected_and_nothing_written(root, tmp_path, capsys):
    bad = tmp_path / "raw.json"
    doc = json.loads(WPD.read_text(encoding="utf-8"))
    doc["axesColl"] = []
    bad.write_text(json.dumps(doc), encoding="utf-8")
    assert run(root, files=[bad]) == 1
    assert "no axis calibration" in capsys.readouterr().out
    assert not (paper(root) / "records.yaml").exists() and not (paper(root) / "digitised").exists()


def test_invalid_page_writes_nothing(root, capsys):
    assert digitise.main(BASE_ARGS + [str(WPD)] + OPTIONS[2:] + ["--page", "99", "--root", str(root)]) == 1
    assert "marker" in capsys.readouterr().out
    assert not (paper(root) / "records.yaml").exists() and not (paper(root) / "digitised").exists()


def test_existing_file_with_other_content_needs_force(root, tmp_path, capsys):
    assert run(root) == 0
    other = tmp_path / "fig-1.json"
    doc = json.loads(WPD.read_text(encoding="utf-8"))
    doc["datasetColl"][0]["data"][0]["value"] = [0, 0.31]
    other.write_text(json.dumps(doc), encoding="utf-8")
    capsys.readouterr()
    assert run(root, files=[other]) == 1
    assert "--force" in capsys.readouterr().out
    assert run(root, "--force", files=[other]) == 0
    assert json.loads((paper(root) / "digitised" / "fig-1.json").read_text(encoding="utf-8")) == doc


def test_unknown_dataset_and_figure_with_two_files(root, capsys):
    assert run(root, "--dataset", "nope") == 1
    assert "no dataset with points named nope" in capsys.readouterr().out
    assert run(root, "--figure", "Fig. 1", files=[WPD, WPD]) == 1
    assert "one file per call" in capsys.readouterr().out


def test_unknown_paper_and_mismatched_text_option(root, capsys):
    assert digitise.main(["digitise.py", "nope", str(WPD)] + OPTIONS + ["--root", str(root)]) == 2
    assert run(root, "--reaction", "A + B -> C") == 2


def test_paper_by_card_key(root):
    assert digitise.main(["digitise.py", KEY, str(WPD)] + OPTIONS + ["--dataset", "OH", "--root", str(root)]) == 0
    assert len(records_of(root)) == 3


# ---- check.py ---------------------------------------------------------------

def test_check_fails_when_the_file_is_missing(root):
    assert run(root) == 0
    (paper(root) / "digitised" / "fig-1.json").unlink()
    errors = check_errors(root)
    assert len(errors) == 4 and all("missing file digitised/fig-1.json" in e for e in errors)


def test_check_fails_when_no_point_matches(root):
    assert run(root, "--dataset", "OH") == 0
    path = paper(root) / "digitised" / "fig-1.json"
    doc = json.loads(path.read_text(encoding="utf-8"))
    doc["datasetColl"][0]["data"][1]["value"] = [4.2341567, 2.72]  # y moved
    doc["datasetColl"][0]["data"][2]["value"] = [10.5, 4.5]  # x moved beyond 1 % of the x range
    path.write_text(json.dumps(doc), encoding="utf-8")
    errors = check_errors(root)
    assert len(errors) == 2
    assert "gvalue-2" in errors[0] and "no point of digitised/fig-1.json matches g 2.7183" in errors[0]
    assert "gvalue-3" in errors[1]


def test_check_y_tolerance_is_relative_1e_6(root):
    assert run(root, "--dataset", "OH") == 0
    path = paper(root) / "digitised" / "fig-1.json"
    doc = json.loads(path.read_text(encoding="utf-8"))
    doc["datasetColl"][0]["data"][1]["value"] = [4.2341567 * (1 + 5e-7), 2.7183 * (1 - 5e-7)]
    path.write_text(json.dumps(doc), encoding="utf-8")
    assert check_errors(root) == []
    doc["datasetColl"][0]["data"][1]["value"] = [4.2341567, 2.7183 * (1 + 5e-6)]
    path.write_text(json.dumps(doc), encoding="utf-8")
    assert len(check_errors(root)) == 1


def test_check_fails_on_an_uncalibrated_file(root):
    assert run(root, "--dataset", "OH") == 0
    path = paper(root) / "digitised" / "fig-1.json"
    doc = json.loads(path.read_text(encoding="utf-8"))
    doc["axesColl"] = []
    path.write_text(json.dumps(doc), encoding="utf-8")
    errors = check_errors(root)
    assert errors and all("no axis calibration" in e for e in errors)


def test_check_needs_a_value_and_an_x_condition(root):
    (paper(root) / "digitised").mkdir()
    shutil.copy(WPD, paper(root) / "digitised" / "fig-1.json")
    head = ("schema_version: 2\nrecords:\n  - id: Testauthor_2099#TYPE-1\n    type: TYPE\n    page: 2\n"
            "    figure: {name: \"Fig. 1\", file: \"fig-1.json\"}\n")
    (paper(root) / "records.yaml").write_text(
        head.replace("TYPE", "finding") + "    statement: \"A claim.\"\n    dose: {value: 2, unit: Gy}\n", encoding="utf-8")
    assert "needs a value to match" in check_errors(root)[0]
    (paper(root) / "records.yaml").write_text(
        head.replace("TYPE", "gvalue") + "    species: OH\n    g: {value: 0.3, unit: u}\n", encoding="utf-8")
    assert "needs its x value in a condition" in check_errors(root)[0]
    (paper(root) / "records.yaml").write_text(
        head.replace("TYPE", "gvalue") + "    species: OH\n    g: {value: 0.3, unit: u}\n    dose: {value: 0, unit: Gy}\n",
        encoding="utf-8")
    assert check_errors(root) == []


def test_records_without_figure_are_not_looked_up(root):
    (paper(root) / "records.yaml").write_text(
        "schema_version: 2\nrecords:\n  - id: Testauthor_2099#finding-1\n    type: finding\n    page: 2\n"
        "    statement: \"A claim.\"\n", encoding="utf-8")
    assert check_errors(root) == []


CSV = "PFOS,,PFBS,\nX,Y,X,Y\n-2.6,3853.4,-2.6,53.6\n498.0,1955.3,499.3,63.0\n2000.0,466.6,,\n"


def write_csv(tmp_path, text=CSV, name="fig-35.csv"):
    path = tmp_path / name
    path.write_text(text, encoding="utf-8")
    return path


def test_read_wpd_csv_returns_points_per_dataset():
    assert digitise.read_wpd_csv("﻿" + CSV) == {
        "PFOS": [(-2.6, 3853.4), (498.0, 1955.3), (2000.0, 466.6)], "PFBS": [(-2.6, 53.6), (499.3, 63.0)]}
    assert digitise.read_wpd_csv("A,,B,,\nX,Y,X,Y,\n1,2,,,\n") == {"A": [(1, 2)]}  # trailing comma, empty B


@pytest.mark.parametrize("text, message", [
    ("A,\n", "needs a row of dataset names"),
    ("A,B\nX,Y\n1,2\n", "each dataset name sits above its X column"),
    (",,A,\nX,Y,X,Y\n", "each dataset name sits above its X column"),
    ("A,\nY,X\n1,2\n", "must read X, Y"),
    ("A,,A,\nX,Y,X,Y\n", "two datasets are named 'A'"),
    ("A,\nX,Y\n1,\n", "must both be numbers"),
    ("A,\nX,Y\n1,inf\n", "must be finite"),
    ("A,,\nX,Y,\n1,2,3\n", "two columns"),
])
def test_read_wpd_csv_rejects(text, message):
    with pytest.raises(digitise.DigitiseError, match=message):
        digitise.read_wpd_csv(text)


def amount_args(root, path, *extra):
    return digitise.main(["digitise.py", FOLDER, str(path), "--page", "2", "--type", "amount", "--x", "dose",
                          "--x-unit", "kGy", "--y-unit", "ng", "--figure", "Fig. 35", "--root", str(root)] + list(extra))


def test_csv_import_writes_amount_records(root, tmp_path):
    src = write_csv(tmp_path)
    assert amount_args(root, src) == 0
    recs = records_of(root)
    assert [r["id"] for r in recs] == [f"{KEY}#amount-{n}" for n in range(1, 6)]
    assert recs[0]["species"] == "PFOS" and recs[0]["amount"] == {"value": 3853.4, "unit": "ng"}
    assert recs[0]["dose"] == {"value": -2.6, "unit": "kGy"} and "note" not in recs[0]
    assert recs[0]["figure"] == {"name": "Fig. 35", "file": "fig-35.csv"}
    assert (paper(root) / "digitised" / "fig-35.csv").read_bytes() == src.read_bytes()
    assert check_errors(root) == []


def test_snap_x_moves_near_points_and_notes_it(root, tmp_path):
    assert amount_args(root, write_csv(tmp_path), "--snap-x", "0", "--snap-x", "500", "--note", "PA water") == 0
    recs = records_of(root)
    assert [r["dose"]["value"] for r in recs] == [0, 500, 2000, 0, 500]  # 499.3 is within 1 % of 2002.6
    assert recs[0]["note"] == "PA water; dose read as -2.6 kGy, snapped to 0"
    assert recs[2]["note"] == "PA water"
    assert check_errors(root) == []
    assert amount_args(root, write_csv(tmp_path), "--snap-x", "0", "--snap-x", "500") == 0  # repeat: nothing added
    assert len(records_of(root)) == 5


def test_snap_x_leaves_far_points_and_check_rejects_a_far_x(root, tmp_path):
    assert amount_args(root, write_csv(tmp_path), "--snap-x", "100") == 0
    recs = records_of(root)
    assert [r["dose"]["value"] for r in recs][:2] == [-2.6, 498.0]
    path = paper(root) / "records.yaml"
    doc = records.plain_doc(records.load_records(paper(root))[0])
    doc["records"][1]["dose"]["value"] = 520
    path.write_text(records.dump_records(doc), encoding="utf-8")
    errors = check_errors(root)
    assert len(errors) == 1 and "amount-2" in errors[0]


def test_csv_name_rules(root, tmp_path, capsys):
    assert amount_args(root, write_csv(tmp_path, name="fig 35.csv")) == 1
    assert "plain name ending in .json or .csv" in capsys.readouterr().out
