//! The lite text of a converted paper: page furniture and back matter dropped (the former
//! `tools/ocr/mdtrim.py`, ported line for line; it gives the same text byte for byte).
//!
//! Page markers: a line `<!-- page N -->` (N = 1-based page index in the PDF) opens each page's
//! text. Trimming never counts them as text, and a marker whose page was cut with a back-matter
//! section is kept when the text resumes on that page, so the markers that remain always match the
//! page they precede.
//!
//! The regexes are Python's: `\s` and `\w` keep Python's classes ([`crate::pytext::py_regex`]),
//! `\d` is any Unicode decimal digit in both, and the back-matter headings match case-insensitively
//! as Python's `re.I` does (`ı` and `İ` count as `i`).

use std::sync::OnceLock;

use regex::Regex;

use crate::pytext::{py_regex, strip, RE_WORD};

/// The back-matter section headings, as mdtrim.py's `BACK`: matched at the start of a stripped line,
/// case-insensitively, and followed by the end of the line or a character that is not a word one
/// (Python's `\b`).
fn back() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        let words = "acknowledge?ments?|references|bibliography|funding|\
                     author contributions?|author declarations|declarations|\
                     conflicts? of interest|competing interests?|\
                     data availability(?: statement)?|open access";
        // Python's re.I also folds the dotless ı and the dotted İ onto i; Rust's simple case folding does not.
        let words = words.replace('i', "[iıİ]");
        let pattern = format!(r"^(?:#+\s*)?\**\s*(?i:{words})(?:$|[^{}])", &RE_WORD[1..RE_WORD.len() - 1]);
        py_regex(&pattern)
    })
}

fn marker_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^<!-- page (\d+) -->$").expect("marker regex"))
}

fn page_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| py_regex(r"^\d*\s*Page \d+ of \d+\s*\d*$|^\d{1,2} \w+ \d{4} \d\d:\d\d:\d\d$"))
}

fn blank_lines() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\n{3,}").expect("blank-lines regex"))
}

/// `re.sub(r"\n{3,}", "\n\n", text)`: runs of blank lines collapsed to one.
pub fn collapse_blank_lines(text: &str) -> String {
    blank_lines().replace_all(text, "\n\n").into_owned()
}

/// The marker line of the page with 1-based PDF page index `index`.
pub fn page_marker(index: i64) -> String {
    format!("<!-- page {index} -->")
}

/// A page marker line (surrounding white space ignored).
pub fn is_marker(line: &str) -> bool {
    marker_re().is_match(strip(line))
}

/// The text without its page markers (each with the blank line after it).
pub fn strip_markers(text: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?m)^<!-- page \d+ -->[ \t]*\n(?:[ \t]*\n)?").expect("strip regex"));
    let text = re.replace_all(text, "");
    format!("{}\n", strip(&collapse_blank_lines(&text)))
}

/// Drop back-matter sections found in the last half of the file. Returns the lines kept and the
/// headings cut (their first 25 characters).
///
/// A cut ends at the next heading that is not back matter, so appendices placed after the
/// acknowledgements survive. A page marker and the blank line after it are not text: they do not
/// count toward the "last half", so markers never move a cut.
pub fn strip_back_matter(lines: &[&str]) -> (Vec<String>, Vec<String>) {
    let mut spacer = vec![false; lines.len()]; // markers and the blank line after each
    for (i, ln) in lines.iter().enumerate() {
        if is_marker(ln) {
            spacer[i] = true;
            if i + 1 < lines.len() && strip(lines[i + 1]).is_empty() {
                spacer[i + 1] = true;
            }
        }
    }
    let total = lines.len() - spacer.iter().filter(|s| **s).count();
    let (mut keep, mut cut) = (Vec::new(), Vec::new());
    let (mut skipping, mut pending, mut seen): (bool, Option<String>, usize) = (false, None, 0);
    for (n, ln) in lines.iter().enumerate() {
        if spacer[n] {
            if is_marker(ln) {
                if skipping {
                    pending = Some(strip(ln).to_string()); // the page the cut runs into
                } else {
                    keep.push(ln.to_string());
                }
            } else if !skipping {
                keep.push(ln.to_string());
            }
            continue;
        }
        let i = seen;
        seen += 1;
        let st = strip(ln);
        if back().is_match(st) && 2 * i > total {
            if !skipping {
                cut.push(st.chars().take(25).collect());
            }
            skipping = true;
        } else if skipping && st.starts_with('#') {
            skipping = false;
            if let Some(p) = pending.take() {
                keep.push(p);
                keep.push(String::new());
            }
        }
        if !skipping {
            keep.push(ln.to_string());
        }
    }
    (keep, cut)
}

/// Drop page furniture: page counters and text lines repeated 4 times or more. Returns the lines
/// kept and the lines removed with their counts (in first-seen order, as Python's `Counter`).
pub fn strip_running_lines(lines: &[String]) -> (Vec<String>, Vec<(String, usize)>) {
    let mut count: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for ln in lines {
        *count.entry(strip(ln)).or_default() += 1;
    }
    static LETTERS: OnceLock<Regex> = OnceLock::new();
    let letters = LETTERS.get_or_init(|| Regex::new("[A-Za-z]{3}").expect("letters regex"));
    let is_noise = |ln: &str| -> bool {
        let s = strip(ln);
        if s.is_empty() {
            return false;
        }
        if page_re().is_match(s) {
            return true;
        }
        let len = s.chars().count();
        count[s] >= 4
            && (12..100).contains(&len)
            && letters.is_match(s)
            && !s.starts_with(['\\', '$', '!', '#', '|', '-', '<'])
            && !s.contains('=')
    };
    let mut removed: Vec<(String, usize)> = Vec::new();
    let mut kept = Vec::new();
    for ln in lines {
        if is_noise(ln) {
            let s = strip(ln);
            match removed.iter_mut().find(|(r, _)| r == s) {
                Some((_, n)) => *n += 1,
                None => removed.push((s.to_string(), 1)),
            }
        } else {
            kept.push(ln.clone());
        }
    }
    (kept, removed)
}

/// What [`trim`] made of a text.
#[derive(Debug, Clone, PartialEq)]
pub struct Trimmed {
    /// The lite text.
    pub text: String,
    /// The furniture lines removed, with their counts.
    pub removed: Vec<(String, usize)>,
    /// The back-matter headings cut.
    pub cut: Vec<String>,
}

/// The lite text of a converted Markdown text: back matter, then furniture dropped, blank-line
/// runs collapsed, one final newline.
pub fn trim(text: &str) -> Trimmed {
    let lines: Vec<&str> = text.split('\n').collect();
    let (lines, cut) = strip_back_matter(&lines);
    let (lines, removed) = strip_running_lines(&lines);
    let joined = collapse_blank_lines(&lines.join("\n"));
    Trimmed { text: format!("{}\n", crate::pytext::rstrip(&joined)), removed, cut }
}

#[cfg(test)]
mod tests {
    //! tests/test_lite.py, mdtrim section (ported; mdtrim.py and test_lite.py are gone).
    use super::*;

    // test_marker_and_strip_markers
    #[test]
    fn marker_and_strip_markers() {
        assert_eq!(page_marker(7), "<!-- page 7 -->");
        assert!(is_marker("<!-- page 12 -->") && !is_marker("<!-- page x -->"));
        let text = "<!-- page 1 -->\n\nA\n\n<!-- page 2 -->\n\nB\n";
        assert_eq!(strip_markers(text), "A\n\nB\n");
    }

    // test_markers_do_not_count_toward_the_back_matter_threshold
    #[test]
    fn markers_do_not_count_toward_the_back_matter_threshold() {
        let mut plain: Vec<String> = (0..10).map(|i| format!("line {i}")).collect();
        plain.push("## Acknowledgements".into());
        plain.push("thanks".into());
        let mut marked: Vec<String> = Vec::new();
        for (i, ln) in plain.iter().enumerate() {
            marked.extend([format!("<!-- page {} -->", i + 1), String::new(), ln.clone()]);
            // markers triple the line count
        }
        let plain_refs: Vec<&str> = plain.iter().map(String::as_str).collect();
        let marked_refs: Vec<&str> = marked.iter().map(String::as_str).collect();
        let (keep_plain, cut_plain) = strip_back_matter(&plain_refs);
        let (keep_marked, cut_marked) = strip_back_matter(&marked_refs);
        assert_eq!(cut_plain, ["## Acknowledgements"]);
        assert_eq!(cut_marked, cut_plain);
        let kept: Vec<&String> = keep_marked.iter().filter(|ln| !is_marker(ln) && !ln.is_empty()).collect();
        assert_eq!(kept, keep_plain.iter().collect::<Vec<_>>());
    }

    // test_cut_keeps_the_marker_of_the_page_the_text_resumes_on
    #[test]
    fn cut_keeps_the_marker_of_the_page_the_text_resumes_on() {
        let body = (0..8).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
        let text = format!(
            "<!-- page 1 -->\n\n{body}\n\n<!-- page 2 -->\n\nmore\n\n## Acknowledgements\n\nthanks\n\n\
             <!-- page 3 -->\n\n## Appendix A\n\nextra\n"
        );
        let out = trim(&text).text;
        assert!(!out.contains("thanks"));
        assert!(out.find("<!-- page 3 -->").unwrap() < out.find("## Appendix A").unwrap());
        assert_eq!(out.matches("<!-- page 2 -->").count(), 1);
    }

    // test_trim_matches_the_old_output_apart_from_markers
    #[test]
    fn trim_matches_the_old_output_apart_from_markers() {
        let pages = ["# T\n\nl1\nl2\nl3", "l4\nl5\nl6", "## Acknowledgements\n\nthanks"];
        let plain = pages.join("\n\n");
        let marked = pages
            .iter()
            .enumerate()
            .map(|(i, t)| format!("<!-- page {} -->\n\n{t}", i + 1))
            .collect::<Vec<_>>()
            .join("\n\n");
        assert!(!trim(&plain).text.contains("Acknowledgements"));
        assert_eq!(strip_markers(&trim(&marked).text), trim(&plain).text);
    }

    /// Outputs of mdtrim.py (Python 3.14) on the cases its regexes treat in a Python way.
    #[test]
    fn python_classes_and_case_folding() {
        // `\b`: a superscript is a word character for Python, so "References²" is no heading
        let lines = |head: &str| -> Vec<String> {
            let mut v: Vec<String> = (0..6).map(|i| format!("text {i}")).collect();
            v.extend([head.to_string(), "[1] A.".into()]);
            v
        };
        for (head, is_cut) in [
            ("## References²", false),
            ("## References:", true),
            ("## REFERENCES", true),
            ("## Acknowledgments", true),
            ("## Acknowledgementsx", false),
            ("## Acknowledgment_s", false),
            ("**Funding**", true),
            ("## Fundıng", true),
            ("## FUNDİNG", true),
            ("\u{1c}## Funding", true),
        ] {
            let v = lines(head);
            let refs: Vec<&str> = v.iter().map(String::as_str).collect();
            assert_eq!(!strip_back_matter(&refs).1.is_empty(), is_cut, "{head:?}");
        }
        // page counters: `\w` takes any letter; `\s` the separators
        let furniture = ["3 Page 4 of 12", "Page 4 of 12\u{1f}5", "12 Décembre 2024 10:11:12", "Page ٤ of ١٢"];
        for f in furniture {
            assert!(page_re().is_match(f), "{f:?}");
        }
        let repeated = vec!["A running head line".to_string(); 4];
        let (kept, removed) = strip_running_lines(&repeated);
        assert!(kept.is_empty() && removed == [("A running head line".to_string(), 4)]);
        let eleven = vec!["Short head!".to_string(); 5]; // 11 characters: kept
        assert_eq!(strip_running_lines(&eleven).0.len(), 5);
    }
}
