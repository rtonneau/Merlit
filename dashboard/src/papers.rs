//! Library listing: one entry per `papers/*/card.md`, read from the card
//! frontmatter (not INDEX.md). Read-only.

use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::frontmatter::{self, Frontmatter, Value};

#[derive(Debug, Serialize, PartialEq)]
pub struct Paper {
    pub folder: String,
    pub key: String,
    pub title: String,
    pub year: Option<i32>,
    pub topic: String,
    pub tags: Vec<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct CardError {
    pub folder: String,
    pub error: String,
}

#[derive(Debug, Serialize, Default)]
pub struct Library {
    pub papers: Vec<Paper>,
    pub errors: Vec<CardError>,
}

fn text(fm: &Frontmatter, name: &str) -> Option<String> {
    match fm.get(name) {
        Some(Value::Text(t)) if !t.is_empty() => Some(t.clone()),
        _ => None,
    }
}

/// Build a `Paper` from a card's text, or say why it cannot be.
pub fn parse_card(folder: &str, doc: &str) -> Result<Paper, String> {
    let (fm, _) = frontmatter::parse(doc);
    if fm.is_empty() {
        return Err("no frontmatter".into());
    }
    let key = text(&fm, "key").ok_or("missing `key`")?;
    let title = text(&fm, "title").ok_or("missing `title`")?;
    let topic = text(&fm, "topic").ok_or("missing `topic`")?;
    let year = match fm.get("year") {
        None => None,
        Some(Value::Text(y)) => Some(y.parse::<i32>().map_err(|_| format!("bad `year`: {y}"))?),
        Some(Value::List(_)) => return Err("bad `year`: a list".into()),
    };
    let tags = match fm.get("tags") {
        Some(Value::List(l)) => l.clone(),
        Some(Value::Text(t)) if !t.is_empty() => vec![t.clone()],
        _ => vec![],
    };
    Ok(Paper {
        folder: folder.to_string(),
        key,
        title,
        year,
        topic,
        tags,
    })
}

/// Scan `<root>/papers/*/card.md`. A card that cannot be read or parsed goes
/// to `errors`; the scan never fails.
pub fn scan(root: &Path) -> Library {
    let mut lib = Library::default();
    let Ok(entries) = fs::read_dir(root.join("papers")) else {
        return lib;
    };
    let mut dirs: Vec<_> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    dirs.sort();
    for folder in dirs {
        let card = root.join("papers").join(&folder).join("card.md");
        if !card.is_file() {
            continue;
        }
        match fs::read(&card) {
            Err(e) => lib.errors.push(CardError {
                folder,
                error: e.to_string(),
            }),
            Ok(bytes) => match parse_card(&folder, &String::from_utf8_lossy(&bytes)) {
                Ok(p) => lib.papers.push(p),
                Err(error) => lib.errors.push(CardError { folder, error }),
            },
        }
    }
    lib
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    pub fn repo_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf()
    }

    pub fn card_count(root: &Path) -> usize {
        fs::read_dir(root.join("papers"))
            .unwrap()
            .flatten()
            .filter(|e| e.path().join("card.md").is_file())
            .count()
    }

    #[test]
    fn parses_real_card() {
        let folder = "2020_Cui_Destruction_Per_Polyfluoroalkyl_Substances_PFAS";
        let path = repo_root().join("papers").join(folder).join("card.md");
        let p = parse_card(folder, &fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(p.key, "Cui_2020");
        assert_eq!(p.year, Some(2020));
        assert_eq!(p.topic, "PFAS");
        assert!(p.title.starts_with("Destruction of Per- and Polyfluoroalkyl"));
        assert_eq!(p.tags[0], "pfas");
        assert!(p.tags.contains(&"review".to_string()));
    }

    #[test]
    fn count_matches_card_files() {
        let root = repo_root();
        let n = card_count(&root);
        assert!(n > 0);
        let lib = scan(&root);
        assert_eq!(lib.papers.len() + lib.errors.len(), n);
        assert!(lib.errors.is_empty(), "{:?}", lib.errors);
    }

    #[test]
    fn bad_card_is_reported() {
        assert!(parse_card("f", "no frontmatter").is_err());
        assert!(parse_card("f", "---\nkey: A_1\n---\n")
            .unwrap_err()
            .contains("title"));
        let tmp = std::env::temp_dir().join(format!("lib-bad-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("papers/bad")).unwrap();
        fs::create_dir_all(tmp.join("papers/ok")).unwrap();
        fs::write(tmp.join("papers/bad/card.md"), "garbage").unwrap();
        fs::write(
            tmp.join("papers/ok/card.md"),
            "---\nkey: A_1\ntitle: T\nyear: 2001\ntopic: UHDR\ntags: [flash]\n---\n",
        )
        .unwrap();
        let lib = scan(&tmp);
        let _ = fs::remove_dir_all(&tmp);
        assert_eq!(lib.papers.len(), 1);
        assert_eq!(lib.errors.len(), 1);
        assert_eq!(lib.errors[0].folder, "bad");
    }
}
