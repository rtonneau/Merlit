import importlib.util
import shutil
from pathlib import Path

import pytest

TESTS = Path(__file__).resolve().parent
FIXTURE = TESTS / "fixture"
BASE_TOOLS = TESTS.parent / "tools" / "base"


def load(name, filename):
    spec = importlib.util.spec_from_file_location(name, BASE_TOOLS / filename)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


check = load("check", "check.py")
build = load("build", "build.py")

PAPER = "papers/2099_Testauthor_synthetic_paper"


@pytest.fixture
def root(tmp_path):
    dst = tmp_path / "base"
    shutil.copytree(FIXTURE, dst)
    return dst


def add_paper(root, folder, key, year, title="Second paper", doi="10.1/x"):
    d = root / "papers" / folder
    (d / "assets").mkdir(parents=True)
    (d / f"{folder}.lite.md").write_text("body\n", encoding="utf-8")
    (d / "card.md").write_text(
        f"---\nkey: {key}\ntitle: \"{title}\"\nauthors: [Other A.]\nyear: {year}\nadded: 2026-11-25\n"
        f"journal: \"J. Test\"\ndoi: {doi}\ntopic: PFAS\ntags: [pfas]\ntype: article\n---\n",
        encoding="utf-8")


def rebuild(root):
    build.write(root / "INDEX.md", build.index_text(root))
    build.write(root / "library.bib", build.bib_text(root))


def test_fixture_files_are_current():
    assert (FIXTURE / "INDEX.md").read_text(encoding="utf-8") == build.index_text(FIXTURE)
    assert (FIXTURE / "library.bib").read_text(encoding="utf-8") == build.bib_text(FIXTURE)


def test_index_sorted_by_year_then_key(root):
    add_paper(root, "2098_Other_second", "Other_2098", 2098)
    add_paper(root, "2098_Another_third", "Another_2098", 2098, title="A | B")
    rows = [l for l in build.index_text(root).splitlines() if l.startswith("| [@")]
    assert [r.split("]")[0] for r in rows] == ["| [@Another_2098", "| [@Other_2098", "| [@Testauthor_2099"]
    assert r"A \| B" in rows[0] and "(papers/2098_Another_third/card.md)" in rows[0]


def test_bib_one_entry_per_card_with_card_key(root):
    add_paper(root, "2098_Other_second", "Other_2098", 2098)
    entries = build.parse_bib(build.bib_text(root))
    assert list(entries) == ["Other_2098", "Testauthor_2099"]
    assert dict(entries["Testauthor_2099"][1])["doi"] == "{10.0000/fixture.2099.001}"


def test_bib_keeps_fields_the_card_lacks(root):
    (root / "library.bib").write_text(
        "@article{Testauthor_2099, title={A synthetic paper for testing the base check},\n"
        " volume={7}, author={Testauthor, Anna and Example, Bob}, DOI={10.0000/FIXTURE.2099.001},\n"
        " journal={Journal of Fixtures}, year={2099}, month=Nov, pages={1--9} }\n"
        "@article{Gone_2000, title={No card}}\n", encoding="utf-8")
    entries = build.parse_bib(build.bib_text(root))
    assert list(entries) == ["Testauthor_2099"]  # entry without a card is dropped
    fields = dict(entries["Testauthor_2099"][1])
    assert fields["volume"] == "{7}" and fields["pages"] == "{1--9}" and fields["month"] == "Nov"
    assert fields["author"] == "{Testauthor, Anna and Example, Bob}"  # full names kept
    assert fields["doi"] == "{10.0000/FIXTURE.2099.001}"  # same DOI up to case: untouched


BIB_WITH_FULL_NAMES = (
    "@article{Testauthor_2099, title={A synthetic paper for testing the base check},\n"
    " author={Testauthor, Anna and Example, Bob}, journal={Journal of Fixtures}, year={2099},\n"
    " volume={7}, pages={1--9}, doi={10.0000/fixture.2099.001} }\n")


def test_card_wins_overrides_only_the_named_fields(root):
    (root / "library.bib").write_text(BIB_WITH_FULL_NAMES, encoding="utf-8")
    card = root / PAPER / "card.md"
    text = card.read_text(encoding="utf-8")
    card.write_text(text.replace('journal: "Journal of Fixtures"', 'journal: "J. Fixt."')
                    .replace("type: article\n", "type: article\nvolume: 8\npages: \"2--3\"\n"),
                    encoding="utf-8")
    plain = dict(build.parse_bib(build.bib_text(root))["Testauthor_2099"][1])
    assert plain["journal"] == "{Journal of Fixtures}" and plain["volume"] == "{7}"  # bib kept
    fields = dict(build.parse_bib(build.bib_text(root, ("Testauthor_2099", ["journal", "volume"])))
                  ["Testauthor_2099"][1])
    assert fields["journal"] == "{J. Fixt.}" and fields["volume"] == "{8}"
    assert fields["pages"] == "{1--9}"  # not named: kept
    assert fields["author"] == "{Testauthor, Anna and Example, Bob}"


def test_card_wins_author_and_empty_field(root):
    (root / "library.bib").write_text(BIB_WITH_FULL_NAMES, encoding="utf-8")
    fields = dict(build.parse_bib(build.bib_text(root, ("Testauthor_2099", ["author", "pages"])))
                  ["Testauthor_2099"][1])
    assert fields["author"] == "{Testauthor A. and Example B.}"
    assert "pages" not in fields  # the card has no pages: removed


def test_card_wins_without_option_is_unchanged(root):
    (root / "library.bib").write_text(BIB_WITH_FULL_NAMES, encoding="utf-8")
    assert build.bib_text(root, None) == build.bib_text(root)


@pytest.mark.parametrize("wins", [("Nobody_2000", ["journal"]), ("Testauthor_2099", ["month"]),
                                  ("Testauthor_2099", [])])
def test_card_wins_refuses_bad_key_or_field(root, wins):
    with pytest.raises(ValueError):
        build.bib_text(root, wins)


def test_card_wins_cli(root):
    (root / "library.bib").write_text(BIB_WITH_FULL_NAMES, encoding="utf-8")
    assert build.main(["build.py", "bib", "--card-wins", "Testauthor_2099", "author", str(root)]) == 0
    assert "Testauthor A. and Example B." in (root / "library.bib").read_text(encoding="utf-8")
    before = (root / "library.bib").read_bytes()
    assert build.main(["build.py", "bib", "--card-wins", "Testauthor_2099", "month", str(root)]) == 2
    assert build.main(["build.py", "bib", "--card-wins", "Testauthor_2099"]) == 2
    assert (root / "library.bib").read_bytes() == before


def test_new_entry_takes_optional_card_fields(root):
    add_paper(root, "2098_Other_second", "Other_2098", 2098)
    card = root / "papers" / "2098_Other_second" / "card.md"
    card.write_text(card.read_text(encoding="utf-8").replace(
        "type: article\n", "type: article\nvolume: 14\npages: \"1--12\"\nurl:   # none\n"),
        encoding="utf-8")
    fields = build.parse_bib(build.bib_text(root))["Other_2098"][1]
    names = [n for n, _ in fields]
    assert names == ["title", "author", "journal", "year", "volume", "pages", "doi"]
    assert dict(fields)["volume"] == "{14}" and dict(fields)["pages"] == "{1--12}"
    # an existing entry is not touched by them
    (root / "library.bib").write_text("@article{Other_2098, title={Second paper}, volume={3}}\n", encoding="utf-8")
    assert dict(build.parse_bib(build.bib_text(root))["Other_2098"][1])["volume"] == "{3}"


def test_card_wins_for_title_year_doi(root):
    (root / "library.bib").write_text(
        "@article{Testauthor_2099, title={Old title}, doi={10.9/old}, year={2000}, volume={7}}\n",
        encoding="utf-8")
    fields = dict(build.parse_bib(build.bib_text(root))["Testauthor_2099"][1])
    assert fields["title"] == "{A synthetic paper for testing the base check}"
    assert fields["doi"] == "{10.0000/fixture.2099.001}" and fields["year"] == "{2099}"
    assert fields["volume"] == "{7}"


def test_rebuild_is_stable(root):
    (root / "library.bib").write_text("@article{Testauthor_2099, volume={7}, title={x}}\n", encoding="utf-8")
    rebuild(root)
    first = (root / "library.bib").read_bytes()
    rebuild(root)
    assert (root / "library.bib").read_bytes() == first
    assert check.check(root)[0] == []


@pytest.mark.parametrize("name", ["INDEX.md", "library.bib"])
def test_check_fails_when_generated_file_is_stale_or_missing(root, name):
    f = root / name
    f.write_text(f.read_text(encoding="utf-8") + "\nhand edit\n", encoding="utf-8")
    errors, _ = check.check(root)
    assert any(name in e and "fresh build" in e for e in errors)
    f.unlink()
    errors, _ = check.check(root)
    assert any(name in e and "missing" in e for e in errors)


def test_check_fails_when_a_card_changes_without_rebuild(root):
    card = root / PAPER / "card.md"
    card.write_text(card.read_text(encoding="utf-8").replace("[flash, radiolysis, review]", "[flash]"),
                    encoding="utf-8")
    assert any("INDEX.md" in e for e in check.check(root)[0])
