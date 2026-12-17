//! `merlit build db`, ported from tests/test_records_db.py: the database a temp copy of
//! tests/fixture gives (rows, child tables, authors tables, sort order, same bytes twice), the
//! command (writes both files, or nothing on an error).
//! The rows and the SQL text are the core's (crates/core/src/records_db.rs, with the author-name
//! conflict rule); the check tests of test_records_db.py are in tests/check.rs.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use merlit_cli::build::db::{self, Database};
use rusqlite::types::Value as Sql;
use rusqlite::Connection;

const PAPER: &str = "papers/2099_Testauthor_synthetic_paper";

const TEXT: &str = "\
schema_version: 2
records:
  - id: Testauthor_2099#rate-1
    type: rate
    page: 2
    reaction: \"e-aq + O2 -> O2.-\"
    k: {value: 1.9e10, unit: \"M-1 s-1\"}
    o2: {value: 21, unit: \"%\"}
    ph: {value: 7, unit: pH}
    verified: {date: 2026-11-24, page: 2}
    note: 'it''s \"measured\"'
  - id: Testauthor_2099#rate-10
    type: rate
    page: 1
    reaction: \"A + B -> C\"
    k: {value: 2, unit: \"M-1 s-1\"}
  - id: Testauthor_2099#rate-2
    type: rate
    page: 1
    reaction: \"A -> B\"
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
    pulse_length: {value: 1, unit: \"µs\"}
    frequency: {value: 100, unit: Hz}
  - id: Testauthor_2099#finding-1
    type: finding
    page: 2
    statement: \"Oxygen is depleted within the pulse.\"
    time: {value: 0, unit: \"\"}
";

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap().to_path_buf()
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dest = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &dest);
        } else {
            std::fs::copy(e.path(), dest).unwrap();
        }
    }
}

/// A temp copy of tests/fixture (the `root` fixture of the Python tests).
fn root(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("merlit-records-db-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    copy_dir(&repo_root().join("tests").join("fixture"), &d);
    d
}

fn put(root: &Path, text: &str) {
    std::fs::write(root.join(PAPER).join("records.yaml"), text).unwrap();
}

fn built(root: &Path) -> Database {
    db::build(root).unwrap_or_else(|e| panic!("{e:?}"))
}

/// records.sql run as a script (records.py `connect`).
fn connect(sql: &str) -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(sql).unwrap();
    conn
}

fn rows(conn: &Connection, query: &str) -> Vec<Vec<Sql>> {
    let mut stmt = conn.prepare(query).unwrap();
    let n = stmt.column_count();
    stmt.query_map([], |r| (0..n).map(|i| r.get::<_, Sql>(i)).collect()).unwrap().map(Result::unwrap).collect()
}

fn t(s: &str) -> Sql {
    Sql::Text(s.into())
}

fn bin(root: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_merlit")).arg("--root").arg(root).args(["build", "db"]).output().unwrap()
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n") + &String::from_utf8_lossy(&o.stderr)
}

fn replace_in(path: &Path, from: &str, to: &str) {
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.contains(from), "{from} in {}", path.display());
    std::fs::write(path, text.replace(from, to)).unwrap();
}

// ---- the database -----------------------------------------------------------

// test_rows_columns_and_child_tables
#[test]
fn rows_columns_and_child_tables() {
    let root = root("rows");
    put(&root, TEXT);
    let conn = connect(&built(&root).sql);
    let all = rows(
        &conn,
        "SELECT id, paper, type, num, page, reaction, species, particle, statement, verified_date, verified_page, note FROM records",
    );
    assert_eq!(all.len(), 6);
    let by_id = |id: &str| all.iter().find(|r| r[0] == t(id)).unwrap().clone();
    assert_eq!(
        by_id("Testauthor_2099#rate-1"),
        vec![
            t("Testauthor_2099#rate-1"),
            t("Testauthor_2099"),
            t("rate"),
            Sql::Integer(1),
            Sql::Integer(2),
            t("e-aq + O2 -> O2.-"),
            Sql::Null,
            Sql::Null,
            Sql::Null,
            t("2026-11-24"),
            Sql::Integer(2),
            t("it's \"measured\""),
        ]
    );
    let g = by_id("Testauthor_2099#gvalue-1");
    assert!(g[6] == t("•OH") && g[9] == Sql::Null);
    assert_eq!(by_id("Testauthor_2099#beam-1")[7], t("electron"));
    assert_eq!(by_id("Testauthor_2099#finding-1")[8], t("Oxygen is depleted within the pulse."));
    let child = |table: &str, id: &str| {
        rows(&conn, &format!("SELECT name, value, unit FROM {table} WHERE record_id = '{id}' ORDER BY name"))
    };
    assert_eq!(child("quantities", "Testauthor_2099#rate-1"), [vec![t("k"), Sql::Real(1.9e10), t("M-1 s-1")]]);
    assert_eq!(
        child("conditions", "Testauthor_2099#rate-1"),
        [vec![t("o2"), Sql::Real(21.0), t("%")], vec![t("ph"), Sql::Real(7.0), t("pH")]]
    );
    assert_eq!(child("quantities", "Testauthor_2099#beam-1"), [vec![t("energy"), Sql::Real(6.0), t("MeV")]]);
    assert_eq!(child("conditions", "Testauthor_2099#finding-1"), [vec![t("time"), Sql::Real(0.0), t("")]]);
    assert_eq!(rows(&conn, "PRAGMA user_version"), [vec![Sql::Integer(2)]]);
    let _ = std::fs::remove_dir_all(&root);
}

// test_source_and_figure_columns
#[test]
fn source_and_figure_columns() {
    let root = root("source");
    put(
        &root,
        &format!(
            "{TEXT}  - id: Testauthor_2099#gvalue-2\n    type: gvalue\n    page: 7\n    source: si\n    \
             figure: {{name: \"Fig. 35\", file: \"fig-35.json\"}}\n    species: \"H2O2\"\n    \
             g: {{value: 0.7, unit: molecules/100 eV}}\n    dose: {{value: 10, unit: kGy}}\n"
        ),
    );
    let Database { sql, sqlite } = built(&root);
    let conn = connect(&sql);
    let all = rows(&conn, "SELECT id, source, figure_name, figure_file FROM records ORDER BY id");
    let by_id = |id: &str| all.iter().find(|r| r[0] == t(id)).unwrap()[1..].to_vec();
    assert_eq!(by_id("Testauthor_2099#gvalue-2"), [t("si"), t("Fig. 35"), t("fig-35.json")]);
    assert_eq!(by_id("Testauthor_2099#rate-1"), [t("main"), Sql::Null, Sql::Null]);
    assert_eq!(db::sqlite_dump(&sqlite), Ok(sql.clone()));
    assert!(
        sql.contains("source TEXT NOT NULL") && sql.contains("figure_name TEXT") && sql.contains("figure_file TEXT")
    );
    let e = conn.execute("UPDATE records SET source = 'appendix'", []).unwrap_err();
    assert!(e.to_string().contains("CHECK constraint failed"), "{e}");
    let _ = std::fs::remove_dir_all(&root);
}

// test_the_sqlite_file_holds_what_the_sql_says
#[test]
fn the_sqlite_file_holds_what_the_sql_says() {
    let root = root("holds");
    put(&root, TEXT);
    let Database { sql, sqlite } = built(&root);
    assert_eq!(db::sqlite_dump(&sqlite), Ok(sql.clone()));
    // records.sql is a script that rebuilds the same database
    assert_eq!(db::dump(&connect(&sql)).unwrap(), sql);
    let _ = std::fs::remove_dir_all(&root);
}

// test_rows_are_sorted_by_paper_type_then_number
#[test]
fn rows_are_sorted_by_paper_type_then_number() {
    let root = root("sorted");
    put(&root, TEXT);
    let sql = built(&root).sql;
    let ids: Vec<&str> = sql
        .lines()
        .filter(|l| l.starts_with("INSERT INTO records "))
        .map(|l| l.split("VALUES ('").nth(1).unwrap().split('\'').next().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "Testauthor_2099#beam-1",
            "Testauthor_2099#finding-1",
            "Testauthor_2099#gvalue-1",
            "Testauthor_2099#rate-1",
            "Testauthor_2099#rate-2",
            "Testauthor_2099#rate-10"
        ]
    );
    let _ = std::fs::remove_dir_all(&root);
}

// test_the_order_of_records_in_the_yaml_does_not_matter
#[test]
fn the_order_of_records_in_the_yaml_does_not_matter() {
    let root = root("order");
    put(&root, TEXT);
    let first = built(&root);
    let (head, body) = TEXT.split_once("records:\n").unwrap();
    let items: Vec<String> = body.split("  - id").skip(1).map(|p| format!("  - id{p}")).collect();
    put(&root, &format!("{head}records:\n{}", items.iter().rev().cloned().collect::<String>()));
    assert_eq!(built(&root), first);
    let _ = std::fs::remove_dir_all(&root);
}

// test_two_builds_give_the_same_bytes
// scenario: generated-files/Same base gives the same bytes
#[test]
fn two_builds_give_the_same_bytes() {
    let root = root("twice");
    put(&root, TEXT);
    assert_eq!(built(&root), built(&root));
    let Database { sql, sqlite } = built(&root);
    assert_eq!(&sqlite[..16], b"SQLite format 3\0");
    // no date or timestamp in the header
    assert!(!sql.split("BEGIN;").next().unwrap().replace("2099", "").contains("20"));
    let _ = std::fs::remove_dir_all(&root);
}

// test_two_runs_of_the_command_give_identical_files (two processes)
#[test]
fn two_runs_of_the_command_give_identical_files() {
    let root = root("runs");
    put(&root, TEXT);
    let mut outs = vec![];
    for _ in 0..2 {
        for name in ["records.sql", "records.sqlite"] {
            let _ = std::fs::remove_file(root.join(name));
        }
        let o = bin(&root);
        assert!(o.status.success(), "{}", out(&o));
        outs.push((
            std::fs::read(root.join("records.sql")).unwrap(),
            std::fs::read(root.join("records.sqlite")).unwrap(),
        ));
    }
    assert_eq!(outs[0], outs[1]);
    let _ = std::fs::remove_dir_all(&root);
}

// test_a_base_without_records_gives_an_empty_database
// scenario: generated-files/Base without records gives an empty database
#[test]
fn a_base_without_records_gives_an_empty_database() {
    let root = root("empty");
    let Database { sql, sqlite } = built(&root);
    assert_eq!(rows(&connect(&sql), "SELECT count(*) FROM records"), [vec![Sql::Integer(0)]]);
    assert_eq!(db::sqlite_dump(&sqlite), Ok(sql));
    let _ = std::fs::remove_dir_all(&root);
}

// test_invalid_records_write_nothing (exit 1, the error with its line)
// scenario: generated-files/Invalid records write nothing
#[test]
fn invalid_records_write_nothing() {
    let root = root("invalid");
    put(&root, "schema_version: 2\nrecords:\n  - id: x\n    k: {value 1}\n");
    let o = bin(&root);
    assert_eq!(o.status.code(), Some(1));
    let text = out(&o);
    assert!(text.contains("records.yaml: line 4") && text.ends_with("not written: fix records.yaml first\n"), "{text}");
    assert!(!root.join("records.sql").exists() && !root.join("records.sqlite").exists());
    let _ = std::fs::remove_dir_all(&root);
}

// test_main_runs_the_db_command
// scenario: generated-files/Both files are written
#[test]
fn the_command_writes_both_files() {
    let root = root("main");
    put(&root, TEXT);
    let o = bin(&root);
    assert!(o.status.success());
    assert_eq!(out(&o), "wrote records.sqlite and records.sql\n");
    let Database { sql, sqlite } = built(&root);
    assert_eq!(std::fs::read_to_string(root.join("records.sql")).unwrap(), sql);
    assert_eq!(std::fs::read(root.join("records.sqlite")).unwrap(), sqlite);
    let _ = std::fs::remove_dir_all(&root);
}

// ---- the repository files ---------------------------------------------------

// test_gitattributes_marks_the_sqlite_as_binary
#[test]
fn gitattributes_marks_the_sqlite_as_binary() {
    let text = std::fs::read_to_string(repo_root().join(".gitattributes")).unwrap();
    assert!(text.lines().any(|l| l.trim() == "records.sqlite binary"));
}

// ---- figures ----------------------------------------------------------------

const FIGURES_A: &str = "\
schema_version: 1
screened: 2026-12-10
figures:
  - id: \"si-img-0.jpeg\"
    source: si
    page: 2
    name: \"Fig. S1\"
    kind: bar
    hint: none
  - id: \"img-3.jpeg\"
    page: 5
    name: \"Fig. 3\"
    kind: line
    panels: [\"a\", \"b\"]
    hint: gvalue
    digitised:
      - panel: \"a\"
        export: \"fig-3a.json\"
        overlay: \"fig-3a.overlay.png\"
        figure_json: \"fig-3a.figure.json\"
        image: \"fig-3a.png\"
        method: auto
        by: \"claude\"
        tool: \"digiplot 1.0.0\"
        date: 2026-12-10
        x: {quantity: \"dose\", unit: \"Gy\"}
        y: {quantity: \"g\", unit: \"molecules/100 eV\"}
        note: \"read-off about 2 %\"
        records: []
        verified: {date: 2026-12-11}
      - export: \"fig-3b.csv\"
        overlay: \"fig-3b.overlay.png\"
        figure_json: \"fig-3b.figure.json\"
        image: \"fig-3b.png\"
        method: manual
        by: \"rtonneau\"
        tool: \"digiplot 1.0.0\"
        date: 2026-12-12
        x: {quantity: \"time\", unit: \"s\"}
        y: {quantity: \"g\", unit: \"u\"}
        records: []
";

const FIGURES_B: &str = "\
schema_version: 1
figures:
  - id: \"img-0.jpeg\"
    page: 1
    name: \"Fig. 1\"
    kind: scatter
    hint: rate
";

// the figures and digitisations tables: content, order, same bytes twice
#[test]
fn figures_and_digitisations_tables() {
    let root = root("figures");
    // a second paper (key Another_2098), written after the first so the order is by key, not by creation
    let other = root.join("papers/2098_Another_paper");
    std::fs::create_dir_all(&other).unwrap();
    let card = std::fs::read_to_string(root.join(PAPER).join("card.md")).unwrap();
    std::fs::write(other.join("card.md"), card.replace("key: Testauthor_2099", "key: Another_2098")).unwrap();
    std::fs::write(other.join("figures.yaml"), FIGURES_B).unwrap();
    std::fs::write(root.join(PAPER).join("figures.yaml"), FIGURES_A).unwrap();
    let first = built(&root);
    assert_eq!(built(&root), first);
    assert_eq!(db::sqlite_dump(&first.sqlite), Ok(first.sql.clone()));
    let conn = connect(&first.sql);
    let (i, n) = (Sql::Integer, Sql::Null);
    assert_eq!(
        rows(&conn, "SELECT paper, id, source, page, name, kind, panels, hint, screened FROM figures"),
        [
            vec![
                t("Another_2098"),
                t("img-0.jpeg"),
                t("main"),
                i(1),
                t("Fig. 1"),
                t("scatter"),
                t(""),
                t("rate"),
                n.clone()
            ],
            vec![
                t("Testauthor_2099"),
                t("img-3.jpeg"),
                t("main"),
                i(5),
                t("Fig. 3"),
                t("line"),
                t("a, b"),
                t("gvalue"),
                t("2026-12-10")
            ],
            vec![
                t("Testauthor_2099"),
                t("si-img-0.jpeg"),
                t("si"),
                i(2),
                t("Fig. S1"),
                t("bar"),
                t(""),
                t("none"),
                t("2026-12-10")
            ],
        ]
    );
    assert_eq!(
        rows(
            &conn,
            "SELECT paper, figure_id, position, panel, export, method, by, tool, date, x_quantity, x_unit, y_quantity, y_unit, note, verified_date \
             FROM digitisations"
        ),
        [
            vec![
                t("Testauthor_2099"), t("img-3.jpeg"), i(1), t("a"), t("fig-3a.json"), t("auto"), t("claude"), t("digiplot 1.0.0"),
                t("2026-12-10"), t("dose"), t("Gy"), t("g"), t("molecules/100 eV"), t("read-off about 2 %"), t("2026-12-11"),
            ],
            vec![
                t("Testauthor_2099"), t("img-3.jpeg"), i(2), n.clone(), t("fig-3b.csv"), t("manual"), t("rtonneau"), t("digiplot 1.0.0"),
                t("2026-12-12"), t("time"), t("s"), t("g"), t("u"), n.clone(), n,
            ],
        ]
    );
    // an invalid figures.yaml writes nothing
    std::fs::write(other.join("figures.yaml"), "schema_version: 1\n").unwrap();
    let o = bin(&root);
    assert_eq!(o.status.code(), Some(1));
    assert!(out(&o).contains("figures.yaml: line"), "{}", out(&o));
    let _ = std::fs::remove_dir_all(&root);
}

// ---- authors ----------------------------------------------------------------

// test_authors_tables_from_cards_and_bib
#[test]
fn authors_tables_from_cards_and_bib() {
    let root = root("authors");
    replace_in(
        &root.join(PAPER).join("card.md"),
        "authors: [Testauthor A., Example B.]",
        "authors: [Testauthor  A.,   da Silva G., Müller K.]",
    );
    replace_in(
        &root.join("library.bib"),
        "author = {Testauthor A. and Example B.}",
        "author = {Testauthor, Alice and {da Silva}, Gabriel and Mueller, Karl}",
    );
    let Database { sql, sqlite } = built(&root);
    let conn = connect(&sql);
    assert_eq!(
        rows(&conn, "SELECT name, full_name FROM authors ORDER BY name"),
        [
            vec![t("Müller K."), Sql::Null], // surname differs (ue vs ü): no match, no guess
            vec![t("Testauthor A."), t("Testauthor, Alice")], // whitespace collapsed; full name from the bib
            vec![t("da Silva G."), t("da Silva, Gabriel")],
        ]
    );
    assert_eq!(
        rows(&conn, "SELECT paper, author, position FROM paper_authors ORDER BY position"),
        [
            vec![t("Testauthor_2099"), t("Testauthor A."), Sql::Integer(1)],
            vec![t("Testauthor_2099"), t("da Silva G."), Sql::Integer(2)],
            vec![t("Testauthor_2099"), t("Müller K."), Sql::Integer(3)],
        ]
    );
    assert_eq!(db::sqlite_dump(&sqlite), Ok(sql));
    let _ = std::fs::remove_dir_all(&root);
}

// test_authors_toml_adds_columns_and_overrides_the_full_name
#[test]
fn authors_toml_adds_columns_and_overrides_the_full_name() {
    let root = root("authors-toml");
    std::fs::write(
        root.join("authors.toml"),
        "[\"Testauthor A.\"]\nfull_name = \"Testauthor, Alice B.\"\norcid = \"0000-0002-1825-0097\"\n\
         affiliation = \"Univ. of Fixtures\"\nemail = \"a@example.org\"\n\n[\"Nobody N.\"]\norcid = \"0000-0002-1825-0097\"\n",
    )
    .unwrap();
    replace_in(
        &root.join("library.bib"),
        "author = {Testauthor A. and Example B.}",
        "author = {Testauthor, Alice and Example, Bob}",
    );
    let first = built(&root);
    let conn = connect(&first.sql);
    let columns: Vec<Sql> = rows(&conn, "PRAGMA table_info(authors)").into_iter().map(|r| r[1].clone()).collect();
    assert_eq!(columns, ["name", "full_name", "orcid", "affiliation", "email"].map(t));
    // no details: the bib-derived name stays; the override wins; "Nobody N." is on no card: no row
    assert_eq!(
        rows(&conn, "SELECT name, full_name, orcid, affiliation, email FROM authors ORDER BY name"),
        [
            vec![t("Example B."), t("Example, Bob"), Sql::Null, Sql::Null, Sql::Null],
            vec![
                t("Testauthor A."),
                t("Testauthor, Alice B."),
                t("0000-0002-1825-0097"),
                t("Univ. of Fixtures"),
                t("a@example.org")
            ],
        ]
    );
    assert_eq!(db::sqlite_dump(&first.sqlite), Ok(first.sql.clone()));
    assert_eq!(built(&root), first);
    let _ = std::fs::remove_dir_all(&root);
}

// test_a_malformed_authors_toml_writes_nothing
// scenario: generated-files/Malformed author list writes nothing
#[test]
fn a_malformed_authors_toml_writes_nothing() {
    let root = root("authors-bad");
    std::fs::write(root.join("authors.toml"), "[broken\n").unwrap();
    let o = bin(&root);
    assert_eq!(o.status.code(), Some(1));
    assert!(out(&o).contains("authors.toml"), "{}", out(&o));
    assert!(!root.join("records.sql").exists());
    let _ = std::fs::remove_dir_all(&root);
}
