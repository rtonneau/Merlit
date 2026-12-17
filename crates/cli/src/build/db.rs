//! `merlit build db`: `records.sql` and `records.sqlite` at the repository root, from every
//! paper's `records.yaml` and the cards' authors (with `authors.toml`), as `build.py db` wrote
//! them: the same bytes for the same base. The rows, the schema and the SQL text are the core's
//! (`merlit_core::records_db`); this module reads the files, builds the SQLite database in
//! memory (records.py's steps: page size 4096, the schema, the rows in one transaction, `VACUUM`)
//! and writes both files. Nothing is written when a `records.yaml` or `authors.toml` has an error.
//!
//! The Dashboard server runs [`run`] in-process after an edit that changes the authors tables.

use std::io::Write;
use std::path::Path;

use merlit_core::authors;
use merlit_core::figures::{self, FigureList};
use merlit_core::records::{self, Doc};
use merlit_core::records_db::{self, Cell, Rows};
use rusqlite::types::{Value as SqlValue, ValueRef};
use rusqlite::{params_from_iter, Connection, MAIN_DB};

use super::{card_folders, card_key, load_records, paper_file};
use crate::source::DiskSource;

/// The two files of a fresh build.
#[derive(Debug, Clone, PartialEq)]
pub struct Database {
    /// The text of `records.sql`.
    pub sql: String,
    /// The bytes of `records.sqlite`.
    pub sqlite: Vec<u8>,
}

/// build.py `records_docs`: [(card key, parsed records.yaml)] of every paper that has one, by
/// folder, and the errors (each `<path>: ...`): parse errors, a card without a key, then the
/// schema checks (not the pages: the base check compares them with the `.lite.md`).
pub fn records_docs(root: &Path) -> (Vec<(String, Doc)>, Vec<String>) {
    let (mut docs, mut errors) = (Vec::new(), Vec::new());
    for folder in card_folders(root) {
        let Some((doc, mut errs)) = load_records(root, &folder) else { continue };
        let key = card_key(root, &folder);
        let path = paper_file(root, &folder, records::RECORDS_NAME);
        if key.is_none() {
            errs.push(format!("{}: the card has no key", path.display()));
        }
        if errs.is_empty() {
            errs = records::validate(&doc, key.as_deref(), None, None)
                .iter()
                .map(|e| format!("{}: {e}", path.display()))
                .collect();
        }
        errors.extend(errs);
        docs.push((key.unwrap_or_default(), doc));
    }
    (docs, errors)
}

/// [(card key, valid figures.yaml)] of every paper that has one, by folder, and the errors (each
/// `<path>: ...`): an unreadable file, a schema error, a card without a key.
pub fn figures_docs(root: &Path) -> (Vec<(String, FigureList)>, Vec<String>) {
    let (mut lists, mut errors) = (Vec::new(), Vec::new());
    for folder in card_folders(root) {
        let path = paper_file(root, &folder, figures::FIGURES_NAME);
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let key = card_key(root, &folder);
        let Some(text) = String::from_utf8(bytes).ok() else {
            errors.push(format!("{}: not UTF-8 text", path.display()));
            continue;
        };
        match figures::load(&text, key.as_deref()) {
            Ok(list) if key.is_some() => lists.push((key.unwrap_or_default(), list)),
            Ok(_) => errors.push(format!("{}: the card has no key", path.display())),
            Err(es) => errors.extend(es.iter().map(|e| format!("{}: {e}", path.display()))),
        }
    }
    (lists, errors)
}

fn sql_value(c: &Cell) -> SqlValue {
    match c {
        Cell::Null => SqlValue::Null,
        Cell::Int(i) => SqlValue::Integer(*i),
        Cell::Real(f) => SqlValue::Real(*f),
        Cell::Text(t) => SqlValue::Text(t.clone()),
    }
}

/// `INSERT INTO <table> VALUES (?, ...)` for rows of `n` values.
fn inserter<'c>(conn: &'c Connection, table: &str, n: usize) -> rusqlite::Result<rusqlite::Statement<'c>> {
    conn.prepare(&format!("INSERT INTO {table} VALUES ({})", vec!["?"; n].join(", ")))
}

fn insert(stmt: &mut rusqlite::Statement<'_>, rows: &[Vec<Cell>]) -> rusqlite::Result<()> {
    for row in rows {
        stmt.execute(params_from_iter(row.iter().map(sql_value)))?;
    }
    Ok(())
}

/// The database of `rows`, in memory, built as records.py `build_db` built it.
pub fn connect(rows: &Rows) -> rusqlite::Result<Connection> {
    let mut conn = Connection::open_in_memory()?;
    // Python's sqlite3 leaves foreign keys off; the bundled SQLite turns them on by default.
    conn.execute_batch("PRAGMA foreign_keys = OFF")?;
    conn.execute_batch("PRAGMA page_size = 4096")?;
    conn.execute_batch(records_db::SCHEMA)?;
    let tx = conn.transaction()?;
    {
        let mut records = inserter(&tx, "records", records_db::RECORD_COLUMNS.len())?;
        let mut quantities = inserter(&tx, "quantities", records_db::CHILD_COLUMNS.len())?;
        let mut conditions = inserter(&tx, "conditions", records_db::CHILD_COLUMNS.len())?;
        for r in &rows.records {
            insert(&mut records, std::slice::from_ref(&r.record))?;
            insert(&mut quantities, &r.quantities)?;
            insert(&mut conditions, &r.conditions)?;
        }
        insert(&mut inserter(&tx, "authors", records_db::AUTHOR_COLUMNS.len())?, &rows.authors)?;
        insert(&mut inserter(&tx, "paper_authors", records_db::PAPER_AUTHOR_COLUMNS.len())?, &rows.paper_authors)?;
        insert(&mut inserter(&tx, "figures", records_db::FIGURE_COLUMNS.len())?, &rows.figures)?;
        insert(&mut inserter(&tx, "digitisations", records_db::DIGITISATION_COLUMNS.len())?, &rows.digitisations)?;
    }
    tx.commit()?;
    conn.execute_batch("VACUUM")?;
    Ok(conn)
}

/// records.py `dump_sql`: the text of `records.sql` from an open database, its rows read back in
/// the fixed order whatever their order in the file.
pub fn dump(conn: &Connection) -> rusqlite::Result<String> {
    let mut out = format!("{}\n{}\nBEGIN;\n", records_db::HEADER, records_db::SCHEMA);
    for (table, columns, query) in records_db::queries() {
        let mut stmt = conn.prepare(&query)?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let mut cells = Vec::with_capacity(columns.len());
            for (i, column) in columns.iter().enumerate() {
                cells.push(match row.get_ref(i)? {
                    ValueRef::Null => Cell::Null,
                    ValueRef::Integer(n) => Cell::Int(n),
                    ValueRef::Real(f) => Cell::Real(f),
                    ValueRef::Text(t) => Cell::Text(String::from_utf8_lossy(t).into_owned()),
                    ValueRef::Blob(_) => {
                        return Err(rusqlite::Error::InvalidColumnType(
                            i,
                            (*column).into(),
                            rusqlite::types::Type::Blob,
                        ))
                    }
                });
            }
            out.push_str(&records_db::insert_line(table, columns, &cells));
        }
    }
    out.push_str("COMMIT;\n");
    Ok(out)
}

/// records.py `sqlite_dump`: the `records.sql` text of the bytes of a `records.sqlite`, or why it
/// is not a database this schema reads.
pub fn sqlite_dump(data: &[u8]) -> Result<String, String> {
    let read = || -> rusqlite::Result<String> {
        let mut conn = Connection::open_in_memory()?;
        conn.deserialize_read_exact(MAIN_DB, data, data.len(), true)?;
        dump(&conn)
    };
    read().map_err(|e| format!("not a readable records database ({e})"))
}

/// build.py `records_db`: a fresh build of both files, or the errors that stop it (records.yaml
/// errors, then an authors.toml error).
pub fn build(root: &Path) -> Result<Database, Vec<String>> {
    let (docs, mut errors) = records_docs(root);
    let (figure_lists, figure_errors) = figures_docs(root);
    errors.extend(figure_errors);
    let details = crate::authors::read_details(root, false).unwrap_or_else(|e| {
        errors.push(e);
        Default::default()
    });
    if !errors.is_empty() {
        return Err(errors);
    }
    let cards = authors::card_authors(&DiskSource::new(root));
    let rows = records_db::rows(&docs, &figure_lists, &cards, &details).map_err(|e| vec![e])?;
    let conn = connect(&rows).map_err(|e| vec![format!("cannot build the database: {e}")])?;
    let sql = dump(&conn).map_err(|e| vec![format!("cannot read the database back: {e}")])?;
    let sqlite = conn.serialize(MAIN_DB).map_err(|e| vec![format!("cannot serialise the database: {e}")])?.to_vec();
    Ok(Database { sql, sqlite })
}

/// The command: build, then write `records.sql` and `records.sqlite`; prints what it did as
/// build.py did (`ERROR <error>` lines and `not written: fix records.yaml first`, exit 1).
pub fn run(root: &Path, out: &mut dyn Write) -> u8 {
    let written = build(root).and_then(|db| {
        std::fs::write(root.join(records_db::SQL_NAME), &db.sql)
            .and_then(|()| std::fs::write(root.join(records_db::DB_NAME), &db.sqlite))
            .map_err(|e| vec![format!("cannot write the database files: {e}")])
    });
    match written {
        Ok(()) => {
            let _ = writeln!(out, "wrote {} and {}", records_db::DB_NAME, records_db::SQL_NAME);
            0
        }
        Err(errors) => {
            for e in errors {
                let _ = writeln!(out, "ERROR {e}");
            }
            let _ = writeln!(out, "not written: fix records.yaml first");
            1
        }
    }
}
