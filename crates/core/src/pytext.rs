//! Text helpers with the exact semantics of the Python `str` methods the base's Python tools used
//! (`strip`, `splitlines`, universal newlines), so that parsers ported from them keep their results
//! on odd input (a form feed, U+2028, a lone CR).

use std::sync::OnceLock;

use regex::Regex;

/// `str.isspace` / the regex `\s` of Python: Unicode White_Space plus the separators U+001C to U+001F.
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// Python's regex `\s` (a `str` pattern) as a Rust regex class: [`is_space`].
pub const RE_SPACE: &str = r"[\s\x1C-\x1F]";
/// Python's regex `\w` (a `str` pattern: `str.isalnum()` or `_`) as a Rust regex class: the
/// letters, the numbers (`Nd`, `Nl`, `No`: `²` is a word character) and `_`.
pub const RE_WORD: &str = r"[\p{L}\p{N}_]";

/// A character of Python's regex `\w` ([`RE_WORD`]).
pub fn is_word(c: char) -> bool {
    static WORD: OnceLock<Regex> = OnceLock::new();
    c == '_'
        || c.is_ascii_alphanumeric()
        || WORD.get_or_init(|| Regex::new(r"^[\p{L}\p{N}]$").expect("word class")).is_match(c.encode_utf8(&mut [0; 4]))
}

/// A Python regex written with `\s` and `\w` (outside character classes) as a Rust regex with the
/// classes Python gives them ([`RE_SPACE`], [`RE_WORD`]); `\S`, `\W` and `\b` are not used by the
/// ported patterns and are refused.
pub fn py_regex(pattern: &str) -> Regex {
    let mut out = String::with_capacity(pattern.len() + 32);
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push_str(RE_SPACE),
            Some('w') => out.push_str(RE_WORD),
            Some(e @ ('S' | 'W' | 'b' | 'B')) => panic!("py_regex: \\{e} is not supported"),
            Some(e) => {
                out.push('\\');
                out.push(e);
            }
            None => out.push('\\'),
        }
    }
    Regex::new(&out).unwrap_or_else(|e| panic!("py_regex {pattern}: {e}"))
}

/// The value of a decimal digit as Python's `int()` reads it: `0`-`9` and every other Unicode
/// decimal digit (`Nd`, what the regex `\d` matches: `١`, `９`, `𝟗`). Unicode assigns them in
/// runs of ten from 0 to 9, so a digit's value is its distance from the first digit of its run.
pub fn digit_value(c: char) -> Option<u32> {
    if c.is_ascii_digit() {
        return Some(c as u32 - '0' as u32);
    }
    static ND: OnceLock<Regex> = OnceLock::new();
    let nd = ND.get_or_init(|| Regex::new(r"^\p{Nd}$").expect("Nd class"));
    let is_nd = |c: char| nd.is_match(c.encode_utf8(&mut [0; 4]));
    if !is_nd(c) {
        return None;
    }
    let mut first = c as u32;
    while let Some(prev) = first.checked_sub(1).and_then(char::from_u32) {
        if !is_nd(prev) {
            break;
        }
        first -= 1;
    }
    Some((c as u32 - first) % 10)
}

/// `int(s)` of a run of decimal digits (the text a `\d+` matched); None for anything else. A value
/// past `u64` saturates (no page or reference number comes near it).
pub fn int_of_digits(s: &str) -> Option<u64> {
    if s.is_empty() {
        return None;
    }
    s.chars().try_fold(0u64, |n, c| digit_value(c).map(|d| n.saturating_mul(10).saturating_add(u64::from(d))))
}

/// `str.strip()`
pub fn strip(s: &str) -> &str {
    s.trim_matches(is_space)
}

/// `str.lstrip()`
pub fn lstrip(s: &str) -> &str {
    s.trim_start_matches(is_space)
}

/// `str.rstrip()`
pub fn rstrip(s: &str) -> &str {
    s.trim_end_matches(is_space)
}

/// `str.splitlines()`: line breaks are `\n`, `\r\n`, `\r`, `\v`, `\f`, U+001C..U+001E, U+0085,
/// U+2028 and U+2029; no empty last line.
pub fn splitlines(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if matches!(
            c,
            '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        ) {
            out.push(&s[start..i]);
            start = i + c.len_utf8();
            if c == '\r' {
                if let Some(&(_, '\n')) = chars.peek() {
                    chars.next();
                    start += 1;
                }
            }
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// What `Path.read_text()` does to the line breaks: `\r\n` and a lone `\r` become `\n`.
pub fn universal_newlines(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

/// The first `n` characters of `s` (Python `s[:n]`).
pub fn head(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// `str.split()`: the words of `s`, split on runs of white space ([`is_space`]).
pub fn split(s: &str) -> impl Iterator<Item = &str> {
    s.split(is_space).filter(|w| !w.is_empty())
}

/// `re.sub(r"\s+", " ", s)`: every run of white space ([`is_space`]) becomes one space.
pub fn collapse_space(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_space = false;
    for c in s.chars() {
        if is_space(c) {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    out
}

/// `str.casefold()`: the lowercase form, with the full case foldings that differ from it for the
/// letters a name or a title may hold (`ß` and `ẞ` → `ss`, final `ς` → `σ`, the Greek symbol
/// variants, `µ`, the long `ſ`, the Latin ligatures `ﬀ`–`ﬆ`, `ŉ`). The rarer foldings of
/// Unicode's CaseFolding.txt (Armenian and Greek ligatures, Cherokee) are not covered.
pub fn casefold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{df}' | '\u{1e9e}' => out.push_str("ss"),
            '\u{3c2}' => out.push('\u{3c3}'),
            '\u{345}' | '\u{1fbe}' => out.push('\u{3b9}'),
            '\u{3d0}' => out.push('\u{3b2}'),
            '\u{3d1}' => out.push('\u{3b8}'),
            '\u{3d5}' => out.push('\u{3c6}'),
            '\u{3d6}' => out.push('\u{3c0}'),
            '\u{3f0}' => out.push('\u{3ba}'),
            '\u{3f1}' => out.push('\u{3c1}'),
            '\u{3f5}' => out.push('\u{3b5}'),
            '\u{b5}' => out.push('\u{3bc}'),
            '\u{17f}' => out.push('s'),
            '\u{1e9b}' => out.push('\u{1e61}'),
            '\u{149}' => out.push_str("\u{2bc}n"),
            '\u{fb00}' => out.push_str("ff"),
            '\u{fb01}' => out.push_str("fi"),
            '\u{fb02}' => out.push_str("fl"),
            '\u{fb03}' => out.push_str("ffi"),
            '\u{fb04}' => out.push_str("ffl"),
            '\u{fb05}' | '\u{fb06}' => out.push_str("st"),
            c => out.extend(c.to_lowercase()),
        }
    }
    out
}

/// Python's `repr(float)`: the shortest text that reads back as `f`, in fixed notation for
/// exponents -4 to 15 (`19000000000.0`, `0.0001`) and scientific notation otherwise (`1e+16`,
/// `1.5e-05`); `inf`, `-inf` and `nan` for the others.
pub fn float_repr(f: f64) -> String {
    if f.is_nan() {
        return "nan".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "inf" } else { "-inf" }.into();
    }
    // Rust's `{:e}` is the shortest round-trip form too; only the layout differs.
    let sci = format!("{:e}", f.abs());
    let (mant, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let sign = if f.is_sign_negative() { "-" } else { "" };
    if (-4..16).contains(&exp) {
        if exp >= 0 {
            let e = exp as usize;
            if digits.len() <= e + 1 {
                format!("{sign}{digits}{}.0", "0".repeat(e + 1 - digits.len()))
            } else {
                format!("{sign}{}.{}", &digits[..e + 1], &digits[e + 1..])
            }
        } else {
            format!("{sign}0.{}{digits}", "0".repeat((-exp - 1) as usize))
        }
    } else {
        let m = if digits.len() > 1 { format!("{}.{}", &digits[..1], &digits[1..]) } else { digits };
        format!("{sign}{m}e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs())
    }
}

/// `json.dumps(s, ensure_ascii=False)`: `s` in double quotes, with `"`, `\`, the short escapes
/// (`\n`, `\r`, `\t`, `\b`, `\f`) and `\u00XX` for the other control characters below U+0020.
pub fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Not `str.isprintable()`: the control, format, separator (but the space) and private-use
/// characters (unassigned code points are not known here).
fn unprintable(c: char) -> bool {
    c.is_control()
        || (c != ' ' && c.is_whitespace())
        || matches!(c,
            '\u{ad}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{6dd}' | '\u{70f}' | '\u{180e}'
            | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206f}'
            | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..='\u{10ffff}')
}

/// Python's `repr(str)`: single quotes, or double quotes when the text holds a `'` and no `"`;
/// backslash escapes for the quote, `\`, `\t`, `\n`, `\r` and the unprintable characters.
pub fn repr_str(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(quote);
    for c in s.chars() {
        match c {
            c if c == quote || c == '\\' => {
                out.push('\\');
                out.push(c);
            }
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if unprintable(c) => {
                let n = c as u32;
                out.push_str(&if n <= 0xff {
                    format!("\\x{n:02x}")
                } else if n <= 0xffff {
                    format!("\\u{n:04x}")
                } else {
                    format!("\\U{n:08x}")
                });
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitlines_like_python() {
        assert_eq!(splitlines("a\nb\r\nc\rd\n"), vec!["a", "b", "c", "d"]);
        assert_eq!(splitlines("a\n\nb"), vec!["a", "", "b"]);
        assert_eq!(splitlines("a\u{2028}b\u{c}c"), vec!["a", "b", "c"]);
        assert!(splitlines("").is_empty());
    }

    #[test]
    fn strip_knows_the_separators() {
        assert_eq!(strip("\u{1c} x \u{a0}"), "x");
        assert_eq!(universal_newlines("a\r\nb\rc"), "a\nb\nc");
        assert_eq!(split(" a\u{1f}b  c\u{a0}").collect::<Vec<_>>(), ["a", "b", "c"]);
    }

    /// The values Python 3.13 gives.
    #[test]
    fn casefold_and_collapse_like_python() {
        for (s, want) in [
            ("Straße ẞ", "strasse ss"),
            ("ΣΑΣ ς", "\u{3c3}\u{3b1}\u{3c3} \u{3c3}"),
            ("ﬁﬂ ſ µ", "fifl s \u{3bc}"),
            ("ŉ", "\u{2bc}n"),
            ("İx", "i\u{307}x"),
            ("Ǆ", "\u{1c6}"),
            ("ϐϑϕϖϰϱϵ ẛ", "\u{3b2}\u{3b8}\u{3c6}\u{3c0}\u{3ba}\u{3c1}\u{3b5} \u{1e61}"),
        ] {
            assert_eq!(casefold(s), want, "{s}");
        }
        assert_eq!(collapse_space("a \u{1c}\u{a0}b\n\nc "), "a b c ");
    }

    #[test]
    fn floats_print_like_python() {
        for (f, want) in [
            (1.5, "1.5"),
            (7.0, "7.0"),
            (1.9e10, "19000000000.0"),
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (-0.5, "-0.5"),
            (1e16, "1e+16"),
            (1.5e16, "1.5e+16"),
            (123456789012345680.0, "1.2345678901234568e+17"),
            (1e-4, "0.0001"),
            (1.5e-5, "1.5e-05"),
            (1e-300, "1e-300"),
            (1e15, "1000000000000000.0"),
            (f64::INFINITY, "inf"),
            (f64::NEG_INFINITY, "-inf"),
            (f64::NAN, "nan"),
        ] {
            assert_eq!(float_repr(f), want, "{f}");
        }
    }

    #[test]
    fn json_and_repr_of_text_like_python() {
        assert_eq!(json_str("x\"é\u{1}\t\\/"), "\"x\\\"é\\u0001\\t\\\\/\"");
        assert_eq!(repr_str("a"), "'a'");
        assert_eq!(repr_str("it's"), "\"it's\"");
        assert_eq!(repr_str("'\""), "'\\'\"'");
        assert_eq!(repr_str("a\nb\\\u{7f}\u{a0}é\u{200b}"), "'a\\nb\\\\\\x7f\\xa0é\\u200b'");
    }
}
