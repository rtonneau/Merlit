"""records.py, the records.yaml reader and validator check.py and digitise.py still use.

The same cases run against the Rust port in crates/core/src/records.rs (`literarthur build db` and
`literarthur build migrate` validate with it); the check.py tests stay here until check.py is ported.
"""
import importlib.util
import shutil
import subprocess
from pathlib import Path

import pytest

TESTS = Path(__file__).resolve().parent
FIXTURE = TESTS / "fixture"
TOOLS = TESTS.parent / "tools" / "base"


def load(name):
    spec = importlib.util.spec_from_file_location(name, TOOLS / f"{name}.py")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


records = load("records")
check = load("check")
tasks = load("tasks")

FOLDER = "2099_Testauthor_synthetic_paper"
PAPER = f"papers/{FOLDER}"
KEY = "Testauthor_2099"

VALID = """\
# a comment
schema_version: 2
records:
  - id: Testauthor_2099#rate-1
    type: rate
    page: 2
    reaction: "e-aq + O2 -> O2.-"
    k: {value: 1.9e10, unit: "M-1 s-1"}
    o2: {value: 21, unit: "%"}   # trailing comment
    ph: {value: 7, unit: pH}
    verified: {date: 2026-11-24, page: 2}
    note: 'it''s "measured"'
  - id: Testauthor_2099#gvalue-1
    type: gvalue
    page: 1
    species: •OH
    g: {value: 2.7, unit: molecules/100 eV}
    dose: {value: 2, unit: Gy}
    dpp: {value: 1.5, unit: Gy}
  - id: Testauthor_2099#beam-1
    type: beam
    page: 2
    particle: electron
    energy: {value: 6, unit: MeV}
    pulse_length: {value: 1, unit: "µs"}
    frequency: {value: 100, unit: Hz}
    dose_rate: {value: 1e6, unit: Gy/s}
  - id: Testauthor_2099#finding-1
    type: finding
    page: 2
    statement: "Oxygen is depleted within the pulse."
    time: {value: 0, unit: ""}
"""


def parse(text):
    doc, errors = records.parse_records(text)
    return doc, errors


def problems(text, key=KEY, pages=frozenset({1, 2})):
    doc, errors = parse(text)
    return errors or records.validate_records(doc, key, pages)


def one(**fields):
    """A single rate record with the given fields replaced (None removes a field)."""
    base = {
        "id": "Testauthor_2099#rate-1", "type": "rate", "page": "2",
        "reaction": '"A + B -> C"', "k": "{value: 1, unit: s-1}",
    }
    for k, v in fields.items():
        if v is None:
            base.pop(k, None)
        else:
            base[k] = v
    out = f"schema_version: 2\nrecords:\n  - id: {base.pop('id')}"
    for k, v in base.items():
        out += f"\n    {k}: {v}"
    return out + "\n"


def assert_error(errors, *needles):
    text = "\n".join(errors)
    assert errors, "expected an error"
    for n in needles:
        assert n in text, f"{n!r} not in {text!r}"
    assert all(e.startswith("line ") for e in errors), errors


# ---- valid files ------------------------------------------------------------

def test_valid_file_parses_and_validates():
    doc, errors = parse(VALID)
    assert errors == []
    assert doc["schema_version"] == 2
    assert [r["id"] for r in doc["records"]] == [
        "Testauthor_2099#rate-1", "Testauthor_2099#gvalue-1", "Testauthor_2099#beam-1", "Testauthor_2099#finding-1"]
    first = doc["records"][0]
    assert first["k"] == {"value": 1.9e10, "unit": "M-1 s-1"}
    assert first["o2"] == {"value": 21, "unit": "%"}
    assert first["verified"] == {"date": "2026-11-24", "page": 2}
    assert first["note"] == 'it\'s "measured"'
    assert first["_line"] == 4 and first["_keys"]["k"] == 8
    assert doc["records"][1]["species"] == "•OH"
    assert records.validate_records(doc, KEY, {1, 2}) == []


def test_empty_record_list_is_valid():
    assert problems("schema_version: 2\nrecords: []\n") == []
    assert problems("schema_version: 2\nrecords:\n") == []


def test_unindented_list_and_crlf_are_valid():
    text = VALID.replace("  - id", "- id").replace("\n    ", "\n  ").replace("\n", "\r\n")
    assert problems(text) == []


def test_validation_without_key_or_pages_skips_those_checks():
    text = VALID.replace("Testauthor_2099", "Other_2000")
    doc, errors = parse(text)
    assert errors == [] and records.validate_records(doc) == []


def test_load_records_none_when_absent(tmp_path):
    assert records.load_records(tmp_path) == (None, [])


# ---- parse errors -----------------------------------------------------------

@pytest.mark.parametrize("text,needle", [
    ("schema_version: 2\nrecords:\n  - id: x\n    k: {value: 1, unit: s\n", "line 4: k: flow map not closed"),
    ("schema_version: 2\nrecords:\n  - id: x\n    k: {value 1}\n", "line 4: k: expected ':'"),
    ("schema_version: 2\nrecords:\n  - id: x\n    k: {a: {b: 1}}\n", "line 4: k:"),
    ("schema_version: 2\nrecords:\n  - id: x\n    k:\n      value: 1\n", "line 4: k: missing value"),
    ("schema_version: 2\nrecords:\n  - id: x\n    note: \"open\n", "line 4: note: unterminated"),
    ("schema_version: 2\nrecords:\n  - id: x\n    note: 'a' b\n", "line 4: note: trailing text"),
    ("schema_version: 2\nrecords:\n  - id: x\n    note: a: b\n", "line 4: note: ': ' inside"),
    ("schema_version: 2\nrecords:\n  - id: x\n    note: [a, b]\n", "line 4: note: unsupported YAML"),
    ("schema_version: 2\nrecords:\n  - id: x\n    note: \"\\q\"\n", "line 4: note: bad escape"),
    ("schema_version: 2\nrecords:\n  - id: x\n    note: 'a\tb'\n", "line 4: note: literal tab"),
    ("schema_version: 2\nrecords:\n  - id: x\n  \tpage: 1\n", "line 4: tab in the indentation"),
    ("schema_version: 2\nrecords:\n  - id: x\n    id: y\n", "line 4: 'id' given twice"),
    ("schema_version: 2\nrecords:\n  - id: x\n    this is not yaml\n", "line 4: expected '<key>: <value>'"),
    ("schema_version: 2\nrecords: oops\n", "line 2: 'records' must be a list"),
    ("schema_version: 2\nschema_version: 2\nrecords: []\n", "line 2: 'schema_version' given twice"),
    ("schema_version: one\nrecords: []\n", "line 1: schema_version must be an integer"),
    ("schema_version: 2\nextra: 1\nrecords: []\n", "line 2: unknown top-level key 'extra'"),
    ("schema_version: 2\n- id: x\nrecords: []\n", "line 2: record outside 'records:'"),
    ("schema_version: 2\nrecords:\n    page: 1\n", "line 3: 'page' outside a '- ' record"),
])
def test_parse_errors_carry_line_numbers(text, needle):
    _, errors = parse(text)
    assert any(needle in e for e in errors), errors


# ---- schema errors ----------------------------------------------------------

def test_missing_or_wrong_schema_version():
    assert_error(problems("records: []\n"), "missing 'schema_version'")
    assert_error(problems("schema_version: 1\nrecords: []\n"), "line 1: unsupported schema_version 1", "literarthur build migrate")
    assert_error(problems("schema_version: 3\nrecords: []\n"), "line 1: unsupported schema_version 3", "update the tools")
    assert_error(problems("schema_version: 2\n"), "missing 'records:'")


def test_one_valid_record_baseline():
    assert problems(one()) == []


def test_bad_type_and_id():
    assert_error(problems(one(type="measure")), "line 4: unknown type 'measure'")
    assert_error(problems(one(type=None)), "missing 'type'")
    assert_error(problems(one(id="Testauthor_2099#gvalue-1")), "says type 'gvalue', the record says 'rate'")
    assert_error(problems(one(id="Other_2000#rate-1")), "does not start with the card key 'Testauthor_2099'")
    for bad in ("Testauthor_2099#rate-0", "Testauthor_2099#rate-01", "Testauthor_2099#rate", "rate-1", "Testauthor_2099#rate-x"):
        assert_error(problems(one(id=bad)), "bad id")


def test_duplicate_ids():
    text = one() + "  - id: Testauthor_2099#rate-1\n    type: rate\n    page: 1\n    reaction: A -> B\n    k: {value: 1, unit: s-1}\n"
    assert_error(problems(text), "line 8: duplicate id 'Testauthor_2099#rate-1' (first on line 3)")


def test_page_required_integer_and_in_markers():
    assert_error(problems(one(page=None)), "missing 'page'")
    assert_error(problems(one(page="0")), "page must be a PDF page index")
    assert_error(problems(one(page="two")), "page must be a PDF page index")
    assert_error(problems(one(page="1.5")), "page must be a PDF page index")
    assert_error(problems(one(page="3")), "line 5: page 3 has no '<!-- page 3 -->' marker")


def test_source_main_si_and_default():
    assert problems(one(source="main")) == []
    assert problems(one()) == problems(one(source="main"))
    assert_error(problems(one(source="supplement")), "line 8: unknown source 'supplement' (want main, si)")
    assert_error(problems(one(source='""')), "unknown source")


def test_si_records_are_checked_against_the_si_markers():
    doc, errors = parse(one(source="si", page="4", verified="{date: 2026-11-24, page: 4}"))
    assert errors == []
    assert records.validate_records(doc, KEY, {1, 2}) == records.validate_records(doc, KEY, {1, 2}, None)
    assert records.validate_records(doc, KEY, {1, 2}, {4}) == []
    assert_error(records.validate_records(doc, KEY, {1, 2}, {1, 2}), "page 4 has no '<!-- page 4 -->' marker in the SI text",
                 "verified page 4 has no")
    main, _ = parse(one(page="4"))
    assert_error(records.validate_records(main, KEY, {1, 2}, {4}), "page 4 has no '<!-- page 4 -->' marker in the .lite.md")


def test_figure_shape():
    ok = '{name: "Fig. 35", file: "fig-35.json"}'
    assert problems(one(figure=ok)) == []
    assert problems(one(figure="{file: fig-35.json, name: 'Fig. 35'}")) == []
    for bad, needle in [
        ('{name: "Fig. 35"}', "figure must be"),
        ('{file: "fig-35.json"}', "figure must be"),
        ('{name: "Fig. 35", file: "fig-35.json", dpi: 3}', "figure must be"),
        ('"Fig. 35"', "figure must be"),
        ('{name: "", file: "fig-35.json"}', "figure name must be non-empty text"),
        ('{name: 35, file: "fig-35.json"}', "figure name must be non-empty text"),
        ('{name: "Fig. 35", file: "fig-35.txt"}', "figure file must be the name of a .json or .csv file"),
        ('{name: "Fig. 35", file: "digitised/fig-35.json"}', "figure file must be the name of a .json or .csv file"),
        ('{name: "Fig. 35", file: "..\\fig-35.json"}', "figure file must be the name of a .json or .csv file"),
        ('{name: "Fig. 35", file: ".json"}', "figure file must be the name of a .json or .csv file"),
        ('{name: "Fig. 35", file: 35}', "figure file must be the name of a .json or .csv file"),
    ]:
        assert_error(problems(one(figure=bad)), "line 8:", needle)


def test_v2_fields_round_trip_through_the_writer():
    text = one(source="si", page="1", figure="{file: fig-35.json, name: 'Fig. 35'}")
    doc, errors = parse(text)
    assert errors == []
    out = records.dump_records(doc)
    assert out == ('schema_version: 2\nrecords:\n  - id: "Testauthor_2099#rate-1"\n    type: "rate"\n    page: 1\n'
                   '    source: "si"\n    figure: {name: "Fig. 35", file: "fig-35.json"}\n'
                   '    reaction: "A + B -> C"\n    k: {value: 1, unit: "s-1"}\n')
    again, errors = parse(out)
    assert errors == [] and records.dump_records(again) == out


def test_verified():
    ok = "{date: 2026-11-24, page: 2}"
    assert problems(one(verified=ok)) == []
    assert_error(problems(one(verified="{date: 2026-13-45, page: 2}")), "real date")
    assert_error(problems(one(verified="{date: 24/11/2026, page: 2}")), "real date")
    assert_error(problems(one(verified="{date: 2026-11-24}")), "verified must be")
    assert_error(problems(one(verified="{date: 2026-11-24, page: 2, by: me}")), "verified must be")
    assert_error(problems(one(verified="yes")), "verified must be")
    assert_error(problems(one(verified="{date: 2026-11-24, page: 9}")), "verified page 9 has no")


def test_required_and_unknown_keys():
    assert_error(problems(one(reaction=None)), "missing 'reaction' (required for a rate record)")
    assert_error(problems(one(k=None)), "missing 'k'")
    assert_error(problems(one(species='"OH"')), "unknown key 'species' for a rate record")
    assert_error(problems(one(color="red")), "unknown key 'color'")
    assert_error(problems(one(g="{value: 1, unit: x}")), "unknown key 'g' for a rate record")


@pytest.mark.parametrize("quantity,needle", [
    ("{value: 1}", "needs both value and unit"),
    ("{unit: s-1}", "needs both value and unit"),
    ("{value: 1, unit: s-1, error: 2}", "unknown quantity key 'error'"),
    ("{value: high, unit: s-1}", "value must be a number"),
    ("{value: \"1\", unit: s-1}", "value must be a number"),
    ("{value: 1, unit: 1}", "unit must be text"),
    ("12", "must be a quantity"),
    ("text", "must be a quantity"),
])
def test_bad_quantities(quantity, needle):
    assert_error(problems(one(k=quantity)), "k:", needle)


def test_bad_quantity_in_a_condition():
    assert_error(problems(one(dose="{value: 2}")), "dose:", "needs both")
    assert_error(problems(one(pulse_length="3")), "pulse_length:", "must be a quantity")


@pytest.mark.parametrize("reaction", [
    '"A + B"', '"A -> B -> C"', '"-> B"', '"A ->"', '"A + -> B"', '"A ->B"', '"A  +  B -> C"', '""',
])
def test_bad_reactions(reaction):
    assert_error(problems(one(reaction=reaction)), "reaction")


def test_good_reactions():
    for reaction in ('"e-aq + O2 -> O2.-"', "H2O2 -> 2 OH", '"•OH + •OH -> H2O2"', '"H+ + e-aq -> H"'):
        assert problems(one(reaction=reaction)) == [], reaction


def test_empty_strings_rejected():
    assert_error(problems(one(note='""')), "note must be non-empty text")


def test_all_errors_of_a_file_are_reported_together():
    text = one(page="0", k="{value: x, unit: s-1}", extra="1")
    assert len(problems(text)) == 3


# ---- check.py ---------------------------------------------------------------

@pytest.fixture
def root(tmp_path):
    dst = tmp_path / "base"
    shutil.copytree(FIXTURE, dst)
    return dst


def put(root, text):
    (root / PAPER / "records.yaml").write_bytes(text.encode("utf-8"))


def record_errors(root):
    errors, _ = check.check(root)
    return [e for e in errors if e.kind == "records"]


def test_check_ignores_a_paper_without_records(root):
    assert check.check(root)[0] == []


def test_check_accepts_valid_records(root):
    put(root, VALID)
    # check.py also wants the generated records.sql / records.sqlite
    run = subprocess.run([tasks.literarthur_bin(), "--root", str(root), "build", "db"], capture_output=True, text=True)
    assert run.returncode == 0, run.stdout + run.stderr
    assert check.check(root)[0] == []


def test_check_reports_parse_error_with_path_and_line(root):
    put(root, "schema_version: 2\nrecords:\n  - id: x\n    k: {value 1}\n")
    errors = record_errors(root)
    assert len(errors) == 1
    assert errors[0].paper == FOLDER
    assert "records.yaml: line 4: k:" in errors[0]


def test_check_reports_wrong_version(root):
    put(root, "schema_version: 1\nrecords: []\n")
    assert any("unsupported schema_version 1" in e and "literarthur build migrate" in e for e in record_errors(root))


def test_check_matches_ids_against_the_card_key(root):
    put(root, VALID.replace("Testauthor_2099#rate-1", "Someone_2000#rate-1"))
    assert any("does not start with the card key 'Testauthor_2099'" in e for e in record_errors(root))


def test_check_reports_duplicate_ids(root):
    put(root, VALID.replace("gvalue-1", "rate-1").replace("type: gvalue", "type: rate"))
    assert any("duplicate id" in e for e in record_errors(root))


def test_check_requires_the_page_among_the_lite_markers(root):
    put(root, VALID.replace("page: 1\n    species", "page: 7\n    species"))
    errors = record_errors(root)
    assert len(errors) == 1 and "page 7 has no '<!-- page 7 -->' marker" in errors[0]


def test_check_requires_the_verified_page_among_the_markers(root):
    put(root, VALID.replace("verified: {date: 2026-11-24, page: 2}", "verified: {date: 2026-11-24, page: 8}"))
    assert any("verified page 8 has no" in e for e in record_errors(root))


def test_check_paper_filter_keeps_record_errors(root):
    put(root, "records: []\n")
    errors = [e for e in check.check(root)[0] if e.paper == FOLDER]
    assert any("missing 'schema_version'" in e for e in errors)


def test_amount_type_needs_species_and_amount():
    amount = dict(id="Testauthor_2099#amount-1", type="amount", reaction=None, k=None)
    assert problems(one(**amount, species='"PFOS"', amount="{value: 3853.4, unit: ng}", dose="{value: 0, unit: kGy}")) == []
    assert_error(problems(one(**amount, species='"PFOS"')), "amount")
    assert_error(problems(one(**amount, amount="{value: 1, unit: ng}")), "species")
