import importlib.util
import os
import shutil
import sqlite3
import subprocess
import sys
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

TEXT = """\
schema_version: 2
records:
  - id: Testauthor_2099#rate-1
    type: rate
    page: 2
    reaction: "e-aq + O2 -> O2.-"
    k: {value: 1.9e10, unit: "M-1 s-1"}
    o2: {value: 21, unit: "%"}
    ph: {value: 7, unit: pH}
    verified: {date: 2026-11-24, page: 2}
    note: 'it''s "measured"'
  - id: Testauthor_2099#rate-10
    type: rate
    page: 1
    reaction: "A + B -> C"
    k: {value: 2, unit: "M-1 s-1"}
  - id: Testauthor_2099#rate-2
    type: rate
    page: 1
    reaction: "A -> B"
    k: {value: 3.5, unit: s-1}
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
  - id: Testauthor_2099#finding-1
    type: finding
    page: 2
    statement: "Oxygen is depleted within the pulse."
    time: {value: 0, unit: ""}
"""


@pytest.fixture
def root(tmp_path):
    dst = tmp_path / "base"
    shutil.copytree(FIXTURE, dst)
    return dst


def put(root, text=TEXT):
    (root / PAPER / "records.yaml").write_bytes(text.encode("utf-8"))


def fresh(root, text=TEXT):
    """Write records.yaml and build the db files; return the root."""
    put(root, text)
    assert build.db_main(root) == 0
    return root


def db_errors(root):
    return [str(e) for e in check.records_db_errors(root)]


def connect(sql):
    conn = sqlite3.connect(":memory:")
    conn.executescript(sql)
    return conn


# ---- the database -----------------------------------------------------------

def test_rows_columns_and_child_tables(root):
    put(root)
    sql, data, errors = build.records_db(root)
    assert errors == []
    conn = connect(sql)
    rows = conn.execute("SELECT id, paper, type, num, page, reaction, species, particle, statement, "
                        "verified_date, verified_page, note FROM records").fetchall()
    by_id = {r[0]: r for r in rows}
    assert len(rows) == 6
    assert by_id["Testauthor_2099#rate-1"] == (
        "Testauthor_2099#rate-1", "Testauthor_2099", "rate", 1, 2, "e-aq + O2 -> O2.-", None, None, None,
        "2026-11-24", 2, 'it\'s "measured"')
    assert by_id["Testauthor_2099#gvalue-1"][6] == "•OH" and by_id["Testauthor_2099#gvalue-1"][9] is None
    assert by_id["Testauthor_2099#beam-1"][7] == "electron"
    assert by_id["Testauthor_2099#finding-1"][8] == "Oxygen is depleted within the pulse."
    assert conn.execute("SELECT name, value, unit FROM quantities WHERE record_id = 'Testauthor_2099#rate-1'"
                        ).fetchall() == [("k", 1.9e10, "M-1 s-1")]
    assert conn.execute("SELECT name, value, unit FROM conditions WHERE record_id = 'Testauthor_2099#rate-1' "
                        "ORDER BY name").fetchall() == [("o2", 21.0, "%"), ("ph", 7.0, "pH")]
    assert conn.execute("SELECT name, value, unit FROM quantities WHERE record_id = 'Testauthor_2099#beam-1'"
                        ).fetchall() == [("energy", 6.0, "MeV")]
    assert conn.execute("SELECT name, value, unit FROM conditions WHERE record_id = 'Testauthor_2099#finding-1'"
                        ).fetchall() == [("time", 0.0, "")]
    assert conn.execute("PRAGMA user_version").fetchone() == (2,)


def test_source_and_figure_columns(root):
    text = TEXT + ('  - id: Testauthor_2099#gvalue-2\n    type: gvalue\n    page: 7\n    source: si\n'
                   '    figure: {name: "Fig. 35", file: "fig-35.json"}\n    species: "H2O2"\n'
                   '    g: {value: 0.7, unit: molecules/100 eV}\n    dose: {value: 10, unit: kGy}\n')
    put(root, text)
    sql, data, errors = build.records_db(root)
    assert errors == []
    conn = connect(sql)
    rows = conn.execute("SELECT id, source, figure_name, figure_file FROM records ORDER BY id").fetchall()
    by_id = {r[0]: r[1:] for r in rows}
    assert by_id["Testauthor_2099#gvalue-2"] == ("si", "Fig. 35", "fig-35.json")
    assert by_id["Testauthor_2099#rate-1"] == ("main", None, None)
    assert records.sqlite_dump(data) == (sql, None)
    assert "source TEXT NOT NULL" in sql and "figure_name TEXT" in sql and "figure_file TEXT" in sql
    with pytest.raises(sqlite3.IntegrityError):
        conn.execute("UPDATE records SET source = 'appendix'")


def test_the_sqlite_file_holds_what_the_sql_says(root):
    put(root)
    sql, data, _ = build.records_db(root)
    dumped, problem = records.sqlite_dump(data)
    assert problem is None and dumped == sql
    # records.sql is a script that rebuilds the same database
    assert records.dump_sql(connect(sql)) == sql


def test_rows_are_sorted_by_paper_type_then_number(root):
    put(root)
    sql, _, _ = build.records_db(root)
    ids = [line.split("VALUES ('")[1].split("'")[0] for line in sql.splitlines()
           if line.startswith("INSERT INTO records ")]
    assert ids == ["Testauthor_2099#beam-1", "Testauthor_2099#finding-1", "Testauthor_2099#gvalue-1",
                   "Testauthor_2099#rate-1", "Testauthor_2099#rate-2", "Testauthor_2099#rate-10"]


def test_the_order_of_records_in_the_yaml_does_not_matter(root):
    put(root)
    first = build.records_db(root)
    head, _, body = TEXT.partition("records:\n")
    items = ["  - id" + part for part in body.split("  - id")[1:]]
    put(root, head + "records:\n" + "".join(reversed(items)))
    assert build.records_db(root)[:2] == first[:2]


def test_two_builds_give_the_same_bytes(root):
    put(root)
    assert build.records_db(root)[:2] == build.records_db(root)[:2]
    sql, data, _ = build.records_db(root)
    assert data[:16] == b"SQLite format 3\x00"
    assert "20" not in sql.split("BEGIN;")[0].replace("2099", "")  # no date or timestamp in the header


def test_two_runs_of_the_command_give_identical_files(root, tmp_path):
    put(root)
    # the tool reads papers/ under ROOT; run it as a separate process each time
    env = {k: v for k, v in os.environ.items() if k != "PYTHONHASHSEED"}
    outs = []
    for seed in ("1", "2"):
        for name in ("records.sql", "records.sqlite"):
            (root / name).unlink(missing_ok=True)
        run = subprocess.run([sys.executable, str(TOOLS / "build.py"), "db", str(root)], env={**env, "PYTHONHASHSEED": seed},
                             capture_output=True, text=True)
        assert run.returncode == 0, run.stdout + run.stderr
        outs.append(((root / "records.sql").read_bytes(), (root / "records.sqlite").read_bytes()))
    assert outs[0] == outs[1]


def test_a_base_without_records_gives_an_empty_database(root):
    sql, data, errors = build.records_db(root)
    assert errors == []
    assert connect(sql).execute("SELECT count(*) FROM records").fetchone() == (0,)
    assert records.sqlite_dump(data) == (sql, None)


def test_invalid_records_write_nothing(root, capsys):
    put(root, "schema_version: 2\nrecords:\n  - id: x\n    k: {value 1}\n")
    assert build.db_main(root) == 1
    assert "records.yaml: line 4" in capsys.readouterr().out
    assert not (root / "records.sql").exists() and not (root / "records.sqlite").exists()


def test_main_runs_the_db_command(root, capsys):
    put(root)
    assert build.main(["build.py", "db", str(root)]) == 0
    assert (root / "records.sql").is_file() and (root / "records.sqlite").is_file()
    assert "wrote records.sqlite and records.sql" in capsys.readouterr().out


# ---- check.py ---------------------------------------------------------------

def test_check_passes_when_the_files_are_fresh(root):
    fresh(root)
    assert check.check(root)[0] == []


def test_check_needs_nothing_without_records_or_files(root):
    assert db_errors(root) == []


def test_check_fails_when_the_files_are_missing(root):
    put(root)
    errors = db_errors(root)
    assert any("records.sql: missing" in e for e in errors) and any("records.sqlite: missing" in e for e in errors)
    assert all("build.py db" in e for e in errors)


def test_check_fails_when_records_sql_differs(root):
    fresh(root)
    sql = root / "records.sql"
    sql.write_bytes(sql.read_bytes().replace(b"'electron'", b"'proton'"))
    errors = db_errors(root)
    assert len(errors) == 1 and "records.sql: differs from a fresh dump" in errors[0]


def test_check_fails_when_a_record_changed_after_the_build(root):
    fresh(root)
    put(root, TEXT.replace("value: 3.5", "value: 3.6"))
    errors = db_errors(root)
    assert len(errors) == 2 and "records.sql: differs" in errors[0] and "records.sqlite: content differs" in errors[1]
    assert any("records.sql" in e for e in (str(x) for x in check.check(root)[0]))


def test_check_fails_when_a_records_yaml_is_removed(root):
    fresh(root)
    (root / PAPER / "records.yaml").unlink()
    assert any("records.sql: differs" in e for e in db_errors(root))


def test_check_fails_when_the_sqlite_content_differs(root):
    fresh(root)
    conn = sqlite3.connect(root / "records.sqlite")
    conn.execute("UPDATE records SET page = 1 WHERE id = 'Testauthor_2099#rate-1'")
    conn.commit()
    conn.close()
    errors = db_errors(root)
    assert len(errors) == 1 and "records.sqlite: content differs" in errors[0]


def test_check_fails_when_the_sqlite_is_not_a_database(root):
    fresh(root)
    (root / "records.sqlite").write_bytes(b"not a database" * 100)
    errors = db_errors(root)
    assert len(errors) == 1 and "records.sqlite: not a readable records database" in errors[0]


def test_the_sqlite_header_is_not_compared(root):
    # the file change counter and version fields differ between SQLite versions; the content does not
    fresh(root)
    path = root / "records.sqlite"
    data = bytearray(path.read_bytes())
    data[24:28] = (7).to_bytes(4, "big")      # file change counter
    data[92:100] = (7).to_bytes(4, "big") * 2  # version-valid-for, SQLite version number
    path.write_bytes(bytes(data))
    assert db_errors(root) == []


def test_invalid_records_are_reported_once_not_as_a_stale_db(root):
    fresh(root)
    put(root, "schema_version: 2\nrecords:\n  - id: x\n    k: {value 1}\n")
    assert db_errors(root) == []
    assert any(e.kind == "records" for e in check.check(root)[0])


def test_db_errors_are_not_about_a_paper(root):
    put(root)
    errors = check.records_db_errors(root)
    assert errors and all(e.paper is None and e.kind == "generated" for e in errors)


# ---- the repository ---------------------------------------------------------

def test_the_committed_files_are_fresh():
    assert (REPO / "records.sql").is_file() and (REPO / "records.sqlite").is_file()
    assert db_errors(REPO) == []


def test_gitattributes_marks_the_sqlite_as_binary():
    lines = (REPO / ".gitattributes").read_text(encoding="utf-8").splitlines()
    assert "records.sqlite binary" in [l.strip() for l in lines]


# ---- authors ----------------------------------------------------------------

def test_authors_tables_from_cards_and_bib(root):
    card = root / PAPER / "card.md"
    card.write_text(card.read_text(encoding="utf-8").replace(
        "authors: [Testauthor A., Example B.]", "authors: [Testauthor  A.,   da Silva G., Müller K.]"), encoding="utf-8")
    bib = root / "library.bib"
    bib.write_text(bib.read_text(encoding="utf-8").replace(
        "author = {Testauthor A. and Example B.}",
        "author = {Testauthor, Alice and {da Silva}, Gabriel and Mueller, Karl}"), encoding="utf-8")
    sql, data, errors = build.records_db(root)
    assert errors == []
    conn = connect(sql)
    assert conn.execute("SELECT name, full_name FROM authors ORDER BY name").fetchall() == [
        ("Müller K.", None),  # surname differs (ue vs ü): no match, no guess
        ("Testauthor A.", "Testauthor, Alice"),  # whitespace collapsed; full name from the bib
        ("da Silva G.", "da Silva, Gabriel"),
    ]
    assert conn.execute("SELECT paper, author, position FROM paper_authors ORDER BY position").fetchall() == [
        ("Testauthor_2099", "Testauthor A.", 1), ("Testauthor_2099", "da Silva G.", 2), ("Testauthor_2099", "Müller K.", 3)]
    assert records.sqlite_dump(data) == (sql, None)


def test_authors_toml_adds_columns_and_overrides_the_full_name(root):
    (root / "authors.toml").write_text(
        '["Testauthor A."]\nfull_name = "Testauthor, Alice B."\norcid = "0000-0002-1825-0097"\n'
        'affiliation = "Univ. of Fixtures"\nemail = "a@example.org"\n\n["Nobody N."]\norcid = "0000-0002-1825-0097"\n',
        encoding="utf-8")
    bib = root / "library.bib"
    bib.write_text(bib.read_text(encoding="utf-8").replace(
        "author = {Testauthor A. and Example B.}", "author = {Testauthor, Alice and Example, Bob}"), encoding="utf-8")
    sql, data, errors = build.records_db(root)
    assert errors == []
    conn = connect(sql)
    assert [c[1] for c in conn.execute("PRAGMA table_info(authors)")] == ["name", "full_name", "orcid", "affiliation", "email"]
    assert conn.execute("SELECT name, full_name, orcid, affiliation, email FROM authors ORDER BY name").fetchall() == [
        ("Example B.", "Example, Bob", None, None, None),  # no details: the bib-derived name stays
        ("Testauthor A.", "Testauthor, Alice B.", "0000-0002-1825-0097", "Univ. of Fixtures", "a@example.org"),
    ]  # the override wins; "Nobody N." is on no card, so it gets no row
    assert records.sqlite_dump(data) == (sql, None)
    assert build.records_db(root)[:2] == (sql, data)


def test_a_malformed_authors_toml_writes_nothing(root, capsys):
    (root / "authors.toml").write_text("[broken\n", encoding="utf-8")
    assert build.db_main(root) == 1
    assert "authors.toml" in capsys.readouterr().out
    assert not (root / "records.sql").exists()


def test_check_fails_when_authors_toml_changed_after_the_build(root):
    fresh(root)
    assert db_errors(root) == []
    (root / "authors.toml").write_text('["Testauthor A."]\nemail = "a@example.org"\n', encoding="utf-8")
    assert db_errors(root) != []
    assert build.db_main(root) == 0
    assert db_errors(root) == []


def test_author_full_name_conflict_keeps_the_longest_then_alphabetical():
    conn = records.build_db([], [("A_2000", [("Doe J.", "Doe, J"), ("Roe R.", "Roe, Rob")]),
                                 ("B_2001", [("Doe J.", "Doe, John"), ("Roe R.", "Roe, Bob")])])
    assert conn.execute("SELECT name, full_name FROM authors ORDER BY name").fetchall() == [
        ("Doe J.", "Doe, John"), ("Roe R.", "Roe, Bob")]


def test_author_normalisation_and_surname_helpers():
    assert build.normalise_author("  Winchell   L.  J. ") == "Winchell L. J."
    assert build.card_surname("da Silva G.") == "da Silva"
    assert build.card_surname("Winchell L. J.") == "Winchell"
    assert build.card_surname("Cui J.-P.") == "Cui"
    assert build.bib_authors("{Cui, Junkui and {La Tessa}, Chiara and others}") == [("Cui", "Cui, Junkui"), ("La Tessa", "La Tessa, Chiara")]


def test_check_fails_when_the_authors_tables_are_stale(root):
    fresh(root)
    assert db_errors(root) == []
    card = root / PAPER / "card.md"
    card.write_text(card.read_text(encoding="utf-8").replace("Example B.", "Newcomer N."), encoding="utf-8")
    assert db_errors(root) != []
    assert build.db_main(root) == 0
    assert db_errors(root) == []
