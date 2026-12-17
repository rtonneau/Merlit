//! Is a PDF already in the base? The matching rules shared by the two duplicate checks (ported
//! from the former `tools/base/dedup.py`; the file and PDF side is the CLI's, `merlit dedup`).
//!
//! - Before the cost is approved (`merlit ingest scan`, free): a byte-identical copy in a
//!   paper's `not_to_use/`, else the text layer of the PDF ([`match_text`]): its first DOI against the cards'
//!   DOIs, and the cards' titles against page 1.
//! - Before the full OCR (`merlit ocr`): the DOI and titles read from the OCR of the
//!   first pages ([`match_identity`]).
//!
//! Titles are compared without case, accents, spaces and punctuation. A match is a likely
//! duplicate for a person to judge, not a proof: a different edition of a paper can share its
//! title, and a first page can print another paper's DOI. A text title found only after page 1 is
//! ignored (citations).

use std::sync::OnceLock;

use regex::Regex;
use unicode_normalization::UnicodeNormalization;

use crate::pytext;

/// Shorter normalised titles are too generic to match.
pub const TITLE_MIN: usize = 25;
/// Two extracted titles this alike are the same (OCR slips).
pub const TITLE_RATIO: f64 = 0.92;

/// `\s` of Python also holds U+001C..U+001F, which the regex crate's `\s` does not.
const DOI_PATTERN: &str =
    r#"\b10\.\d{4,9}/[^\s\x1c-\x1f\]\[<>"'{}()]+(?:\([^\s\x1c-\x1f()]*\)[^\s\x1c-\x1f\]\[<>"'{}()]*)*"#;

/// One card of the base. `key` is None for a folder with no card yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub key: Option<String>,
    pub folder: String,
    pub title: String,
    pub doi: Option<String>,
}

fn doi_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(&format!("(?i){DOI_PATTERN}")).expect("DOI pattern"))
}

fn doi_start_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(&format!("(?i)^(?:{DOI_PATTERN})")).expect("DOI pattern"))
}

/// Lower case, accents and every character but a-z and 0-9 removed (NFKD, as Python's `unicodedata`).
pub fn normalise(text: &str) -> String {
    let folded: String = text.nfkd().collect::<String>().to_lowercase();
    folded.chars().filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit()).collect()
}

/// A DOI without the punctuation that ends a sentence, lower case.
pub fn clean_doi(doi: &str) -> String {
    doi.trim_end_matches(['.', ',', ';', ':']).to_lowercase()
}

/// The first DOI in the pages' text, in page order.
pub fn first_doi<S: AsRef<str>>(pages: &[S]) -> Option<String> {
    pages.iter().find_map(|text| doi_regex().find(text.as_ref()).map(|m| clean_doi(m.as_str())))
}

/// The Record of one card.md (the text of the file, the name of its folder), or None when it has no title.
pub fn card_record(card: &str, folder: &str) -> Option<Record> {
    let field = |name: &str| -> String {
        let re = Regex::new(&format!(r"(?m)^{name}:[ \t]*(.*)$")).expect("field pattern");
        re.captures(card).map(|c| pytext::strip(&c[1]).to_string()).unwrap_or_default()
    };
    let title_field = field("title");
    static QUOTED: OnceLock<Regex> = OnceLock::new();
    let quoted = QUOTED.get_or_init(|| Regex::new(r#"^"((?:[^"\\]|\\.)*)""#).expect("quoted pattern"));
    let title = match quoted.captures(&title_field) {
        Some(c) => c[1].replace("\\\"", "\""),
        None => pytext::strip(title_field.split(" #").next().unwrap_or("")).to_string(),
    };
    if title.is_empty() {
        return None;
    }
    let doi_field = field("doi");
    let doi = doi_start_regex().find(doi_field.trim_matches(['"', '\''])).map(|m| clean_doi(m.as_str()));
    let key = field("key");
    Some(Record { key: if key.is_empty() { None } else { Some(key) }, folder: folder.to_string(), title, doi })
}

/// The Records whose title is at least [`TITLE_MIN`] long once normalised and that match the text of
/// a PDF's first pages (page 1 first): the same first DOI, or the title on page 1.
pub fn match_text<S: AsRef<str>>(pages: &[S], records: &[Record]) -> Vec<(Record, &'static str)> {
    let own = first_doi(pages);
    let first = pages.first().map(|p| normalise(p.as_ref())).unwrap_or_default();
    let mut hits = Vec::new();
    for record in records {
        let title = normalise(&record.title);
        if own.is_some() && record.doi == own {
            hits.push((record.clone(), "same DOI"));
        } else if title.chars().count() >= TITLE_MIN && first.contains(&title) {
            hits.push((record.clone(), "same title on page 1"));
        }
    }
    hits
}

/// The Records for a paper's own DOI and the titles read from its first pages.
pub fn match_identity<S: AsRef<str>>(
    doi: Option<&str>,
    titles: &[S],
    records: &[Record],
) -> Vec<(Record, &'static str)> {
    let doi = doi.map(clean_doi).filter(|d| !d.is_empty());
    let wanted: Vec<Vec<char>> = titles
        .iter()
        .map(|t| normalise(t.as_ref()))
        .filter(|t| t.chars().count() >= TITLE_MIN)
        .map(|t| t.chars().collect())
        .collect();
    let mut hits = Vec::new();
    for record in records {
        let title = normalise(&record.title);
        if doi.is_some() && record.doi == doi {
            hits.push((record.clone(), "same DOI"));
        } else if title.chars().count() >= TITLE_MIN {
            let title: Vec<char> = title.chars().collect();
            if wanted.iter().any(|t| ratio(&title, t) >= TITLE_RATIO) {
                hits.push((record.clone(), "same title"));
            }
        }
    }
    hits
}

/// How a hit is told to the user.
pub fn describe(record: &Record, reason: &str) -> String {
    let name = match &record.key {
        Some(key) => format!("{key} ({})", record.folder),
        None => format!("folder {}, no card yet", record.folder),
    };
    format!("likely {name}: {reason}")
}

/// `difflib.SequenceMatcher(None, a, b, autojunk=False).ratio()`: twice the characters in the
/// matching blocks (the longest common run, then the same on each side of it) over both lengths.
pub fn ratio(a: &[char], b: &[char]) -> f64 {
    let total = a.len() + b.len();
    if total == 0 {
        return 1.0;
    }
    2.0 * matching_characters(a, b) as f64 / total as f64
}

fn matching_characters(a: &[char], b: &[char]) -> usize {
    use std::collections::HashMap;
    let mut b2j: HashMap<char, Vec<usize>> = HashMap::new();
    for (j, c) in b.iter().enumerate() {
        b2j.entry(*c).or_default().push(j);
    }
    // difflib's find_longest_match: earliest in a, then earliest in b, among the longest runs.
    let longest = |alo: usize, ahi: usize, blo: usize, bhi: usize| -> (usize, usize, usize) {
        let (mut besti, mut bestj, mut bestsize) = (alo, blo, 0);
        let mut j2len: HashMap<usize, usize> = HashMap::new();
        for (i, ch) in a.iter().enumerate().take(ahi).skip(alo) {
            let mut newj2len: HashMap<usize, usize> = HashMap::new();
            if let Some(js) = b2j.get(ch) {
                for &j in js {
                    if j < blo {
                        continue;
                    }
                    if j >= bhi {
                        break;
                    }
                    let k = if j > 0 { j2len.get(&(j - 1)).copied().unwrap_or(0) } else { 0 } + 1;
                    newj2len.insert(j, k);
                    if k > bestsize {
                        besti = i + 1 - k;
                        bestj = j + 1 - k;
                        bestsize = k;
                    }
                }
            }
            j2len = newj2len;
        }
        (besti, bestj, bestsize)
    };
    let mut matched = 0;
    let mut queue = vec![(0, a.len(), 0, b.len())];
    while let Some((alo, ahi, blo, bhi)) = queue.pop() {
        let (i, j, k) = longest(alo, ahi, blo, bhi);
        if k > 0 {
            matched += k;
            if alo < i && blo < j {
                queue.push((alo, i, blo, j));
            }
            if i + k < ahi && j + k < bhi {
                queue.push((i + k, ahi, j + k, bhi));
            }
        }
    }
    matched
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOLDER: &str = "2020_Gao_Kinetic_Model_PFAS_Electron_Beam";
    const TITLE: &str = "Kinetic Model of Perfluoroalkyl Substances Removal via Electron Beam Irradiation";
    const OTHER: &str = "Spatial tracking of molecular species in track structure simulations";

    fn card(key: &str, title: &str, doi: &str) -> String {
        let doi = if doi.is_empty() { "      # none" } else { doi };
        format!("---\nkey: {key}\ntitle: \"{title}\"\ndoi: {doi}\n---\n")
    }

    /// The base of tests/test_dedup.py's `root` fixture.
    fn records() -> Vec<Record> {
        vec![
            card_record(&card("Gao_2020", TITLE, ""), FOLDER).unwrap(),
            card_record(&card("Velten_2023", OTHER, "10.1016/j.radphyschem.2023.111194"), "2023_Velten_Spatial")
                .unwrap(),
        ]
    }

    fn keys(hits: &[(Record, &str)]) -> Vec<(String, String)> {
        hits.iter().map(|(r, why)| (r.key.clone().unwrap(), why.to_string())).collect()
    }

    // test_cards_read_title_and_empty_doi
    #[test]
    fn cards_read_title_and_empty_doi() {
        let records = records();
        assert_eq!(records[0].doi, None);
        assert_eq!(records[0].title, TITLE);
        assert_eq!(records[1].doi.as_deref(), Some("10.1016/j.radphyschem.2023.111194"));
    }

    // test_local_match_by_own_doi
    // scenario: ingest-runs/Own DOI matches
    #[test]
    fn local_match_by_own_doi() {
        let hits = match_text(&["Some page https://doi.org/10.1016/J.RADPHYSCHEM.2023.111194."], &records());
        assert_eq!(keys(&hits), [("Velten_2023".to_string(), "same DOI".to_string())]);
    }

    // test_local_match_by_title_on_page_1_ignores_case_accents_and_breaks
    // scenario: ingest-runs/Title on page one matches
    #[test]
    fn local_match_by_title_on_page_1_ignores_case_accents_and_breaks() {
        let page = "A Thesis\nKINETIC MODEL OF PERFLUOROALKYL SUB-\nSTANCES REMOVAL VIA ELECTRON BEAM IRRADIATION";
        let hits = match_text(&[page], &records());
        assert_eq!(keys(&hits), [("Gao_2020".to_string(), "same title on page 1".to_string())]);
        // accents fold: the same title with accented letters
        assert_eq!(normalise("Pérfluoroalkyl Ünïcode ﬁne"), "perfluoroalkylunicodefine");
    }

    // test_local_ignores_citations_on_later_pages_and_later_dois
    // scenario: ingest-runs/Citations do not match
    #[test]
    fn local_ignores_citations_on_later_pages_and_later_dois() {
        let pages = vec![
            "Own paper doi:10.1000/own and cites 10.1016/j.radphyschem.2023.111194".to_string(),
            format!("References: {TITLE}"),
        ];
        assert!(match_text(&pages, &records()).is_empty());
    }

    // test_identity_match_needs_the_whole_title
    // scenario: ingest-runs/Part of a title does not match
    #[test]
    fn identity_match_needs_the_whole_title() {
        let records = records();
        let upper = format!("{}.", TITLE.to_uppercase());
        assert_eq!(match_identity(None, &[upper], &records)[0].0.key.as_deref(), Some("Gao_2020"));
        assert!(match_identity(None, &["Kinetic Model of Perfluoroalkyl Substances"], &records).is_empty());
        let by_doi = match_identity(Some("10.1016/J.RADPHYSCHEM.2023.111194."), &[] as &[&str], &records);
        assert_eq!(keys(&by_doi), [("Velten_2023".to_string(), "same DOI".to_string())]);
    }

    #[test]
    fn describe_names_the_card_or_the_folder() {
        let r = &records()[0];
        assert_eq!(describe(r, "same title"), format!("likely Gao_2020 ({FOLDER}): same title"));
        let bare = Record { key: None, folder: "2024_New_paper".into(), title: String::new(), doi: None };
        assert_eq!(
            describe(&bare, "same text on its first pages"),
            "likely folder 2024_New_paper, no card yet: same text on its first pages"
        );
    }

    #[test]
    fn card_without_a_title_has_no_record_and_a_comment_ends_a_bare_title() {
        assert_eq!(card_record("---\nkey: A_1\n---\n", "f"), None);
        let r = card_record("---\nkey: A_1\ntitle: Plain title # note\ndoi: \"10.1234/abc.\"\n---\n", "f").unwrap();
        assert_eq!(r.title, "Plain title");
        assert_eq!(r.doi.as_deref(), Some("10.1234/abc"));
        let q = card_record("---\ntitle: \"A \\\"quoted\\\" title\"\n---\n", "f").unwrap();
        assert_eq!((q.title.as_str(), q.key), ("A \"quoted\" title", None));
    }

    /// Values computed with Python's `difflib.SequenceMatcher(None, a, b, autojunk=False).ratio()`.
    #[test]
    fn ratio_is_difflibs() {
        let chars = |s: &str| -> Vec<char> { s.chars().collect() };
        let long = "kineticmodelofperfluoroalkylsubstancesremovalviaelectronbeamirradiation";
        let cases = [
            ("abcabcabc", "abcxabcabc", 0.631578947368421),
            (long, "kineticmodelofperfluoroalkylsubstances", 0.6972477064220184),
            (long, "kineticmodelofperfluoroalkylsubstancesremovalviaelectronbeamirradiaton", 0.9929078014184397),
            ("", "", 1.0),
            ("aaaa", "aa", 0.6666666666666666),
            ("abxcd", "cdabx", 0.6),
        ];
        for (a, b, want) in cases {
            assert_eq!(ratio(&chars(a), &chars(b)), want, "{a} / {b}");
        }
    }
}
