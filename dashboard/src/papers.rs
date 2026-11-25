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
    /// `authors:` as the card writes them ("Surname I."), in card order.
    pub authors: Vec<String>,
    /// `added:` (YYYY-MM-DD), the date the paper entered the base.
    pub added: Option<String>,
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
    let authors = match fm.get("authors") {
        Some(Value::List(l)) => l.iter().map(|a| crate::authors::normalise(a)).collect(),
        _ => vec![],
    };
    Ok(Paper {
        folder: folder.to_string(),
        key,
        title,
        year,
        topic,
        tags,
        authors,
        added: text(&fm, "added"),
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

/// One paper for the paper view: its card, and the page indexes of its texts.
#[derive(Debug, Serialize, PartialEq)]
pub struct Detail {
    pub paper: Paper,
    /// The card body (Markdown, frontmatter removed).
    pub card: String,
    pub lite_file: Option<String>,
    /// Page markers of the main text, in order.
    pub pages: Vec<u32>,
    /// `<folder>.si.lite.md`, when the paper has a supplement.
    pub si_file: Option<String>,
    pub si_pages: Vec<u32>,
    /// `assets/references.md`: the paper's bibliography, numbered as in the source document.
    pub references: Option<String>,
    /// Papers of the base this paper cites, and papers of the base that cite it.
    pub citations: crate::citations::Citations,
}

fn marker_pages(text: &str) -> Vec<u32> {
    text.lines()
        .filter_map(|l| l.trim().strip_prefix("<!-- page ")?.strip_suffix(" -->")?.parse().ok())
        .collect()
}

fn read_text(p: &Path) -> Option<String> {
    fs::read(p).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// The supplement text of a folder, when it exists.
pub fn si_path(root: &Path, folder: &str) -> Option<std::path::PathBuf> {
    if !crate::issues::safe_name(folder) {
        return None;
    }
    let p = root.join("papers").join(folder).join(format!("{folder}.si.lite.md"));
    p.is_file().then_some(p)
}

/// None when the folder is not a plain name or has no readable card.
pub fn detail(root: &Path, folder: &str) -> Option<Result<Detail, String>> {
    if !crate::issues::safe_name(folder) {
        return None;
    }
    let card = read_text(&root.join("papers").join(folder).join("card.md"))?;
    let paper = match parse_card(folder, &card) {
        Ok(p) => p,
        Err(e) => return Some(Err(e)),
    };
    let (_, body) = frontmatter::parse(&card);
    let lite = crate::issues::lite_path(root, folder);
    let si = si_path(root, folder);
    let name = |p: &Option<std::path::PathBuf>| {
        p.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned())
    };
    let pages = |p: &Option<std::path::PathBuf>| {
        p.as_ref().and_then(|p| read_text(p)).map(|t| marker_pages(&t)).unwrap_or_default()
    };
    Some(Ok(Detail {
        paper,
        card: body.trim().to_string(),
        lite_file: name(&lite),
        pages: pages(&lite),
        si_file: name(&si),
        si_pages: pages(&si),
        references: read_text(&root.join("papers").join(folder).join("assets").join("references.md")),
        citations: crate::citations::for_paper(root, &crate::citations::base_papers(root), folder),
    }))
}

/// The text of one page of the main text (or of the supplement); None when the paper, the
/// text or the page does not exist.
pub fn page(root: &Path, folder: &str, si: bool, page: u32) -> Option<String> {
    let path = if si { si_path(root, folder) } else { crate::issues::lite_path(root, folder) }?;
    crate::issues::page_text(&read_text(&path)?, page)
}

/// The whole main text (or supplement) of a paper: its file name and body; None when the
/// paper or the text does not exist.
pub fn full_text(root: &Path, folder: &str, si: bool) -> Option<(String, String)> {
    let path = if si { si_path(root, folder) } else { crate::issues::lite_path(root, folder) }?;
    let name = path.file_name()?.to_string_lossy().into_owned();
    Some((name, read_text(&path)?))
}

/// A file directly under `papers/<folder>/assets/` (a figure); None when either name is not a
/// plain file name, the file does not exist, or it resolves outside the paper's assets.
pub fn asset_path(root: &Path, folder: &str, file: &str) -> Option<std::path::PathBuf> {
    if !crate::issues::safe_name(folder) || !crate::issues::safe_name(file) {
        return None;
    }
    let dir = root.join("papers").join(folder).join("assets");
    let path = dir.join(file);
    if !path.is_file() {
        return None;
    }
    match (crate::canonicalize(&path), crate::canonicalize(&dir)) {
        (Ok(p), Ok(d)) if p.starts_with(&d) => Some(path),
        _ => None,
    }
}

#[cfg(test)]
mod detail_tests {
    use super::*;

    #[test]
    fn detail_and_pages_of_main_and_si() {
        let root = std::env::temp_dir().join(format!("literarthur-detail-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let d = root.join("papers/2099_T_p");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("card.md"), "---
key: T_2099
title: T
topic: UHDR
---
# Card

Summary.
").unwrap();
        fs::write(d.join("2099_T_p.lite.md"), "<!-- page 1 -->
One.
<!-- page 3 -->
Three.
").unwrap();
        fs::write(d.join("2099_T_p.si.lite.md"), "<!-- page 2 -->
SI two.
").unwrap();
        let det = detail(&root, "2099_T_p").unwrap().unwrap();
        assert_eq!(det.pages, vec![1, 3]);
        assert_eq!(det.si_pages, vec![2]);
        assert!(det.card.starts_with("# Card"));
        assert!(page(&root, "2099_T_p", false, 3).unwrap().contains("Three."));
        assert!(page(&root, "2099_T_p", true, 2).unwrap().contains("SI two."));
        assert!(page(&root, "2099_T_p", false, 2).is_none());
        let (name, body) = full_text(&root, "2099_T_p", false).unwrap();
        assert_eq!(name, "2099_T_p.lite.md");
        assert!(body.contains("One.") && body.contains("Three."));
        assert_eq!(full_text(&root, "2099_T_p", true).unwrap().0, "2099_T_p.si.lite.md");
        assert!(full_text(&root, "nope", false).is_none());
        fs::create_dir_all(d.join("assets")).unwrap();
        fs::write(d.join("assets/img-0.jpeg"), b"jpg").unwrap();
        assert!(asset_path(&root, "2099_T_p", "img-0.jpeg").is_some());
        for bad in ["..", "../card.md", r"..\card.md", "img-9.jpeg", ""] {
            assert!(asset_path(&root, "2099_T_p", bad).is_none(), "{bad}");
        }
        assert!(asset_path(&root, "..", "img-0.jpeg").is_none());
        assert!(detail(&root, "..").is_none());
        assert!(detail(&root, "nope").is_none());
        let _ = fs::remove_dir_all(&root);
    }
}
