//! The generated files (INDEX.md, library.bib, records.sql, records.sqlite) against a fresh build,
//! and authors.toml.

use std::collections::{BTreeMap, BTreeSet};

use super::{card_folders, Env, Failure, Paths, PAPERS_DIR};
use crate::authors::{self, Entry};
use crate::pytext::universal_newlines;
use crate::records::RECORDS_NAME;
use crate::records_db::{DB_NAME, SQL_NAME};
use crate::source::FileSource;
use crate::{bib, index};

/// A file as UTF-8 text, line breaks untouched; None when it does not read or is not UTF-8.
fn read_utf8(src: &dyn FileSource, rel: &str) -> Option<String> {
    src.read_utf8(rel)
}

/// check.py `generated_errors`: INDEX.md and library.bib missing or different from a fresh build.
pub fn generated_errors(src: &dyn FileSource, paths: &Paths) -> Vec<Failure> {
    let cards = index::load_cards(src, &card_folders(src, paths));
    let mut out = Vec::new();
    for (name, kind) in [(index::NAME, "index"), (bib::NAME, "bib")] {
        let f = paths.show(name);
        if !src.is_file(name) {
            out.push(format!("{f}: missing; run `literarthur build {kind}`"));
            continue;
        }
        let current = read_utf8(src, name);
        let fresh = cards.as_ref().map_err(Clone::clone).and_then(|cards| {
            if kind == "index" {
                Ok(index::index_text(cards))
            } else {
                bib::bib_text(cards, Some(&src.read_text(name).unwrap_or_default()), None)
            }
        });
        match fresh {
            Ok(text) if current.as_deref() == Some(text.as_str()) => {}
            Ok(_) => out.push(format!("{f}: differs from a fresh build; run `literarthur build {kind}`")),
            // a card that is not UTF-8 (reported by the paper check): no build to compare with
            Err(e) => out.push(format!("{f}: not checked ({e}); run `literarthur build {kind}`")),
        }
    }
    out.into_iter().map(|e| Failure::new(e, None, "generated")).collect()
}

/// check.py `records_db_errors`: records.sql and records.sqlite missing or different from a fresh
/// build of the records.yaml files. records.sql is compared as text; records.sqlite by content,
/// through the same ordered dump (its header bytes depend on the SQLite version). Nothing is
/// checked in a base with no records.yaml and neither file, nor when the build stops on an error
/// (the records and authors checks report it).
pub fn records_db_errors(src: &dyn FileSource, env: &dyn Env, paths: &Paths) -> Vec<Failure> {
    let any_records = src.list_dir(PAPERS_DIR).unwrap_or_default().iter().any(|d| {
        let rel = format!("{PAPERS_DIR}/{d}/{RECORDS_NAME}");
        src.is_file(&rel) || src.is_dir(&rel)
    });
    if !(any_records || src.is_file(SQL_NAME) || src.is_file(DB_NAME)) {
        return Vec::new();
    }
    let Some(sql) = env.fresh_records_sql() else { return Vec::new() };
    let hint = "run `literarthur build db`";
    let (sql_file, db_file) = (paths.show(SQL_NAME), paths.show(DB_NAME));
    let mut out = Vec::new();
    if !src.is_file(SQL_NAME) {
        out.push(format!("{sql_file}: missing; {hint}"));
    } else if read_utf8(src, SQL_NAME).as_deref() != Some(sql.as_str()) {
        out.push(format!("{sql_file}: differs from a fresh dump; {hint}"));
    }
    if !src.is_file(DB_NAME) {
        out.push(format!("{db_file}: missing; {hint}"));
    } else {
        match src.read(DB_NAME).map_err(|e| format!("cannot read it ({e})")).and_then(|b| env.sqlite_dump(&b)) {
            Err(problem) => out.push(format!("{db_file}: {problem}; {hint}")),
            Ok(dumped) if dumped != sql => out.push(format!("{db_file}: content differs from a fresh build; {hint}")),
            Ok(_) => {}
        }
    }
    out.into_iter().map(|e| Failure::new(e, None, "generated")).collect()
}

/// authors.py `load`: the entries of authors.toml (none when it is missing), empty fields dropped
/// but entries kept (their names are checked too); Err is `<path>: <reason>`.
pub fn load_authors(src: &dyn FileSource, paths: &Paths) -> Result<BTreeMap<String, Entry>, String> {
    if !src.is_file(authors::FILE) {
        return Ok(BTreeMap::new());
    }
    src.read(authors::FILE)
        .map_err(|e| e.to_string())
        .and_then(|b| String::from_utf8(b).map_err(|e| format!("not valid TOML ({e})")))
        .and_then(|t| authors::parse_all(&universal_newlines(&t)))
        .map_err(|e| format!("{}: {e}", paths.show(authors::FILE)))
}

/// check.py `authors_problems`: (errors, warnings) of authors.toml. A malformed file or a value
/// that breaks a rule is an error; an entry no card lists is a warning. No file, neither.
pub fn authors_problems(src: &dyn FileSource, paths: &Paths) -> (Vec<Failure>, Vec<String>) {
    let details = match load_authors(src, paths) {
        Ok(d) => d,
        Err(e) => return (vec![Failure::new(e, None, "authors")], Vec::new()),
    };
    let used: BTreeSet<String> = authors::card_authors(src).into_iter().flat_map(|(_, _, row)| row.into_iter().map(|(n, _)| n)).collect();
    let (errors, warnings) = authors::validate(&details, &|n| used.contains(n));
    (errors.into_iter().map(|e| Failure::new(e, None, "authors")).collect(), warnings)
}
