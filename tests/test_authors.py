"""authors.py `load` / `validate`, the library check.py checks authors.toml with (until ticket 22). The
command is `literarthur authors validate|dump|fetch`; its reader, rules and writer are the core's
(crates/core/src/authors.rs tests port the dump cases that were here)."""
import importlib.util
import shutil
from pathlib import Path

import pytest

TESTS = Path(__file__).resolve().parent
FIXTURE = TESTS / "fixture"
TOOLS = TESTS.parent / "tools" / "base"


def load_module(name):
    spec = importlib.util.spec_from_file_location(name, TOOLS / f"{name}.py")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


authors = load_module("authors")
check = load_module("check")

GOOD = "0000-0002-1825-0097"  # the ORCID documentation's example
BAD = "0000-0002-1825-0098"


@pytest.fixture
def root(tmp_path):
    dst = tmp_path / "base"
    shutil.copytree(FIXTURE, dst)
    return dst


def write(root, text):
    (root / "authors.toml").write_text(text, encoding="utf-8")


# ---- load -------------------------------------------------------------------

def test_load_of_a_missing_file_is_empty(root):
    assert authors.load(root) == {}


def test_load_reads_entries_and_drops_empty_fields(root):
    write(root, f'["Cui J."]\nfull_name = "Cui, Junkui"\norcid = "{GOOD}"\norcid_source = "manual"\n'
                'affiliation = ""\nemail = "j@example.org"\n\n["Roe R."]\n')
    assert authors.load(root) == {
        "Cui J.": {"full_name": "Cui, Junkui", "orcid": GOOD, "orcid_source": "manual", "email": "j@example.org"},
        "Roe R.": {}}


@pytest.mark.parametrize("text, message", [
    ('["A B."\nx = 1', "not valid TOML"),
    ('["A B."]\nphone = "1"\n', "unknown field"),
    ('["A B."]\norcid = 3\n', "orcid must be a string"),
    ('"A B." = "x"\n', "must be a table"),
])
def test_load_rejects_malformed_files(root, text, message):
    write(root, text)
    with pytest.raises(ValueError, match=message):
        authors.load(root)


def test_the_committed_file_loads():
    assert isinstance(authors.load(TESTS.parent), dict)


# ---- validate ---------------------------------------------------------------

def test_orcid_checksum():
    assert authors.orcid_valid(GOOD)
    assert not authors.orcid_valid(BAD)
    assert authors.orcid_valid("0000-0002-9079-593X")  # a check character X
    assert not authors.orcid_valid("0000-0002-9079-5930")
    assert not authors.orcid_valid("0000000218250097")
    assert not authors.orcid_valid("0000-0002-1825-009x")


def test_validate_accepts_a_good_entry():
    d = {"Cui J.": {"full_name": "Cui, Junkui", "orcid": GOOD, "orcid_source": "crossref",
                    "affiliation_source": "openalex", "email": "j.cui@example.org"}}
    assert authors.validate(d, ["Cui J."]) == ([], [])


def test_validate_reports_each_error():
    d = {" Cui  J.": {}, "A B.": {"orcid": BAD}, "C D.": {"orcid": "12"}, "E F.": {"orcid_source": "wikipedia"},
         "G H.": {"affiliation_source": "me"}, "I J.": {"email": "nobody"}, "K L.": {"email": "a@b"}}
    errors, warnings = authors.validate(d, d)
    assert warnings == []
    text = "\n".join(errors)
    assert len(errors) == 7
    for needle in ("not normalised", "wrong checksum", "dddd-dddd-dddd-dddX", "orcid_source 'wikipedia'",
                   "affiliation_source 'me'", "email 'nobody'", "email 'a@b'"):
        assert needle in text


def test_validate_warns_about_an_entry_no_card_uses():
    errors, warnings = authors.validate({"Cui J.": {}, "Roe R.": {}}, {"Cui J."})
    assert errors == [] and len(warnings) == 1 and "Roe R." in warnings[0]


# ---- check.py ---------------------------------------------------------------

def test_check_passes_with_a_good_file(root):
    write(root, f'["Testauthor A."]\norcid = "{GOOD}"\norcid_source = "manual"\n')
    errors, _ = check.check(root)
    assert not [e for e in errors if "authors.toml" in e]
    assert check.authors_problems(root) == ([], [])


def test_check_fails_on_a_bad_orcid(root):
    write(root, f'["Testauthor A."]\norcid = "{BAD}"\n')
    errors, _ = check.check(root)
    assert any("authors.toml" in e and "checksum" in e for e in errors)


def test_check_fails_on_malformed_toml(root):
    write(root, '["Testauthor A."\n')
    errors, _ = check.check(root)
    assert any("authors.toml" in e and "not valid TOML" in e for e in errors)


def test_check_warns_about_an_orphan_without_failing(root):
    write(root, f'["Nobody N."]\norcid = "{GOOD}"\n')
    errors, _ = check.check(root)
    assert not [e for e in errors if "authors.toml" in e]
    _, warnings = check.authors_problems(root)
    assert len(warnings) == 1 and "Nobody N." in warnings[0]


def test_check_main_prints_the_warning_and_still_passes(root, capsys):
    write(root, f'["Nobody N."]\norcid = "{GOOD}"\n')
    assert check.main(["check.py", str(root)]) == 0
    out = capsys.readouterr().out
    assert "WARNING" in out and "Nobody N." in out and "OK:" in out
