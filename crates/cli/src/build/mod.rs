//! `merlit build`: the files of the base generated from the papers. `index` writes `INDEX.md`
//! and `bib` writes `library.bib` from the cards; `db` writes the records database (`records.sql`,
//! `records.sqlite`), `migrate` upgrades the `records.yaml` files to the current schema and `lite`
//! rebuilds a paper's `.lite.md` from its OCR response and `corrections.yaml`. They port
//! `tools/base/build.py index`, `bib`, `db`, `migrate` and `lite`.
//!
//! The Dashboard server runs the steps in-process through [`run_step`] after an edit.

pub mod bib;
pub mod db;
pub mod index;
pub mod lite;
pub mod migrate;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use merlit_core::frontmatter::{self, Value};
use merlit_core::pytext::{repr_str, universal_newlines};

use crate::source::DiskSource;

/// build.py `load_cards`: the cards with a key, in the order of their card paths, then sorted by
/// year then key. Err names a card that is not UTF-8 text.
pub fn load_cards(root: &Path) -> Result<Vec<merlit_core::index::Card>, String> {
    merlit_core::index::load_cards(&DiskSource::new(root), &card_folders(root))
}

/// One step of `merlit build`, as its arguments after `build`: `index`, `bib`,
/// `bib --card-wins KEY FIELDS` or `db`. Prints what the command prints (its errors too) on `out`
/// and returns its exit code (2 for arguments it does not take).
pub fn run_step(root: &Path, args: &[String], out: &mut dyn Write) -> u8 {
    let mut err = Vec::new();
    let code = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["index"] => index::run(root, out, &mut err),
        ["bib"] => bib::run(root, None, out, &mut err),
        ["bib", "--card-wins", key, fields] => bib::run(root, Some((key, &bib::split_fields(fields))), out, &mut err),
        ["db"] => db::run(root, out),
        _ => {
            let _ = writeln!(err, "usage: merlit build index | bib [--card-wins KEY FIELD[,FIELD...]] | db");
            2
        }
    };
    let _ = out.write_all(&err);
    code
}

/// The paper folders of `root/papers` that hold a `card.md`, in the order Python sorted their
/// `card.md` paths (case-insensitively on Windows, where paths compare that way).
pub fn card_folders(root: &Path) -> Vec<String> {
    let papers = root.join("papers");
    let Ok(entries) = fs::read_dir(&papers) else {
        return Vec::new();
    };
    let mut out: Vec<String> = entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|f| papers.join(f).join("card.md").is_file())
        .collect();
    if cfg!(windows) {
        out.sort_by_cached_key(|f| (f.to_lowercase(), f.clone()));
    } else {
        out.sort();
    }
    out
}

/// `root/papers/<folder>/<name>`.
pub fn paper_file(root: &Path, folder: &str, name: &str) -> PathBuf {
    root.join("papers").join(folder).join(name)
}

/// The card key of a paper, as build.py read it (check.py's frontmatter reader); None when the card
/// has none. A list key, which no valid card has, reads as Python printed it (`['a', 'b']`).
pub fn card_key(root: &Path, folder: &str) -> Option<String> {
    let bytes = fs::read(paper_file(root, folder, "card.md")).ok()?;
    let fm = frontmatter::parse_check(&universal_newlines(&String::from_utf8_lossy(&bytes)))?;
    match fm.get("key")? {
        Value::Text(t) if !t.is_empty() => Some(t.clone()),
        Value::List(items) if !items.is_empty() => {
            Some(format!("[{}]", items.iter().map(|i| repr_str(i)).collect::<Vec<_>>().join(", ")))
        }
        _ => None,
    }
}

/// A paper's `records.yaml`, parsed: None when there is none; Err for a file that is not UTF-8.
fn read_records(path: &Path) -> Option<Result<(merlit_core::records::Doc, Vec<String>), String>> {
    if !path.is_file() {
        return None;
    }
    Some(match fs::read(path) {
        Err(e) => Err(format!("cannot read it ({e})")),
        Ok(bytes) => match String::from_utf8(bytes) {
            Err(_) => Err("not UTF-8 text".into()),
            Ok(text) => Ok(merlit_core::records::parse(&text)),
        },
    })
}

/// records.py `load_records`: the parsed `records.yaml` of a paper and its errors, each prefixed
/// with the file's path; None when the paper has none.
pub fn load_records(root: &Path, folder: &str) -> Option<(merlit_core::records::Doc, Vec<String>)> {
    let path = paper_file(root, folder, merlit_core::records::RECORDS_NAME);
    let shown = path.display();
    Some(match read_records(&path)? {
        Ok((doc, errors)) => (doc, errors.iter().map(|e| format!("{shown}: {e}")).collect()),
        Err(e) => (merlit_core::records::Doc::default(), vec![format!("{shown}: {e}")]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("merlit-build-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("papers").join("2099_A_x")).unwrap();
        d
    }

    // test_records.py test_load_records_none_when_absent
    #[test]
    fn load_records_none_when_absent() {
        let root = tmp("absent");
        assert!(load_records(&root, "2099_A_x").is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn load_records_prefixes_errors_with_the_path() {
        let root = tmp("errors");
        let path = paper_file(&root, "2099_A_x", "records.yaml");
        fs::write(&path, "schema_version: 2\nrecords:\n  - [x]\n").unwrap();
        let (_, errors) = load_records(&root, "2099_A_x").unwrap();
        assert!(
            !errors.is_empty() && errors.iter().all(|e| e.starts_with(&format!("{}: line 3", path.display()))),
            "{errors:?}"
        );
        fs::write(&path, b"schema_version: 2\n\xff\n").unwrap();
        assert_eq!(load_records(&root, "2099_A_x").unwrap().1, [format!("{}: not UTF-8 text", path.display())]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn card_folders_are_those_with_a_card_in_order_and_keys_read_as_build_py() {
        let root = tmp("cards");
        for (folder, card) in
            [("a_2", "---\nkey: A_2\n---\n"), ("B_1", "---\nkey: [a, b]\n---\n"), ("c_3", "---\ntitle: x\n---\n")]
        {
            fs::create_dir_all(root.join("papers").join(folder)).unwrap();
            fs::write(paper_file(&root, folder, "card.md"), card).unwrap();
        }
        // Python sorted the card paths, case-insensitively on Windows; 2099_A_x has no card
        let want: &[&str] = if cfg!(windows) { &["a_2", "B_1", "c_3"] } else { &["B_1", "a_2", "c_3"] };
        assert_eq!(card_folders(&root), want);
        assert_eq!(card_key(&root, "a_2").as_deref(), Some("A_2"));
        assert_eq!(card_key(&root, "B_1").as_deref(), Some("['a', 'b']"));
        assert_eq!(card_key(&root, "c_3"), None);
        let _ = fs::remove_dir_all(&root);
    }
}
