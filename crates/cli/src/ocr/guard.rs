//! The duplicate guard (mistral-ocr.py's "duplicate guard" section): in a papers/ folder that holds
//! cards, a full conversion OCRs the first [`PROBE_PAGES`] pages only, compares the paper's own DOI
//! and its titles with the cards (the rules of `merlit dedup`), and its text with the
//! converted folders that have no card yet. A match stops the conversion there.

use std::collections::HashSet;
use std::path::Path;

use merlit_core::dedup::{self as core_dedup, Record};
use merlit_core::lite::ref_heading;
use merlit_core::pytext;

use super::bib::Biblio;
use super::naming::{find_doi, first_page_text, heading_re, ocr_identity, paper_identity, words};
use crate::pyjson::Value;

pub const PROBE_PAGES: usize = crate::pdftext::PROBE_PAGES;
pub const EXIT_DUPLICATE: u8 = 3;
/// Fewer 5-word runs say too little about two texts.
pub const SAME_TEXT_MIN: usize = 50;
/// Of the shorter text's runs found in the other: the same paper.
pub const SAME_TEXT_SHARE: f64 = 0.6;

/// The first pages match a paper already in the base.
#[derive(Debug, Clone, PartialEq)]
pub struct Duplicate {
    /// The hits, described and joined with "; ".
    pub message: String,
    /// The pages billed before the check.
    pub billed: usize,
}

/// (the paper's own DOI or None, candidate titles) from the OCR of its first pages: the DOI on
/// page 1, and every heading before a reference list (a cover page can come before the title).
pub fn probe_identity(doc: &Value) -> (Option<String>, Vec<String>) {
    let mut titles = Vec::new();
    for page in doc.get("pages").and_then(Value::as_arr).map(Vec::as_slice).unwrap_or_default() {
        let markdown = page.get("markdown").filter(|m| m.truthy()).map(|m| m.to_string()).unwrap_or_default();
        let lines = pytext::splitlines(&markdown);
        for (number, line) in lines.iter().enumerate() {
            if ref_heading().is_match(pytext::strip(line)) {
                break;
            }
            let Some(caps) = heading_re().captures(line).filter(|c| c.get(0).is_some_and(|m| m.start() == 0)) else {
                continue;
            };
            let mut text = caps[1].to_string();
            for more in lines.iter().skip(number + 1).take(3) {
                // a long title wrapped inside **bold**
                if text.matches("**").count() % 2 == 0 || pytext::strip(more).is_empty() {
                    break;
                }
                text = format!("{} {}", pytext::rstrip(&text), pytext::strip(more));
            }
            titles.push(text.trim_matches([' ', '*', '_', '#']).to_string());
        }
    }
    let first = first_page_text(doc);
    if let Some(identity) = ocr_identity(&first) {
        titles.push(identity.0);
    }
    (find_doi(&first), titles)
}

/// The runs of 5 words in the text of a response's first pages.
pub fn shingles(doc: &Value) -> HashSet<Vec<String>> {
    let pages = doc.get("pages").and_then(Value::as_arr).map(Vec::as_slice).unwrap_or_default();
    let text = pages
        .iter()
        .take(PROBE_PAGES)
        .map(|p| p.get("markdown").filter(|m| m.truthy()).map(|m| m.to_string()).unwrap_or_default())
        .collect::<Vec<_>>()
        .join(" ");
    let words = words(&text);
    words.windows(5).map(<[String]>::to_vec).collect()
}

/// [(Record, reason)] for the converted folders with no card yet (from earlier in this batch)
/// whose first pages hold the same text. Their headings are not compared: journal cover pages
/// share ads and boilerplate headings between different papers. A folder's `ocr.json` is read in
/// `source_papers` (the papers folder of the source Data root, when a batch's Staging copy leaves
/// it out) when it is not in the folder itself.
pub fn same_text_as(
    papers: &Path,
    source_papers: Option<&Path>,
    exclude: Option<&Path>,
    doc: &Value,
) -> Vec<(Record, &'static str)> {
    let mine = shingles(doc);
    let source_of = |folder: &Path| source_papers.zip(folder.file_name()).map(|(s, n)| s.join(n));
    let mut folders: Vec<_> = std::fs::read_dir(papers)
        .map(|it| {
            it.flatten()
                .map(|e| e.path())
                .filter(|p| super::ocr_json_of(p, source_of(p).as_deref()).is_some())
                .collect()
        })
        .unwrap_or_default();
    folders.sort_by_key(|p| super::sort_key(p));
    let excluded = exclude.and_then(Path::file_name);
    let mut found = Vec::new();
    for folder in folders {
        if folder.join("card.md").is_file() || (excluded.is_some() && folder.file_name() == excluded) {
            continue;
        }
        let Some(ocr) = super::ocr_json_of(&folder, source_of(&folder).as_deref()) else { continue };
        let Ok(text) = std::fs::read_to_string(ocr) else { continue };
        let Ok(theirs) = Value::parse(&text) else { continue };
        if !matches!(theirs, Value::Obj(_)) {
            continue;
        }
        let theirs = shingles(&theirs);
        let smaller = mine.len().min(theirs.len());
        if smaller >= SAME_TEXT_MIN && mine.intersection(&theirs).count() as f64 / smaller as f64 >= SAME_TEXT_SHARE {
            let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            found.push((
                Record { key: None, folder: name, title: String::new(), doi: None },
                "same text on its first pages",
            ));
        }
    }
    found
}

/// True for a full conversion into a papers/ folder that holds cards.
pub fn guarded(out: &Path, allow_duplicate: bool, pages: Option<&str>) -> bool {
    if allow_duplicate || pages.is_some_and(|p| !p.is_empty()) {
        return false;
    }
    let Some(parent) = out.parent() else { return false };
    std::fs::read_dir(parent).map(|it| it.flatten().any(|e| e.path().join("card.md").is_file())).unwrap_or(false)
}

/// The check the guard runs on the first pages: Err(Duplicate) to stop.
pub fn check(out: &Path, doc: &Value, biblio: &mut dyn Biblio) -> Result<(), Duplicate> {
    let papers = out.parent().unwrap_or(Path::new("."));
    let name = out.file_name().map(|n| n.to_string_lossy().into_owned());
    let records: Vec<Record> =
        crate::dedup::base_records(papers).into_iter().filter(|r| Some(&r.folder) != name.as_ref()).collect();
    let (doi, titles) = probe_identity(doc);
    let mut found = core_dedup::match_identity(doi.as_deref(), &titles, &records);
    if found.is_empty() && doi.is_some() {
        // the title as Crossref has it, when the OCR's headings miss it
        if let Some(identity) = paper_identity(doc, true, biblio) {
            found = core_dedup::match_identity(doi.as_deref(), &[identity.0], &records);
        }
    }
    found.extend(same_text_as(papers, super::in_source(papers).as_deref(), Some(out), doc));
    if found.is_empty() {
        return Ok(());
    }
    // one hit per paper: the first place, the last reason (a dict keyed by (key, folder))
    let mut unique: Vec<(Record, &str)> = Vec::new();
    for (record, why) in found {
        match unique.iter_mut().find(|(r, _)| r.key == record.key && r.folder == record.folder) {
            Some(slot) => *slot = (record, why),
            None => unique.push((record, why)),
        }
    }
    let billed = doc.get("pages").and_then(Value::as_arr).map_or(0, Vec::len);
    let message = unique.iter().map(|(r, why)| core_dedup::describe(r, why)).collect::<Vec<_>>().join("; ");
    Err(Duplicate { message, billed })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ocr::mistral::tests::doc;

    pub(crate) fn body(topic: &str) -> String {
        (0..120).map(|i| format!("{topic}{i}")).collect::<Vec<_>>().join(" ")
    }

    const AD: &str = "# 2023 Radformation Developer Summit\n\nJoin us this year";

    fn uncarded(papers: &Path, markdowns: &[&str]) {
        let d = papers.join("2024_New_paper").join("assets");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("ocr.json"), doc(markdowns, 0, 0).dumps()).unwrap();
    }

    // test_dedup.py: test_same_text_as_a_folder_without_card_is_a_duplicate
    #[test]
    fn same_text_as_a_folder_without_card_is_a_duplicate() {
        let tmp = crate::ocr::tests::Scratch::new("guard");
        let (a, b) = (body("alpha"), body("beta"));
        uncarded(tmp.path(), &[&a, &b]);
        let other = format!("Downloaded by someone else {a}");
        let found = same_text_as(tmp.path(), None, None, &doc(&[&other, &b], 0, 0));
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0.folder.as_str(), found[0].0.key.clone(), found[0].1),
            ("2024_New_paper", None, "same text on its first pages")
        );
    }

    // test_dedup.py: test_a_shared_cover_page_heading_is_not_a_duplicate
    #[test]
    fn a_shared_cover_page_heading_is_not_a_duplicate() {
        let tmp = crate::ocr::tests::Scratch::new("guard");
        uncarded(tmp.path(), &[AD, &body("alpha")]);
        assert!(same_text_as(tmp.path(), None, None, &doc(&[AD, &body("gamma")], 0, 0)).is_empty());
    }

    // test_dedup.py: test_the_output_folder_is_not_compared_with_itself
    #[test]
    fn the_output_folder_is_not_compared_with_itself() {
        let tmp = crate::ocr::tests::Scratch::new("guard");
        uncarded(tmp.path(), &[&body("alpha")]);
        let out = tmp.path().join("2024_New_paper");
        assert!(same_text_as(tmp.path(), None, Some(&out), &doc(&[&body("alpha")], 0, 0)).is_empty());
    }

    // a batch's Staging copy has the folder but not its ocr.json: it is read in the source Data root's papers folder
    #[test]
    fn a_folder_whose_ocr_json_is_only_in_the_source_is_compared_too() {
        let source = crate::ocr::tests::Scratch::new("guard-source");
        let copy = crate::ocr::tests::Scratch::new("guard-copy");
        let (a, b) = (body("alpha"), body("beta"));
        uncarded(source.path(), &[&a, &b]);
        std::fs::create_dir_all(copy.path().join("2024_New_paper").join("assets")).unwrap(); // no ocr.json in the copy
        let same = doc(&[&a, &b], 0, 0);
        assert!(same_text_as(copy.path(), None, None, &same).is_empty());
        let found = same_text_as(copy.path(), Some(source.path()), None, &same);
        assert_eq!(found.iter().map(|f| f.0.folder.as_str()).collect::<Vec<_>>(), ["2024_New_paper"]);
        assert!(!copy.path().join("2024_New_paper").join("assets").join("ocr.json").exists(), "read only");
    }

    // test_dedup.py: test_probe_reads_a_heading_wrapped_inside_bold
    #[test]
    fn the_probe_reads_a_heading_wrapped_inside_bold() {
        let page = "# **KINETIC MODEL OF PERFLUOROALKYL SUBSTANCES REMOVAL FROM  \n\
                    ENVIRONMENTAL MATRICES VIA ELECTRON BEAM IRRADIATION**\n\nA Thesis\n\nDecember 2020";
        let (_, titles) = probe_identity(&doc(&[page], 0, 0));
        assert!(titles.contains(
            &"KINETIC MODEL OF PERFLUOROALKYL SUBSTANCES REMOVAL FROM ENVIRONMENTAL MATRICES VIA ELECTRON BEAM IRRADIATION".to_string()
        ));
    }
}
