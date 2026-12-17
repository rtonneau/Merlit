//! The `[@...]` citations of a Markdown text: find them, parse one, name what a suffix says.
//!
//! Pure: it takes text and gives values, so the CLI (`review`), the base check and the
//! Dashboard can share one grammar (the one `tools/base/check.py` had: `CITE_RE`, `CITE_PDF_RE`,
//! `CITE_SI_RE`, `CITE_CARD_RE`, `MARKER_RE`).
//!
//! - [`locate`] finds the citation candidates of a text (`[@` up to the next `]` or line break);
//!   [`blank_code`] first blanks fenced and inline code, which holds no citation.
//! - [`parse`] judges one candidate: `[@Key]`, `[@Key#type-N]`, `[@Key, suffix]` (a suffix may
//!   follow a record too). `None` is a malformed citation.
//! - [`classify`] names a suffix: `PDF p. N[, §Section]`, `SI p. N[, §Section]`, `card[, §Section]`,
//!   `unverified`, `proposed`, anything else.
//! - [`extract`] does all of it for a draft: one [`Found`] per citation with its line and the
//!   sentence that holds it.
//! - [`cited_records`] names the records a text cites, for the guard of a re-import.
//! - [`page_text`] and [`marker_pages`] read the `<!-- page N -->` markers of a `.lite.md`.

use std::collections::BTreeSet;

use crate::pytext::{is_space, lstrip, splitlines, strip};

/// A well-formed citation: `[@key#record, suffix]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CitationRef {
    pub key: String,
    /// The part after `#`: `rate-1`.
    pub record: Option<String>,
    /// The text after the first comma, leading white space dropped (see [`CitationRef::suffix`]).
    pub raw_suffix: Option<String>,
}

impl CitationRef {
    /// The suffix, stripped: `unverified`, `PDF p. 3, §Results`, `card`, ...
    pub fn suffix(&self) -> Option<&str> {
        self.raw_suffix.as_deref().map(strip)
    }
}

/// What a suffix says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Suffix {
    /// `PDF p. N` or `PDF p. N, §Section`
    Pdf {
        page: u64,
    },
    /// `SI p. N` or `SI p. N, §Section`
    Si {
        page: u64,
    },
    /// `card` or `card, §Section`
    Card,
    Unverified,
    Proposed,
    Other,
}

/// Parse a citation candidate (as [`locate`] returns it). The grammar:
/// `[@` key (no `]`, white space, `,` or `#`; one or more) [`#` record (no `]`, white space or `,`;
/// one or more)] [`,` white space* suffix (no `]`)] `]`.
pub fn parse(raw: &str) -> Option<CitationRef> {
    let body = raw.strip_prefix("[@")?.strip_suffix(']')?;
    if body.contains(']') {
        return None;
    }
    let key_end = body.find(|c: char| is_space(c) || c == ',' || c == '#').unwrap_or(body.len());
    if key_end == 0 {
        return None;
    }
    let key = &body[..key_end];
    let mut rest = &body[key_end..];
    let mut record = None;
    if let Some(after) = rest.strip_prefix('#') {
        let end = after.find(|c: char| is_space(c) || c == ',').unwrap_or(after.len());
        if end == 0 {
            return None;
        }
        record = Some(after[..end].to_string());
        rest = &after[end..];
    }
    let raw_suffix = if rest.is_empty() { None } else { Some(lstrip(rest.strip_prefix(',')?).to_string()) };
    Some(CitationRef { key: key.to_string(), record, raw_suffix })
}

/// `PDF p. 3` / `SI p. 3` with an optional `, §Section` tail: the page.
fn page_ref(s: &str, prefix: &str) -> Option<u64> {
    let rest = s.strip_prefix(prefix)?;
    let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    if digits == 0 {
        return None;
    }
    let page = rest[..digits].parse().ok()?;
    let tail = &rest[digits..];
    (tail.is_empty() || tail.strip_prefix(", §").is_some_and(|t| !t.is_empty())).then_some(page)
}

/// Name a (stripped) suffix.
pub fn classify(suffix: &str) -> Suffix {
    if let Some(page) = page_ref(suffix, "PDF p. ") {
        Suffix::Pdf { page }
    } else if let Some(page) = page_ref(suffix, "SI p. ") {
        Suffix::Si { page }
    } else if suffix == "card" || suffix.strip_prefix("card, §").is_some_and(|t| !t.is_empty()) {
        Suffix::Card
    } else if suffix == "unverified" {
        Suffix::Unverified
    } else if suffix == "proposed" {
        Suffix::Proposed
    } else {
        Suffix::Other
    }
}

fn blank(s: &str) -> String {
    s.chars().map(|c| if c == '\n' { '\n' } else { ' ' }).collect()
}

/// The text with fenced code (``` or ~~~ at the start of a line, up to a later line that holds
/// only that fence) and inline code (`` `...` `` on one line) blanked: every character but a line
/// break becomes a space, so lines and the order of the rest are kept. A fence with no closing
/// line blanks nothing. A line ends at `\n` only.
pub fn blank_code(text: &str) -> String {
    let mut starts = vec![0];
    starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
    let line_end = |s: usize| text[s..].find('\n').map_or(text.len(), |n| s + n);
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut li = 0;
    while li < starts.len() {
        let s = starts[li];
        let fence = ["```", "~~~"].into_iter().find(|f| text[s..].starts_with(f));
        let close = fence.and_then(|f| {
            (li + 1..starts.len()).find(|&j| {
                let t = starts[j];
                text[t..].starts_with(f) && text[t + 3..line_end(t)].chars().all(|c| c == ' ' || c == '\t')
            })
        });
        match close {
            Some(j) => {
                let end = line_end(starts[j]);
                out.push_str(&text[copied..s]);
                out.push_str(&blank(&text[s..end]));
                copied = end;
                li = j + 1;
            }
            None => li += 1,
        }
    }
    out.push_str(&text[copied..]);
    let mut res = String::with_capacity(out.len());
    let mut i = 0;
    while i < out.len() {
        let rest = &out[i..];
        if let Some(after) = rest.strip_prefix('`') {
            if let Some(n) = after.find(['`', '\n']).filter(|&n| after.as_bytes()[n] == b'`') {
                res.push_str(&blank(&rest[..n + 2]));
                i += n + 2;
                continue;
            }
        }
        let c = rest.chars().next().unwrap_or(' ');
        res.push(c);
        i += c.len_utf8();
    }
    res
}

/// Citation candidates of `text`: `(byte offset, text)` of every `[@` followed by anything but `]`
/// or a line break, and the closing `]` when there is one. Candidates do not overlap.
pub fn locate(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(n) = text[i..].find("[@") {
        let start = i + n;
        let mut end = start + 2 + text[start + 2..].find([']', '\n']).unwrap_or(text.len() - start - 2);
        if text[end..].starts_with(']') {
            end += 1;
        }
        out.push((start, &text[start..end]));
        i = end;
    }
    out
}

/// The sentence of the paragraph of `text` that holds byte offset `pos`, white space collapsed.
/// A paragraph ends at a blank line (`\n\n`); a sentence ends at white space after `.`, `!` or `?`.
pub fn sentence(text: &str, pos: usize) -> String {
    let start = text[..pos].rfind("\n\n").map_or(0, |i| i + 2);
    let end = text[pos..].find("\n\n").map_or(text.len(), |i| pos + i);
    let para = &text[start..end];
    let at = pos - start;
    let collapse = |s: &str| s.split(is_space).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    let mut begin = 0;
    let mut prev: Option<char> = None;
    let mut it = para.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        if is_space(c) && matches!(prev, Some('.' | '!' | '?')) {
            let mut m_end = i + c.len_utf8();
            while let Some(&(j, d)) = it.peek() {
                if !is_space(d) {
                    break;
                }
                m_end = j + d.len_utf8();
                it.next();
            }
            if m_end > at {
                return collapse(&para[begin..i]);
            }
            begin = m_end;
            prev = Some(' ');
        } else {
            prev = Some(c);
        }
    }
    collapse(&para[begin..])
}

/// One citation of a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// The citation as written: `[@Key#rate-1, unverified]`.
    pub raw: String,
    /// `None` when the citation is malformed.
    pub parsed: Option<CitationRef>,
    /// 1-based line.
    pub line: usize,
    /// The sentence that holds it.
    pub sentence: String,
}

/// The citations of a draft, in order. Citations inside fenced or inline code are ignored.
pub fn extract(text: &str) -> Vec<Found> {
    let body = blank_code(text);
    locate(&body)
        .into_iter()
        .map(|(pos, raw)| Found {
            raw: raw.to_string(),
            parsed: parse(raw),
            line: body[..pos].matches('\n').count() + 1,
            sentence: sentence(&body, pos),
        })
        .collect()
}

/// The IDs (`Key#type-N`) of the records that the citations of `text` name, outside code, whatever
/// their suffix. A malformed citation names none.
pub fn cited_records(text: &str) -> BTreeSet<String> {
    extract(text)
        .into_iter()
        .filter_map(|f| f.parsed)
        .filter_map(|c| c.record.map(|r| format!("{}#{r}", c.key)))
        .collect()
}

/// The page of a marker line `<!-- page N -->`.
pub fn marker_page(line: &str) -> Option<u64> {
    let n = line.strip_prefix("<!-- page ")?.strip_suffix(" -->")?;
    if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    n.parse().ok()
}

/// The pages that have a marker in a `.lite.md` text, in file order.
pub fn marker_pages(lite: &str) -> Vec<u64> {
    splitlines(lite).into_iter().filter_map(marker_page).collect()
}

/// The text of PDF page `number` of a `.lite.md` (marker excluded, stripped), or `None` without
/// that marker.
pub fn page_text(lite: &str, number: u64) -> Option<String> {
    let mut chunk: Vec<&str> = Vec::new();
    let mut inside = false;
    for line in splitlines(lite) {
        if let Some(n) = marker_page(line) {
            if inside {
                break;
            }
            inside = n == number;
        } else if inside {
            chunk.push(line);
        }
    }
    inside.then(|| strip(&chunk.join("\n")).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    type Parts = Option<(String, Option<String>, Option<String>)>;

    fn p(raw: &str) -> Parts {
        parse(raw).map(|c| (c.key.clone(), c.record.clone(), c.suffix().map(String::from)))
    }

    fn t(k: &str, r: Option<&str>, s: Option<&str>) -> Parts {
        Some((k.to_string(), r.map(String::from), s.map(String::from)))
    }

    #[test]
    fn parses_every_form() {
        assert_eq!(p("[@A_1]"), t("A_1", None, None));
        assert_eq!(p("[@A_1#rate-1]"), t("A_1", Some("rate-1"), None));
        assert_eq!(p("[@A_1#rate-1, unverified]"), t("A_1", Some("rate-1"), Some("unverified")));
        assert_eq!(p("[@A_1, PDF p. 2, §Results]"), t("A_1", None, Some("PDF p. 2, §Results")));
        assert_eq!(p("[@A_1,card]"), t("A_1", None, Some("card")));
        assert_eq!(p("[@A_1,   ]"), t("A_1", None, Some("")));
        assert_eq!(p("[@A_1#x#y]"), t("A_1", Some("x#y"), None));
    }

    #[test]
    fn rejects_malformed() {
        for raw in ["[@A_1 broken.", "[@]", "[@A_1 x]", "[@A_1#]", "[@A_1#, card]", "[@#a]", "[@A_1] x]", "[@A_1#a b]"]
        {
            assert_eq!(parse(raw), None, "{raw}");
        }
    }

    #[test]
    fn classifies_suffixes() {
        assert_eq!(classify("PDF p. 12"), Suffix::Pdf { page: 12 });
        assert_eq!(classify("PDF p. 2, §Results"), Suffix::Pdf { page: 2 });
        assert_eq!(classify("PDF p. 2, §"), Suffix::Other);
        assert_eq!(classify("PDF p. x"), Suffix::Other);
        assert_eq!(classify("PDF p. 2 "), Suffix::Other);
        assert_eq!(classify("SI p. 3"), Suffix::Si { page: 3 });
        assert_eq!(classify("card, §Known issues"), Suffix::Card);
        assert_eq!(classify("card"), Suffix::Card);
        assert_eq!(classify("unverified"), Suffix::Unverified);
        assert_eq!(classify("proposed"), Suffix::Proposed);
        assert_eq!(classify("cards"), Suffix::Other);
    }

    #[test]
    fn code_holds_no_citation() {
        let text = "a `[@X_1]` b [@Y_2]\n```\n[@Z_3]\n```\nc [@W_4]\n~~~ \n[@V_5]\n~~~\n";
        let raws: Vec<_> = extract(text).into_iter().map(|f| f.raw).collect();
        assert_eq!(raws, ["[@Y_2]", "[@W_4]"]);
    }

    #[test]
    fn an_unclosed_fence_blanks_nothing() {
        let raws: Vec<_> = extract("```\n[@Z_3]\n").into_iter().map(|f| f.raw).collect();
        assert_eq!(raws, ["[@Z_3]"]);
        // a longer fence line does not close
        assert_eq!(extract("```\n[@Z_3]\n````\n").len(), 1);
    }

    #[test]
    fn lines_and_sentences() {
        let text = "# T\n\nOne is [@A_1#r-1]. Two is [@A_1, card]\nsecond line. Three [@A_1][@B_2, proposed].\n\nNext para [@C_3].";
        let f = extract(text);
        assert_eq!(f[0].line, 3);
        assert_eq!(f[0].sentence, "One is [@A_1#r-1].");
        assert_eq!(f[1].sentence, "Two is [@A_1, card] second line.");
        assert_eq!(f[2].line, 4);
        assert_eq!(f[3].sentence, "Three [@A_1][@B_2, proposed].");
        assert_eq!(f[4].sentence, "Next para [@C_3].");
        assert_eq!(f[4].line, 6);
    }

    #[test]
    fn candidate_runs_to_bracket_or_line_end() {
        let f = extract("x [@A_1 broken.\ny [@B_2]");
        assert_eq!(f[0].raw, "[@A_1 broken.");
        assert!(f[0].parsed.is_none());
        assert_eq!(f[1].raw, "[@B_2]");
        assert_eq!(locate("[@a [@b]").len(), 1);
    }

    #[test]
    fn cited_records_names_the_records_outside_code() {
        let text =
            "a [@A_1#gvalue-1, unverified] and [@A_1#gvalue-2] b [@B_2, PDF p. 3] c `[@A_1#gvalue-3]` [@A_1#bad one]\n";
        let cited: Vec<String> = cited_records(text).into_iter().collect();
        assert_eq!(cited, ["A_1#gvalue-1", "A_1#gvalue-2"]);
    }

    #[test]
    fn page_markers() {
        let lite = "<!-- page 1 -->\nA\n<!-- page 2 -->\n\nB line\nmore\n\n<!-- page 5 -->\n";
        assert_eq!(page_text(lite, 1).as_deref(), Some("A"));
        assert_eq!(page_text(lite, 2).as_deref(), Some("B line\nmore"));
        assert_eq!(page_text(lite, 5).as_deref(), Some(""));
        assert_eq!(page_text(lite, 3), None);
        assert_eq!(marker_pages(lite), vec![1, 2, 5]);
        assert_eq!(marker_page("<!-- page 7 --> "), None);
    }
}
