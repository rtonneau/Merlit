//! A paper's `corrections.yaml`: its confirmed OCR errors, applied to the rebuilt `.lite.md` texts by
//! `merlit build lite` (the OCR response itself is never touched), and the check of them.
//!
//! The file (optional, next to `card.md`) is a YAML list of entries:
//!
//! ```text
//! - wrong: "Body tcxt of"     # text as the .lite.md has it, found on the page
//!   right: "Body text of"
//!   page: 2                   # PDF page index, as in <!-- page N -->
//!   source: si                # optional: main (default) or si
//! ```
//!
//! `source: si` makes the entry apply to the SI text (`<folder>.si.lite.md`), and its `page` is then a
//! page of the SI PDF; without `source` the entry applies to the main text. Text is plain,
//! 'single-quoted' or "double-quoted"; only this subset of YAML is read. In double quotes a
//! backslash starts an escape (`"\n"` is a line break, `"\t"` a TAB, as in JSON), so write
//! backslashes and LaTeX (`'\alpha'`, `'$x_{\rm aq}$'`) in single quotes, where a quote is doubled
//! (`''`). A literal tab in the text is an error, and `right` may not hold a `<!-- page N -->` line.
//! A `#` after white space starts a comment.
//!
//! Entries apply in file order to the text of page N (its marker to the next), each to the text the
//! entries before it produced. A `wrong` text not found on its page, or found more than once there,
//! is reported and not applied: the rebuild writes nothing for that text and fails, and the check
//! fails. For the ambiguous case, lengthen `wrong` with context until it matches once. An entry
//! marked `source: si` in a paper without an SI text is reported by the check.
//!
//! Ported from `tools/base/build.py` (`parse_corrections`, `apply_corrections`, `applied_in`) and
//! `tools/base/check.py` (the heuristic used when the OCR response is not at hand), with their
//! messages. A double-quoted text holding an unpaired surrogate escape (`"\ud800"`), which Python
//! read and could not write, is a bad escape here.

use std::sync::OnceLock;

use regex::Regex;

use crate::pytext::{int_of_digits, lstrip, py_regex, repr_str, rstrip, splitlines, strip};

/// The file name, in the paper folder.
pub const NAME: &str = "corrections.yaml";
/// The values of `source`.
pub const SOURCES: [&str; 2] = ["main", "si"];
/// The command that rebuilds a paper's texts, as the messages name it.
pub const REBUILD_COMMAND: &str = "merlit build lite";

/// One entry of `corrections.yaml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Correction {
    pub wrong: String,
    pub right: String,
    /// The PDF page index (of the SI PDF when `si`).
    pub page: u64,
    /// `source: si`: the entry applies to the SI text.
    pub si: bool,
    /// The file line the entry starts on.
    pub line: usize,
}

fn page_marker_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^<!-- page (\d+) -->$").expect("marker regex"))
}

/// (parsed value, error) of one `key: value` of the file.
fn scalar(key: &str, value: &str) -> Result<String, String> {
    static DOUBLE: OnceLock<Regex> = OnceLock::new();
    static SINGLE: OnceLock<Regex> = OnceLock::new();
    static COMMENT: OnceLock<Regex> = OnceLock::new();
    if value.starts_with('"') {
        let double = DOUBLE.get_or_init(|| py_regex(r#"^"((?:[^"\\]|\\.)*)"\s*(?:#.*)?$"#));
        let m = double
            .captures(value)
            .ok_or_else(|| format!("{key}: unterminated or trailing text after the double-quoted string"))?;
        if m[1].contains('\t') {
            return Err(format!("{key}: literal tab character in the text (write \\t inside double quotes)"));
        }
        return serde_json::from_str::<String>(&format!("\"{}\"", &m[1]))
            .map_err(|_| format!("{key}: bad escape in the double-quoted string (use \\\\, \\\", \\n, \\t, \\uXXXX)"));
    }
    if value.starts_with('\'') {
        let single = SINGLE.get_or_init(|| py_regex(r"^'((?:[^']|'')*)'\s*(?:#.*)?$"));
        let m = single
            .captures(value)
            .ok_or_else(|| format!("{key}: unterminated or trailing text after the single-quoted string"))?;
        if m[1].contains('\t') {
            return Err(format!("{key}: literal tab character in the text (write \\t inside double quotes)"));
        }
        return Ok(m[1].replace("''", "'"));
    }
    let comment = COMMENT.get_or_init(|| py_regex(r"\s+#.*$"));
    let value = strip(&comment.replace_all(value, "")).to_string();
    match value.chars().next() {
        None => Err(format!("{key}: empty value (write \"\" for an empty text)")),
        Some(c) if "|>[{&*!%@`#".contains(c) => Err(format!("{key}: unsupported YAML syntax; quote the text")),
        Some(_) => Ok(value),
    }
}

#[derive(Default)]
struct Entry {
    line: usize,
    wrong: Option<String>,
    right: Option<String>,
    page: Option<u64>,
    source: Option<String>,
}

impl Entry {
    fn has(&self, key: &str) -> bool {
        match key {
            "wrong" => self.wrong.is_some(),
            "right" => self.right.is_some(),
            "page" => self.page.is_some(),
            _ => self.source.is_some(),
        }
    }
}

/// The entries of a `corrections.yaml` text and its errors (`line N: ...`, `entry of line N: ...`).
/// An entry missing a key is reported and left out; with no error, every entry is complete.
pub fn parse(text: &str) -> (Vec<Correction>, Vec<String>) {
    static LINE: OnceLock<Regex> = OnceLock::new();
    let line_re = LINE.get_or_init(|| py_regex(r"^\s*(-\s+)?([A-Za-z_]\w*)\s*:\s*(.*)$"));
    let mut entries: Vec<Entry> = Vec::new();
    let mut errors = Vec::new();
    for (number, raw) in splitlines(text).into_iter().enumerate().map(|(i, l)| (i + 1, l)) {
        let line = rstrip(raw);
        if strip(line).is_empty() || lstrip(line).starts_with('#') || strip(line) == "[]" {
            continue;
        }
        let Some(m) = line_re.captures(line) else {
            let got: String = strip(line).chars().take(40).collect();
            errors.push(format!("line {number}: expected '- wrong: ...' or '<key>: <value>', got '{got}'"));
            continue;
        };
        let (key, value) = (m.get(2).map_or("", |g| g.as_str()), m.get(3).map_or("", |g| g.as_str()));
        if m.get(1).is_some() {
            entries.push(Entry { line: number, ..Entry::default() });
        }
        let Some(current) = entries.last_mut() else {
            errors.push(format!("line {number}: '{key}' outside a '- ' entry"));
            continue;
        };
        if !["wrong", "right", "page", "source"].contains(&key) {
            errors.push(format!("line {number}: unknown key '{key}' (want wrong, right, page, source)"));
            continue;
        }
        if current.has(key) {
            errors.push(format!("line {number}: '{key}' given twice in the entry of line {}", current.line));
            continue;
        }
        match scalar(key, value) {
            Err(e) => errors.push(format!("line {number}: {e}")),
            Ok(parsed) => match key {
                // re.fullmatch(r"\d+", parsed) and int(parsed) >= 1: any Unicode decimal digits
                "page" => match int_of_digits(&parsed).filter(|p| *p >= 1) {
                    Some(p) => current.page = Some(p),
                    None => errors.push(format!("line {number}: page must be a PDF page index, an integer >= 1")),
                },
                "source" if !SOURCES.contains(&parsed.as_str()) => {
                    errors.push(format!("line {number}: source must be one of {}", SOURCES.join(", ")));
                }
                "source" => current.source = Some(parsed),
                "wrong" => current.wrong = Some(parsed),
                _ => current.right = Some(parsed),
            },
        }
    }
    let mut out = Vec::new();
    for e in entries {
        let missing: Vec<&str> = ["wrong", "right", "page"].into_iter().filter(|k| !e.has(k)).collect();
        if !missing.is_empty() {
            errors.push(format!("entry of line {}: missing {}", e.line, missing.join(", ")));
            continue;
        }
        let (wrong, right) = (e.wrong.unwrap_or_default(), e.right.unwrap_or_default());
        if wrong.is_empty() {
            errors.push(format!("entry of line {}: wrong is empty", e.line));
        } else if wrong == right {
            errors.push(format!("entry of line {}: wrong and right are the same", e.line));
        } else if page_marker_re().is_match(&right) {
            errors.push(format!(
                "entry of line {}: right holds a '<!-- page N -->' line (page markers are generated)",
                e.line
            ));
        }
        out.push(Correction {
            wrong,
            right,
            page: e.page.unwrap_or(0),
            si: e.source.as_deref() == Some("si"),
            line: e.line,
        });
    }
    (out, errors)
}

/// The corrections that apply to the main text (`si` false) or to the SI text (`si` true).
pub fn of_source(corrections: &[Correction], si: bool) -> Vec<Correction> {
    corrections.iter().filter(|c| c.si == si).cloned().collect()
}

/// (start, end) of the text of PDF page `page` in a text with page markers (marker line excluded),
/// or None without that marker.
pub fn page_span(text: &str, page: u64) -> Option<(usize, usize)> {
    let marks: Vec<regex::Captures> = page_marker_re().captures_iter(text).collect();
    marks.iter().enumerate().find(|(_, m)| int_of_digits(&m[1]) == Some(page)).map(|(i, m)| {
        let end = marks.get(i + 1).map_or(text.len(), |next| next.get(0).map_or(text.len(), |g| g.start()));
        (m.get(0).map_or(0, |g| g.end()), end)
    })
}

/// How many times `wrong` occurs in `body`, overlapping occurrences included.
fn occurrences(body: &str, wrong: &str) -> usize {
    if wrong.is_empty() {
        return body.chars().count() + 1;
    }
    let (mut count, mut from) = (0, 0);
    while let Some(p) = body[from..].find(wrong) {
        count += 1;
        from += p + body[from + p..].chars().next().map_or(1, char::len_utf8);
    }
    count
}

/// `repr()` of a wrong text, cut to 57 characters and `...` past 60.
fn shown(wrong: &str) -> String {
    if wrong.chars().count() <= 60 {
        repr_str(wrong)
    } else {
        repr_str(&format!("{}...", wrong.chars().take(57).collect::<String>()))
    }
}

/// Apply corrections in order to a text with page markers.
///
/// Returns (states, problems): `states[0]` is the text, `states[k]` the text after k corrections
/// applied, and the last state the result. A correction whose wrong text is absent from its page,
/// or present more than once, is not applied and gives a problem; the others still apply.
pub fn apply(text: &str, corrections: &[Correction]) -> (Vec<String>, Vec<String>) {
    let mut text = text.to_string();
    let mut states = vec![text.clone()];
    let mut problems = Vec::new();
    for c in corrections {
        let label = format!("corrections.yaml line {} ({}page {})", c.line, if c.si { "SI " } else { "" }, c.page);
        let Some((start, end)) = page_span(&text, c.page) else {
            problems.push(format!(
                "{label}: page {} has no text in the .lite.md; wrong text {} not applied",
                c.page,
                shown(&c.wrong)
            ));
            continue;
        };
        let body = &text[start..end];
        match occurrences(body, &c.wrong) {
            0 => problems.push(format!("{label}: wrong text {} not found on the page", shown(&c.wrong))),
            1 => {
                text = format!("{}{}{}", &text[..start], body.replace(&c.wrong, &c.right), &text[end..]);
                states.push(text.clone());
            }
            count => problems.push(format!(
                "{label}: wrong text {} found {count} times on the page (ambiguous); lengthen it with context so it matches once",
                shown(&c.wrong)
            )),
        }
    }
    (states, problems)
}

/// The corrections that look already applied to `old` (a `.lite.md` text).
///
/// One decision per entry, from its own page of `old`: pending when its wrong text is still there
/// and its right text is not, applied otherwise. It is a guess: the rebuild verifies it by
/// rebuilding, so a wrong guess only makes the paper report `differs`, never a hand edit accepted.
pub fn applied_in(old: &str, corrections: &[Correction]) -> Vec<Correction> {
    corrections
        .iter()
        .filter(|c| {
            let body = page_span(old, c.page).map_or(old, |(s, e)| &old[s..e]); // no markers: all of it
            !(body.contains(&c.wrong) && !(!c.right.is_empty() && body.contains(&c.right)))
        })
        .cloned()
        .collect()
}

/// A finding of [`unchecked_errors`]: its message, and whether it is only a correction to re-apply
/// with the rebuild (`stale`) rather than one a human has to look at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub message: String,
    pub stale: bool,
}

/// The check of a text's corrections when its OCR response is not at hand (it is not tracked): a
/// heuristic on the committed text, which cannot see ambiguity, and cannot tell "unmatched" from
/// "applied" when a later entry of the same page rewrites this one's right text (a chain).
///
/// `path` is the `corrections.yaml` path as shown, `lite_name` the text's file name, `folder` the
/// paper folder (named in the command to run).
pub fn unchecked_errors(
    text: &str,
    corrections: &[Correction],
    path: &str,
    lite_name: &str,
    folder: &str,
    si: bool,
) -> Vec<Finding> {
    let mut found = Vec::new();
    let place = if si { "SI page" } else { "page" };
    for (i, c) in corrections.iter().enumerate() {
        let label = format!("{path}: line {} ({place} {})", c.line, c.page);
        let Some((start, end)) = page_span(text, c.page) else {
            found.push(Finding {
                message: format!("{label}: page {} has no text in the {lite_name}", c.page),
                stale: false,
            });
            continue;
        };
        let body = &text[start..end];
        let chained = corrections[i + 1..]
            .iter()
            .any(|d| d.page == c.page && (d.wrong.contains(&c.right) || c.right.contains(&d.wrong)));
        let pending = body.contains(&c.wrong) && !c.right.contains(&c.wrong);
        if pending || (!body.contains(&c.right) && !chained) {
            let stale = body.contains(&c.wrong);
            let state = if stale { "not applied" } else { "unmatched: neither wrong nor right text found" };
            found.push(Finding {
                message: format!("{label}: correction {state}; run `{REBUILD_COMMAND} {folder}`"),
                stale,
            });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    //! tests/test_corrections.py: the file format, applying, quoting and `source: si` (the Python
    //! tests are gone with build.py's corrections code; the check-facing ones are in
    //! crates/merlit/tests/check.rs and build_lite.rs).
    use super::*;

    fn c(wrong: &str, right: &str, page: u64, line: usize) -> Correction {
        Correction { wrong: wrong.into(), right: right.into(), page, si: false, line }
    }

    const YAML: &str = "- wrong: \"Body tcxt of\"\n  right: \"Body text of\"\n  page: 2\n";
    const SI_ENTRY: &str =
        "- wrong: \"Supplementary tcxt of\"\n  right: \"Supplementary text of\"\n  page: 2\n  source: si\n";

    // test_parse_accepts_plain_single_and_double_quoted_text
    #[test]
    fn parse_accepts_plain_single_and_double_quoted_text() {
        let text = "# a comment\n\
                    - wrong: \"line one\\nline two\"   # trailing comment\n  right: 'it''s fixed'\n  page: 3\n\n\
                    - wrong: plain text # not part of it\n  right: \"\"\n  page: 12\n";
        let (entries, errors) = parse(text);
        assert!(errors.is_empty(), "{errors:?}");
        let got: Vec<(&str, &str, u64)> =
            entries.iter().map(|e| (e.wrong.as_str(), e.right.as_str(), e.page)).collect();
        assert_eq!(got, [("line one\nline two", "it's fixed", 3), ("plain text", "", 12)]);
    }

    // test_parse_reports_bad_entries
    #[test]
    fn parse_reports_bad_entries() {
        for (text, fragment) in [
            ("- wrong: \"a\"\n  page: 1\n", "missing right"),
            ("- wrong: \"a\"\n  right: \"b\"\n  page: 0\n", "page must be"),
            ("- wrong: \"a\"\n  right: \"b\"\n  page: two\n", "page must be"),
            ("- wrong: \"a\"\n  right: \"a\"\n  page: 1\n", "the same"),
            ("- wrong: \"\"\n  right: \"a\"\n  page: 1\n", "wrong is empty"),
            ("- wrong: \"a\"\n  right: \"b\"\n  page: 1\n  why: \"x\"\n", "unknown key 'why'"),
            ("- wrong: \"a\\qb\"\n  right: \"b\"\n  page: 1\n", "bad escape"),
            ("- wrong: \"a\" extra\n  right: \"b\"\n  page: 1\n", "trailing text"),
            ("- wrong: |\n  right: \"b\"\n  page: 1\n", "unsupported YAML"),
            ("  wrong: \"a\"\n", "outside a '- ' entry"),
            ("- wrong: \"a\"\n  wrong: \"b\"\n  right: \"c\"\n  page: 1\n", "given twice"),
            ("not yaml at all\n", "expected"),
        ] {
            let errors = parse(text).1;
            assert!(errors.iter().any(|e| e.contains(fragment)), "{text:?}: {errors:?}");
        }
    }

    /// The exact messages build.py gave (Python 3.14).
    #[test]
    fn parse_messages_are_build_pys() {
        let text = "- wrong: \"a\"\n  page: x\n  page: 2\n  why: 1\nnot yaml at all, really, it is a much longer line\n\
                    - wrong: 'it\tb'\n  right: \"b\"\n  page: ٣\n  source: appendix\n- wrong: \"x\"\n  right: \"y\\n<!-- page 3 -->\"\n  page: 1\n";
        let (entries, errors) = parse(text);
        assert_eq!(
            errors,
            [
                "line 2: page must be a PDF page index, an integer >= 1",
                "line 4: unknown key 'why' (want wrong, right, page, source)",
                "line 5: expected '- wrong: ...' or '<key>: <value>', got 'not yaml at all, really, it is a much lo'",
                "line 6: wrong: literal tab character in the text (write \\t inside double quotes)",
                "line 9: source must be one of main, si",
                "entry of line 1: missing right",
                "entry of line 6: missing wrong",
                "entry of line 10: right holds a '<!-- page N -->' line (page markers are generated)",
            ]
        );
        assert_eq!(entries.len(), 1);
        assert_eq!(parse("- wrong: \"a\"\n  right: b\n  page: '٣'\n").0[0].page, 3);
        // any Unicode digit, as int()
    }

    // test_an_empty_list_is_no_correction
    #[test]
    fn an_empty_list_is_no_correction() {
        assert_eq!(parse("# nothing yet\n[]\n"), (vec![], vec![]));
    }

    // test_applies_on_its_page_only
    #[test]
    fn applies_on_its_page_only() {
        let text = "<!-- page 1 -->\n\nfoo bar\n\n<!-- page 2 -->\n\nfoo baz\n";
        let (states, problems) = apply(text, &[c("foo", "qux", 2, 1)]);
        assert!(problems.is_empty());
        assert_eq!(states.last().unwrap(), "<!-- page 1 -->\n\nfoo bar\n\n<!-- page 2 -->\n\nqux baz\n");
        assert_eq!(states[0], text);
        assert_eq!(states.len(), 2);
    }

    // test_unmatched_correction_is_reported_and_skipped
    #[test]
    fn unmatched_correction_is_reported_and_skipped() {
        let text = "<!-- page 1 -->\n\nfoo\n\n<!-- page 2 -->\n\nbar\n";
        let (states, problems) = apply(text, &[c("foo", "x", 2, 4), c("bar", "y", 9, 8)]);
        assert_eq!(states, [text]);
        assert_eq!(problems[0], "corrections.yaml line 4 (page 2): wrong text 'foo' not found on the page");
        assert_eq!(
            problems[1],
            "corrections.yaml line 8 (page 9): page 9 has no text in the .lite.md; wrong text 'bar' not applied"
        );
    }

    // test_ambiguous_correction_is_reported_and_not_applied
    #[test]
    fn ambiguous_correction_is_reported_and_not_applied() {
        let text = "<!-- page 1 -->\n\nab ab\n";
        let (states, problems) = apply(text, &[c("ab", "c", 1, 1)]);
        assert_eq!(states, [text]);
        assert_eq!(
            problems,
            ["corrections.yaml line 1 (page 1): wrong text 'ab' found 2 times on the page (ambiguous); lengthen it with context so it matches once"]
        );
        // context makes it unique
        let (states, problems) = apply(text, &[c("ab a", "c a", 1, 1)]);
        assert!(problems.is_empty());
        assert_eq!(states.last().unwrap(), "<!-- page 1 -->\n\nc ab\n");
    }

    // test_overlapping_matches_count_as_ambiguous
    #[test]
    fn overlapping_matches_count_as_ambiguous() {
        let (_, problems) = apply("<!-- page 1 -->\n\naaa\n", &[c("aa", "b", 1, 1)]);
        assert!(problems[0].contains("found 2 times"));
    }

    // test_corrections_apply_in_file_order
    #[test]
    fn corrections_apply_in_file_order() {
        let (states, problems) = apply("<!-- page 1 -->\n\none\n", &[c("one", "two", 1, 1), c("two", "three", 1, 4)]);
        assert!(problems.is_empty() && states.last().unwrap().ends_with("three\n") && states.len() == 3);
    }

    #[test]
    fn long_and_odd_wrong_texts_show_as_python_reprs() {
        let long = "x".repeat(61);
        let (_, problems) = apply("<!-- page 1 -->\n\ny\n", &[c(&long, "z", 1, 1), c("it's\t\\", "z", 1, 2)]);
        assert_eq!(
            problems[0],
            format!("corrections.yaml line 1 (page 1): wrong text '{}...' not found on the page", "x".repeat(57))
        );
        assert_eq!(problems[1], "corrections.yaml line 2 (page 1): wrong text \"it's\\t\\\\\" not found on the page");
    }

    // test_single_quotes_keep_backslashes_double_quotes_do_not
    #[test]
    fn single_quotes_keep_backslashes_double_quotes_do_not() {
        let (entries, errors) = parse("- wrong: '\\alpha'\n  right: \"\\t\"\n  page: 1\n");
        assert!(errors.is_empty());
        assert_eq!(entries[0].wrong, "\\alpha");
        assert_eq!(entries[0].right, "\t");
    }

    // test_a_literal_tab_has_its_own_error
    #[test]
    fn a_literal_tab_has_its_own_error() {
        for quote in ['"', '\''] {
            let text = format!("- wrong: {quote}a\tb{quote}\n  right: {quote}c{quote}\n  page: 1\n");
            assert!(parse(&text).1[0].contains("literal tab"), "{quote}");
        }
    }

    // test_right_may_not_contain_a_page_marker
    #[test]
    fn right_may_not_contain_a_page_marker() {
        let errors = parse("- wrong: \"a\"\n  right: \"x\\n<!-- page 3 -->\\ny\"\n  page: 1\n").1;
        assert!(errors.len() == 1 && errors[0].contains("page marker"));
        // a comment that only looks similar is fine
        assert!(parse("- wrong: \"a\"\n  right: \"<!-- page 3 --> b\"\n  page: 1\n").1.is_empty());
    }

    // test_source_defaults_to_main_and_accepts_si
    #[test]
    fn source_defaults_to_main_and_accepts_si() {
        let (entries, errors) = parse(&format!("{YAML}{SI_ENTRY}"));
        assert!(errors.is_empty());
        assert_eq!(entries.iter().map(|e| e.si).collect::<Vec<_>>(), [false, true]);
        assert_eq!(of_source(&entries, false), entries[..1]);
        assert_eq!(of_source(&entries, true), entries[1..]);
        assert!(parse("- wrong: \"a\"\n  right: \"b\"\n  page: 1\n  source: main\n").1.is_empty());
        let errors = parse("- wrong: \"a\"\n  right: \"b\"\n  page: 1\n  source: appendix\n").1;
        assert!(errors.iter().any(|e| e.contains("source must be one of main, si")));
    }

    #[test]
    fn applied_in_guesses_from_each_entrys_page() {
        let old = "<!-- page 1 -->\n\naa\n\n<!-- page 2 -->\n\nBB cc\n";
        let entries = [c("aa", "AA", 1, 1), c("bb", "BB", 2, 4), c("cc", "", 2, 7), c("dd", "DD", 3, 10)];
        // aa pending; bb gone (applied); cc there, right empty (pending); no page 3: all the text, dd absent (applied)
        assert_eq!(applied_in(old, &entries).iter().map(|e| e.line).collect::<Vec<_>>(), [4, 10]);
    }

    #[test]
    fn the_unchecked_heuristic_has_check_pys_messages() {
        let text = "<!-- page 1 -->\n\n# T\n\n<!-- page 2 -->\n\ntwo\n";
        let chain = [c("one", "two", 2, 1), c("two", "three", 2, 4)];
        let found = unchecked_errors(text, &chain, "p/corrections.yaml", "X.lite.md", "X", false);
        assert_eq!(
            found,
            [Finding {
                message: "p/corrections.yaml: line 4 (page 2): correction not applied; run `merlit build lite X`"
                    .into(),
                stale: true
            }]
        );
        let found = unchecked_errors(text, &[c("zzz", "yyy", 2, 1), c("a", "b", 7, 4)], "p", "X.si.lite.md", "X", true);
        assert_eq!(
            found,
            [
                Finding { message: "p: line 1 (SI page 2): correction unmatched: neither wrong nor right text found; run `merlit build lite X`".into(), stale: false },
                Finding { message: "p: line 4 (SI page 7): page 7 has no text in the X.si.lite.md".into(), stale: false },
            ]
        );
    }
}
