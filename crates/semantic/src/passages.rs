//! The texts that get a vector: the **Card vector** text of a paper and its **Passages**.
//!
//! A Card vector's text is the card's title, one-line summary, key findings and tags (the model
//! truncates it at 256 word-pieces). A Passage is a window of about [`WINDOW_WORDS`] words, with
//! [`OVERLAP_WORDS`] words shared with the next one, inside one page of a `.lite.md` or
//! `.si.lite.md`: a window never crosses a `<!-- page N -->` marker, and the marker is never part
//! of its text. `notes/` is not embedded.

use std::collections::BTreeMap;

use literarthur_core::frontmatter;
use literarthur_core::papers::{self, Paper};
use literarthur_core::FileSource;
use serde::Serialize;

/// Words per Passage window.
pub const WINDOW_WORDS: usize = 200;
/// Words a window shares with the next one on the same page.
pub const OVERLAP_WORDS: usize = 30;

/// Which text of a paper a Passage comes from.
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// The paper's `.lite.md`.
    Main,
    /// The paper's supplement, `<folder>.si.lite.md`.
    Si,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Main => "main",
            Source::Si => "si",
        }
    }

    pub fn parse(s: &str) -> Option<Source> {
        match s {
            "main" => Some(Source::Main),
            "si" => Some(Source::Si),
            _ => None,
        }
    }
}

/// One window of a page's text, with where it comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passage {
    /// The paper's Key (card frontmatter).
    pub key: String,
    pub source: Source,
    /// PDF page index (of the supplement PDF for [`Source::Si`]).
    pub page: u32,
    /// The window's words, joined by single spaces.
    pub text: String,
}

/// The text of a section `## <heading>` of a card body (case-insensitive), up to the next `## `
/// heading; leading `- ` bullet marks are dropped. Empty when the section is missing.
fn section(body: &str, heading: &str) -> String {
    let mut inside = false;
    let mut lines: Vec<&str> = Vec::new();
    for line in body.lines() {
        if let Some(h) = line.strip_prefix("## ") {
            inside = h.trim().eq_ignore_ascii_case(heading);
            continue;
        }
        if inside {
            let l = line.trim();
            let l = l.strip_prefix("- ").unwrap_or(l);
            if !l.is_empty() {
                lines.push(l);
            }
        }
    }
    lines.join("\n")
}

/// The Card vector text of a card: title, one-line summary, key findings and tags, read through
/// the core card parser and frontmatter. `Err` when the card does not parse.
pub fn card_text(folder: &str, doc: &str) -> Result<(Paper, String), String> {
    let paper = papers::parse_card(folder, doc)?;
    let (_, body) = frontmatter::parse(doc);
    let mut parts = vec![paper.title.clone()];
    for heading in ["One-line summary", "Key findings"] {
        let s = section(body, heading);
        if !s.is_empty() {
            parts.push(s);
        }
    }
    if !paper.tags.is_empty() {
        parts.push(format!("Tags: {}", paper.tags.join(", ")));
    }
    let text = parts.join("\n");
    Ok((paper, text))
}

/// `(page index, text)` of every page section of a `.lite.md`, in file order. A marker is a line
/// `<!-- page N -->`; text before the first marker belongs to no page and is dropped. The marker
/// line is not part of the text.
pub fn page_sections(text: &str) -> Vec<(u32, String)> {
    let mut out: Vec<(u32, String)> = Vec::new();
    for line in text.lines() {
        let marker = line
            .trim()
            .strip_prefix("<!-- page ")
            .and_then(|r| r.strip_suffix(" -->"))
            .and_then(|n| n.parse::<u32>().ok());
        match marker {
            Some(n) => out.push((n, String::new())),
            None => {
                if let Some((_, t)) = out.last_mut() {
                    t.push_str(line);
                    t.push('\n');
                }
            }
        }
    }
    out
}

/// Windows of `size` words with `overlap` words shared between neighbours, over the words of
/// `text`. Every window but possibly the last has `size` words; the last one always holds words
/// no earlier window has. A text with no word has no window.
pub fn windows(text: &str, size: usize, overlap: usize) -> Vec<String> {
    assert!(size > overlap, "a window must be longer than its overlap");
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut out = Vec::new();
    let mut start = 0;
    while start < words.len() {
        let end = (start + size).min(words.len());
        out.push(words[start..end].join(" "));
        if end == words.len() {
            break;
        }
        start += size - overlap;
    }
    out
}

/// The text of one page of a paper, whole: what the cache hashes to know whether the page changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub source: Source,
    pub page: u32,
    pub text: String,
}

impl Page {
    /// The page's Passages for the paper `key`.
    pub fn passages(&self, key: &str) -> Vec<Passage> {
        windows(&self.text, WINDOW_WORDS, OVERLAP_WORDS)
            .into_iter()
            .map(|text| Passage { key: key.to_string(), source: self.source, page: self.page, text })
            .collect()
    }
}

/// The pages of a paper's main text and supplement that hold at least one word, main first, then
/// by page index. Two sections with the same page index (a malformed file) are joined.
pub fn paper_pages(src: &dyn FileSource, folder: &str) -> Vec<Page> {
    let mut out = Vec::new();
    for (source, si) in [(Source::Main, false), (Source::Si, true)] {
        let Some((_, body)) = papers::full_text(src, folder, si) else {
            continue;
        };
        let mut by_page: BTreeMap<u32, String> = BTreeMap::new();
        for (page, text) in page_sections(&body) {
            let slot = by_page.entry(page).or_default();
            slot.push_str(&text);
        }
        for (page, text) in by_page {
            if text.split_whitespace().next().is_some() {
                out.push(Page { source, page, text });
            }
        }
    }
    out
}

/// Every Passage of a paper (main text, then supplement), in page order.
pub fn paper_passages(src: &dyn FileSource, folder: &str, key: &str) -> Vec<Passage> {
    paper_pages(src, folder).iter().flat_map(|p| p.passages(key)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use literarthur_core::MemSource;

    fn numbered(from: usize, n: usize) -> String {
        (from..from + n).map(|i| format!("w{i}")).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn windows_overlap_and_end_with_new_words() {
        let text = numbered(0, 400);
        let w = windows(&text, 150, 30);
        // starts at 0, 120, 240; the third reaches word 390; the fourth (360..400) ends the text.
        assert_eq!(w.len(), 4);
        assert!(w[0].starts_with("w0 ") && w[0].ends_with(" w149"));
        assert!(w[1].starts_with("w120 ") && w[1].ends_with(" w269"));
        assert_eq!(w[0].split(' ').count(), 150);
        assert!(w[3].starts_with("w360 ") && w[3].ends_with(" w399"));
        // 30 shared words between neighbours
        let tail: Vec<&str> = w[0].split(' ').skip(120).collect();
        let head: Vec<&str> = w[1].split(' ').take(30).collect();
        assert_eq!(tail, head);
    }

    #[test]
    fn production_windows_use_the_constants() {
        let step = WINDOW_WORDS - OVERLAP_WORDS;
        let page = Page { source: Source::Main, page: 1, text: numbered(0, WINDOW_WORDS + step + 1) };
        let ps = page.passages("K");
        assert_eq!(ps.len(), 3);
        assert_eq!(ps[0].text.split(' ').count(), WINDOW_WORDS);
        assert!(ps[1].text.starts_with(&format!("w{step} ")));
        assert!(ps[2].text.starts_with(&format!("w{} ", 2 * step)) && ps[2].text.ends_with(&format!("w{}", WINDOW_WORDS + step)));
        let tail: Vec<&str> = ps[0].text.split(' ').skip(step).collect();
        let head: Vec<&str> = ps[1].text.split(' ').take(OVERLAP_WORDS).collect();
        assert_eq!(tail, head);
    }

    #[test]
    fn short_and_exact_texts() {
        assert!(windows("", 150, 30).is_empty());
        assert!(windows(" \n\t ", 150, 30).is_empty());
        assert_eq!(windows("a  b\nc", 150, 30), ["a b c"]);
        // exactly one window: no trailing window made only of overlap
        assert_eq!(windows(&numbered(0, 150), 150, 30).len(), 1);
        // 151 words: the second window holds the new word and the 30 before it
        let w = windows(&numbered(0, 151), 150, 30);
        assert_eq!(w.len(), 2);
        assert!(w[1].starts_with("w120 ") && w[1].ends_with(" w150"));
    }

    #[test]
    fn page_sections_split_on_markers_and_drop_what_precedes_the_first() {
        let t = "preamble\n<!-- page 1 -->\nOne a\nOne b\n  <!-- page 3 -->  \nThree\n<!-- page 4 -->\n";
        assert_eq!(
            page_sections(t),
            vec![(1, "One a\nOne b\n".to_string()), (3, "Three\n".to_string()), (4, String::new())]
        );
        // not a marker: inline, or no number
        assert_eq!(page_sections("<!-- page 1 -->\nsee <!-- page 2 --> here\n<!-- page x -->\n").len(), 1);
    }

    #[test]
    fn passages_never_cross_a_page_and_carry_no_marker() {
        let lite = format!("<!-- page 1 -->\n{}\n<!-- page 2 -->\n{}\n", numbered(0, 100), numbered(1000, 250));
        let si = "<!-- page 7 -->\nSupplement text here.\n";
        let src: MemSource = [
            ("papers/p/p.lite.md", lite.as_str()),
            ("papers/p/p.si.lite.md", si),
            ("papers/p/card.md", "---\nkey: P_1\ntitle: T\n---\n"),
        ]
        .into_iter()
        .collect();
        let ps = paper_passages(&src, "p", "P_1");
        // page 1: one window of 100 words; page 2: 250 words -> starts 0 and 170 -> 2 windows; SI: 1
        assert_eq!(ps.len(), 4);
        assert!(ps.iter().all(|p| p.key == "P_1" && !p.text.contains("<!--") && !p.text.contains("page")));
        assert_eq!((ps[0].source, ps[0].page, ps[0].text.split(' ').count()), (Source::Main, 1, 100));
        assert!(ps[0].text.ends_with("w99"), "page 1 text must not run into page 2");
        assert!(ps[1].text.starts_with("w1000 ") && ps[1].page == 2);
        assert!(ps[2].text.starts_with("w1170 ") && ps[2].text.ends_with("w1249"));
        assert_eq!((ps[3].source, ps[3].page, ps[3].text.as_str()), (Source::Si, 7, "Supplement text here."));
    }

    #[test]
    fn empty_pages_and_missing_texts_give_nothing() {
        let src: MemSource = [("papers/p/p.lite.md", "<!-- page 1 -->\n<!-- page 2 -->\n  \n")].into_iter().collect();
        assert!(paper_passages(&src, "p", "K").is_empty());
        assert!(paper_passages(&src, "nope", "K").is_empty());
    }

    #[test]
    fn card_text_is_title_summary_findings_and_tags() {
        let doc = "---\nkey: K_1\ntitle: \"A title\"\ntags: [flash, oxygen]\n---\n\n## One-line summary\nThe summary.\n\n## Key findings\n- First finding (§2).\n- Second finding.\n\n## Methods\nNot embedded.\n";
        let (paper, text) = card_text("f", doc).unwrap();
        assert_eq!(paper.key, "K_1");
        assert_eq!(text, "A title\nThe summary.\nFirst finding (§2).\nSecond finding.\nTags: flash, oxygen");
        assert!(!text.contains("Not embedded"));
        // sections missing: title and tags only
        let (_, bare) = card_text("f", "---\nkey: K\ntitle: T\n---\nbody").unwrap();
        assert_eq!(bare, "T");
        assert!(card_text("f", "no frontmatter").is_err());
    }
}
