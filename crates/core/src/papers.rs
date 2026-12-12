//! Library listing: one entry per `papers/*/card.md`, read from the card
//! frontmatter (not INDEX.md), and the paper view: a card, its texts and their pages.
//! Read-only.
//!
//! Entry points: [`scan`] (the Library), [`detail`], [`page`] and [`full_text`] (the paper view);
//! [`parse_card`] for one card's text, [`lite_path`] for a paper's main text file.

use serde::Serialize;

use crate::frontmatter::{self, Frontmatter, Value};
use crate::issues::safe_name;
use crate::source::{file_name, join, FileSource};

#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[derive(Debug, Serialize, PartialEq)]
pub struct Paper {
    pub folder: String,
    pub key: String,
    pub title: String,
    pub year: Option<i32>,
    pub tags: Vec<String>,
    /// `authors:` as the card writes them ("Surname I."), in card order.
    pub authors: Vec<String>,
    /// `added:` (YYYY-MM-DD), the date the paper entered the base.
    pub added: Option<String>,
}

#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[derive(Debug, Serialize, PartialEq)]
pub struct CardError {
    pub folder: String,
    pub error: String,
}

#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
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
        tags,
        authors,
        added: text(&fm, "added"),
    })
}

/// Scan `papers/*/card.md`. A card that cannot be read or parsed goes
/// to `errors`; the scan never fails.
pub fn scan(src: &dyn FileSource) -> Library {
    let mut lib = Library::default();
    let Ok(entries) = src.list_dir("papers") else {
        return lib;
    };
    let mut dirs: Vec<String> = entries.into_iter().filter(|name| src.is_dir(&join("papers", name))).collect();
    dirs.sort();
    for folder in dirs {
        let card = format!("papers/{folder}/card.md");
        if !src.is_file(&card) {
            continue;
        }
        match src.read_text(&card) {
            Err(e) => lib.errors.push(CardError {
                folder,
                error: e.to_string(),
            }),
            Ok(doc) => match parse_card(&folder, &doc) {
                Ok(p) => lib.papers.push(p),
                Err(error) => lib.errors.push(CardError { folder, error }),
            },
        }
    }
    lib
}

/// One paper for the paper view: its card, and the page indexes of its texts.
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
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

/// The supplement text of a folder (`papers/<folder>/<folder>.si.lite.md`), when it exists.
fn si_path(src: &dyn FileSource, folder: &str) -> Option<String> {
    if !safe_name(folder) {
        return None;
    }
    let p = format!("papers/{folder}/{folder}.si.lite.md");
    src.is_file(&p).then_some(p)
}

/// The main `.lite.md` of a paper folder (not the `.si.lite.md`): `papers/<folder>/<name>`, the
/// first such name in byte order; None when the folder is not a plain name or has none.
pub fn lite_path(src: &dyn FileSource, folder: &str) -> Option<String> {
    if !safe_name(folder) {
        return None;
    }
    let dir = format!("papers/{folder}");
    let mut found: Vec<String> = src
        .list_dir(&dir)
        .ok()?
        .into_iter()
        .filter(|n| n.ends_with(".lite.md") && !n.ends_with(".si.lite.md"))
        .collect();
    found.sort();
    found.into_iter().next().map(|n| join(&dir, &n))
}

/// None when the folder is not a plain name or has no readable card.
pub fn detail(src: &dyn FileSource, folder: &str) -> Option<Result<Detail, String>> {
    if !safe_name(folder) {
        return None;
    }
    detail_with(src, folder, &crate::citations::Graph::build(src))
}

/// [`detail`] with the citation graph of the base already built (a reader that keeps one
/// skips reading every reference list of the base).
pub fn detail_with(src: &dyn FileSource, folder: &str, graph: &crate::citations::Graph) -> Option<Result<Detail, String>> {
    if !safe_name(folder) {
        return None;
    }
    let card = src.read_text(&format!("papers/{folder}/card.md")).ok()?;
    let paper = match parse_card(folder, &card) {
        Ok(p) => p,
        Err(e) => return Some(Err(e)),
    };
    let (_, body) = frontmatter::parse(&card);
    let lite = lite_path(src, folder);
    let si = si_path(src, folder);
    let name = |p: &Option<String>| p.as_deref().map(|p| file_name(p).to_string());
    let pages = |p: &Option<String>| {
        p.as_deref().and_then(|p| src.read_text(p).ok()).map(|t| marker_pages(&t)).unwrap_or_default()
    };
    Some(Ok(Detail {
        paper,
        card: body.trim().to_string(),
        lite_file: name(&lite),
        pages: pages(&lite),
        si_file: name(&si),
        si_pages: pages(&si),
        references: src.read_text(&format!("papers/{folder}/assets/references.md")).ok(),
        citations: graph.citations(src, folder),
    }))
}

/// The text of one page of the main text (or of the supplement); None when the paper, the
/// text or the page does not exist.
pub fn page(src: &dyn FileSource, folder: &str, si: bool, page: u32) -> Option<String> {
    let path = if si { si_path(src, folder) } else { lite_path(src, folder) }?;
    crate::issues::page_text(&src.read_text(&path).ok()?, page)
}

/// The whole main text (or supplement) of a paper: its file name and body; None when the
/// paper or the text does not exist.
pub fn full_text(src: &dyn FileSource, folder: &str, si: bool) -> Option<(String, String)> {
    let path = if si { si_path(src, folder) } else { lite_path(src, folder) }?;
    let name = file_name(&path).to_string();
    Some((name, src.read_text(&path).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemSource;

    #[test]
    fn bad_card_is_reported() {
        assert!(parse_card("f", "no frontmatter").is_err());
        assert!(parse_card("f", "---\nkey: A_1\n---\n")
            .unwrap_err()
            .contains("title"));
        let src: MemSource = [
            ("papers/bad/card.md", "garbage"),
            ("papers/ok/card.md", "---\nkey: A_1\ntitle: T\nyear: 2001\ntags: [flash]\n---\n"),
        ]
        .into_iter()
        .collect();
        let lib = scan(&src);
        assert_eq!(lib.papers.len(), 1);
        assert_eq!(lib.errors.len(), 1);
        assert_eq!(lib.errors[0].folder, "bad");
    }

    #[test]
    fn scan_sorts_folders_and_skips_loose_files_and_folders_without_a_card() {
        let src: MemSource = [
            ("papers/b/card.md", "---\nkey: B_2\ntitle: B\nauthors: [ Cui   J. , X Y.]\n---\n"),
            ("papers/a/card.md", "---\nkey: A_1\ntitle: A\ntags: flash\nadded: 2026-01-02\n---\n"),
            ("papers/c/assets/references.md", "no card here"),
            ("papers/loose.pdf", "%PDF"),
        ]
        .into_iter()
        .collect();
        let lib = scan(&src);
        assert!(lib.errors.is_empty());
        assert_eq!(lib.papers.iter().map(|p| p.key.as_str()).collect::<Vec<_>>(), ["A_1", "B_2"]);
        assert_eq!(lib.papers[0].tags, ["flash"]);
        assert_eq!(lib.papers[0].added.as_deref(), Some("2026-01-02"));
        assert_eq!(lib.papers[1].authors, ["Cui J.", "X Y."]);
        assert!(scan(&MemSource::new()).papers.is_empty());
    }

    #[test]
    fn detail_and_pages_of_main_and_si() {
        let src: MemSource = [
            ("papers/2099_T_p/card.md", "---\nkey: T_2099\ntitle: T\n---\n# Card\n\nSummary.\n"),
            ("papers/2099_T_p/2099_T_p.lite.md", "<!-- page 1 -->\nOne.\n<!-- page 3 -->\nThree.\n"),
            ("papers/2099_T_p/2099_T_p.si.lite.md", "<!-- page 2 -->\nSI two.\n"),
        ]
        .into_iter()
        .collect();
        let det = detail(&src, "2099_T_p").unwrap().unwrap();
        assert_eq!(det.pages, vec![1, 3]);
        assert_eq!(det.si_pages, vec![2]);
        assert!(det.card.starts_with("# Card"));
        assert_eq!(det.lite_file.as_deref(), Some("2099_T_p.lite.md"));
        assert_eq!(det.si_file.as_deref(), Some("2099_T_p.si.lite.md"));
        assert_eq!(det.references, None);
        assert!(page(&src, "2099_T_p", false, 3).unwrap().contains("Three."));
        assert!(page(&src, "2099_T_p", true, 2).unwrap().contains("SI two."));
        assert!(page(&src, "2099_T_p", false, 2).is_none());
        let (name, body) = full_text(&src, "2099_T_p", false).unwrap();
        assert_eq!(name, "2099_T_p.lite.md");
        assert!(body.contains("One.") && body.contains("Three."));
        assert_eq!(full_text(&src, "2099_T_p", true).unwrap().0, "2099_T_p.si.lite.md");
        assert!(full_text(&src, "nope", false).is_none());
        assert!(detail(&src, "..").is_none());
        assert!(detail(&src, "nope").is_none());
    }

    #[test]
    fn a_card_that_does_not_parse_is_an_error_not_a_missing_paper() {
        let src: MemSource = [("papers/x/card.md", "---\nkey: A_1\n---\n")].into_iter().collect();
        assert!(detail(&src, "x").unwrap().unwrap_err().contains("title"));
    }

    #[test]
    fn the_main_text_is_the_first_lite_file_that_is_not_a_supplement() {
        let src: MemSource = [
            ("papers/p/p.si.lite.md", "si"),
            ("papers/p/b.lite.md", "b"),
            ("papers/p/a.lite.md", "a"),
            ("papers/p/card.md", "c"),
        ]
        .into_iter()
        .collect();
        assert_eq!(lite_path(&src, "p").as_deref(), Some("papers/p/a.lite.md"));
        assert_eq!(lite_path(&src, "nope"), None);
        assert_eq!(lite_path(&src, "../p"), None);
    }
}
