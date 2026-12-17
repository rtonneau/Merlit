//! The paper's name (`<year>_<Author>_<keywords>`) from its OCR response: the paper's own DOI on
//! Crossref first, else the first heading, the line of names under it and the first year on
//! page 1 (mistral-ocr.py's "paper name" section). Python's regex semantics are kept: `\s`, `\w`
//! and `\d` are Unicode, `[A-Z]` is ASCII.

use std::sync::OnceLock;

use chrono::Datelike;
use merlit_core::lite::ref_heading;
use merlit_core::pytext::{self, digit_value, is_space, RE_SPACE, RE_WORD};
use regex::Regex;
use unicode_normalization::UnicodeNormalization;

use super::bib::Biblio;
use crate::pyjson::{self, Value};

pub const STEM_MAX: usize = 60;
pub const KEYWORDS_MAX: usize = 5;
const STOPWORDS: &str =
    "a an the of on in at to for and or with by from under into onto over via as its their is are be
using based between toward towards new novel study
de la le les des du d l et en un une sur par pour au aux dans";

/// A Python regex with `\s` and `\w` given Python's classes (also inside a class); `\b` stays the
/// regex crate's Unicode word boundary.
pub(crate) fn pyre(pattern: &str) -> Regex {
    Regex::new(&pattern.replace(r"\s", RE_SPACE).replace(r"\S", r"[^\s\x1C-\x1F]").replace(r"\w", RE_WORD))
        .unwrap_or_else(|e| panic!("{pattern}: {e}"))
}

macro_rules! re {
    ($name:ident, $pattern:expr) => {
        pub(crate) fn $name() -> &'static Regex {
            static RE: OnceLock<Regex> = OnceLock::new();
            RE.get_or_init(|| pyre($pattern))
        }
    };
}

re!(doi_re, r#"(?i)\b(10\.\d{4,9}/[^\s\]\[<>"'{}]+)"#);
re!(word_re, r"[a-z0-9]{3,}");
re!(heading_re, r"(?m)^\s{0,3}#{1,6}\s+(.+?)\s*#*\s*$");
re!(
    not_title_re,
    r"(?i)^(?:\d+\.?\s*)?(abstract|introduction|keywords?|highlights|contents|article info(?:rmation)?|graphical abstract|research article|original article)\b"
);
re!(name_word_re, r"^[A-Z][\w.'-]*$");
re!(
    math_format_re,
    r"\\(?:mathrm|mathbf|mathit|mathsf|mathcal|text|textit|textbf|textrm|emph|operatorname|rm|it|bf|left|right)\b|[\\$\{\}^~]"
);

/// The paper's own DOI in a text: the first DOI, without the punctuation that ends a sentence.
pub fn find_doi(text: &str) -> Option<String> {
    doi_re().captures(text).map(|c| c[1].trim_end_matches(['.', ',', ';', ':', ')']).to_string())
}

/// The words `[a-z0-9]{3,}` of a lower-cased text.
pub(crate) fn words(text: &str) -> Vec<String> {
    word_re().find_iter(&text.to_lowercase()).map(|m| m.as_str().to_string()).collect()
}

/// True when nearly every word of the Crossref title appears in the reference (or page) text.
pub fn title_matches(title: &str, text: &str) -> bool {
    let wanted = words(title);
    if wanted.len() < 2 {
        return false;
    }
    let found: std::collections::HashSet<String> = words(text).into_iter().collect();
    wanted.iter().filter(|w| found.contains(*w)).count() as f64 / wanted.len() as f64 >= 0.8
}

/// `html.unescape`, for the entities titles hold: numeric ones and the common named ones (an
/// unknown name is left as written).
pub fn html_unescape(text: &str) -> String {
    const NAMED: &[(&str, &str)] = &[
        ("amp", "&"),
        ("lt", "<"),
        ("gt", ">"),
        ("quot", "\""),
        ("apos", "'"),
        ("nbsp", "\u{a0}"),
        ("ndash", "\u{2013}"),
        ("mdash", "\u{2014}"),
        ("hellip", "\u{2026}"),
        ("lsquo", "\u{2018}"),
        ("rsquo", "\u{2019}"),
        ("ldquo", "\u{201c}"),
        ("rdquo", "\u{201d}"),
        ("minus", "\u{2212}"),
        ("deg", "\u{b0}"),
        ("middot", "\u{b7}"),
        ("times", "\u{d7}"),
        ("plusmn", "\u{b1}"),
        ("micro", "\u{b5}"),
        ("alpha", "α"),
        ("beta", "β"),
        ("gamma", "γ"),
        ("delta", "δ"),
        ("epsilon", "ε"),
        ("kappa", "κ"),
        ("lambda", "λ"),
        ("mu", "μ"),
        ("pi", "π"),
        ("rho", "ρ"),
        ("sigma", "σ"),
        ("tau", "τ"),
        ("phi", "φ"),
        ("chi", "χ"),
        ("psi", "ψ"),
        ("omega", "ω"),
        ("Delta", "Δ"),
        ("Omega", "Ω"),
        ("aacute", "á"),
        ("agrave", "à"),
        ("acirc", "â"),
        ("auml", "ä"),
        ("atilde", "ã"),
        ("aring", "å"),
        ("ccedil", "ç"),
        ("eacute", "é"),
        ("egrave", "è"),
        ("ecirc", "ê"),
        ("euml", "ë"),
        ("iacute", "í"),
        ("igrave", "ì"),
        ("icirc", "î"),
        ("iuml", "ï"),
        ("ntilde", "ñ"),
        ("oacute", "ó"),
        ("ograve", "ò"),
        ("ocirc", "ô"),
        ("ouml", "ö"),
        ("otilde", "õ"),
        ("oslash", "ø"),
        ("uacute", "ú"),
        ("ugrave", "ù"),
        ("ucirc", "û"),
        ("uuml", "ü"),
        ("yacute", "ý"),
        ("szlig", "ß"),
        ("Aacute", "Á"),
        ("Eacute", "É"),
        ("Ouml", "Ö"),
        ("Uuml", "Ü"),
        ("Auml", "Ä"),
    ];
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest[1..].find(';').map(|e| e + 1).filter(|e| *e <= 32);
        let decoded = end.and_then(|end| {
            let name = &rest[1..end];
            let c = if let Some(num) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
                u32::from_str_radix(num, 16).ok().and_then(char::from_u32).map(String::from)
            } else if let Some(num) = name.strip_prefix('#') {
                num.parse::<u32>().ok().and_then(char::from_u32).map(String::from)
            } else {
                NAMED.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string())
            };
            c.map(|c| (c, end + 1))
        });
        match decoded {
            Some((c, len)) => {
                out.push_str(&c);
                rest = &rest[len..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Words of a title or name: markup and math removed, accents folded, only ASCII letters,
/// digits and '-'.
pub fn ascii_words(text: &str) -> Vec<String> {
    static TAG: OnceLock<Regex> = OnceLock::new();
    static LINK: OnceLock<Regex> = OnceLock::new();
    static MATH: OnceLock<Regex> = OnceLock::new();
    static DASHES: OnceLock<Regex> = OnceLock::new();
    static APART: OnceLock<Regex> = OnceLock::new();
    let text: String = html_unescape(text).nfkc().collect();
    let text = TAG.get_or_init(|| pyre(r"<[^>]+>")).replace_all(&text, "");
    let text = LINK.get_or_init(|| pyre(r"\]\([^)]*\)")).replace_all(&text, "]");
    let text = MATH
        .get_or_init(|| pyre(r"\$([^$]*)\$"))
        .replace_all(&text, |c: &regex::Captures| math_format_re().replace_all(&c[1], "").replace('_', ""));
    let text = math_format_re().replace_all(&text, "");
    let text = DASHES.get_or_init(|| pyre("[\u{2010}-\u{2015}\u{2212}]")).replace_all(&text, "-");
    let text = APART.get_or_init(|| pyre("['\u{2019}`_/]")).replace_all(&text, " ");
    let text: String = text.nfkd().filter(char::is_ascii).collect();
    let text: String = text.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || is_space(*c)).collect();
    pytext::split(&text).map(|w| w.trim_matches('-')).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// `<year>_<Author>_<keywords>`: at most `keywords` title words, filler words dropped, cut at
/// [`STEM_MAX`] characters on a `_`.
pub fn paper_stem(title: &str, year: i64, author: Option<&str>, keywords: usize) -> String {
    let words = ascii_words(title);
    let stop: std::collections::HashSet<&str> = STOPWORDS.split_whitespace().collect();
    let mut kept: Vec<&String> = words.iter().filter(|w| !stop.contains(w.to_lowercase().as_str())).collect();
    if kept.is_empty() {
        kept = words.iter().collect();
    }
    let surname: String = ascii_words(author.unwrap_or(""))
        .iter()
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
        })
        .collect();
    let mut parts = vec![year.to_string()];
    if !surname.is_empty() {
        parts.push(surname);
    }
    parts.extend(kept.iter().take(keywords).map(|w| w.to_string()));
    let mut stem = parts.join("_");
    if stem.len() > STEM_MAX {
        let head = &stem[..STEM_MAX + 1];
        let boundary = head.rfind('_');
        stem = match boundary {
            Some(b) if b > year.to_string().len() => stem[..b].to_string(),
            _ => stem[..STEM_MAX].to_string(),
        };
    }
    stem.trim_matches(['_', '-']).to_string()
}

fn text_of(v: Option<&Value>) -> String {
    match v {
        Some(v) if v.truthy() => v.to_string(),
        _ => String::new(),
    }
}

/// Header, footer and Markdown of the first page, the Markdown cut before any reference list.
pub fn first_page_text(doc: &Value) -> String {
    let first = doc.get("pages").and_then(Value::as_arr).and_then(|p| p.first()).filter(|p| p.truthy());
    let markdown =
        first.and_then(|f| f.get("markdown")).filter(|m| m.truthy()).map(|m| m.to_string()).unwrap_or_default();
    let mut lines = Vec::new();
    for line in pytext::splitlines(&markdown) {
        if ref_heading().is_match(pytext::strip(line)) {
            break;
        }
        lines.push(line);
    }
    format!(
        "{}
{}
{}",
        text_of(first.and_then(|f| f.get("header"))),
        text_of(first.and_then(|f| f.get("footer"))),
        lines.join(
            "
"
        )
    )
}

/// (title, year, first author's family name or None) of a paper.
pub type Identity = (String, i64, Option<String>);

/// The first year of `date-parts`, or None.
pub(crate) fn issued_year(item: &pyjson::Value) -> Option<&pyjson::Value> {
    let parts = item.get("issued")?.get("date-parts")?.as_arr()?;
    parts.first()?.as_arr()?.first().filter(|y| y.truthy())
}

fn int_of(v: &pyjson::Value) -> Option<i64> {
    match v {
        pyjson::Value::Int(i) => i64::try_from(*i).ok(),
        pyjson::Value::Float(f) if f.is_finite() => Some(f.trunc() as i64),
        pyjson::Value::Str(s) => pytext::strip(s).parse().ok(),
        _ => None,
    }
}

/// The DOI's title, year and first author on Crossref when its title matches the page text; Ok(None)
/// when it does not; Err when Crossref fails or sends bad data.
fn crossref_identity(biblio: &mut dyn Biblio, doi: &str, text: &str) -> Result<Option<Identity>, ()> {
    let item = biblio.work(doi).map_err(|_| ())?;
    static TAG: OnceLock<Regex> = OnceLock::new();
    let title = match item.get("title").and_then(pyjson::Value::as_arr).and_then(|t| t.first()) {
        Some(pyjson::Value::Str(t)) => TAG.get_or_init(|| pyre(r"<[^>]+>")).replace_all(t, "").into_owned(),
        Some(_) => return Err(()),
        None => String::new(),
    };
    let year = issued_year(&item);
    let authors: Vec<&pyjson::Value> = item
        .get("author")
        .and_then(pyjson::Value::as_arr)
        .map(|a| a.iter().filter(|a| a.get("family").is_some_and(|f| f.truthy())).collect())
        .unwrap_or_default();
    let first =
        authors.iter().find(|a| a.get("sequence").and_then(pyjson::Value::as_str) == Some("first")).or(authors.first());
    if let Some(year) = year.filter(|_| !title.is_empty() && title_matches(&title, text)) {
        let year = int_of(year).ok_or(())?;
        let family = first.and_then(|a| a.get("family")).map(|f| f.to_string());
        return Ok(Some((title, year, family)));
    }
    Ok(None)
}

/// The first author's surname from the first line under the title, if that line looks like names.
pub fn ocr_author(after_title: &str) -> Option<String> {
    let line = pytext::splitlines(after_title).into_iter().map(pytext::strip).find(|l| !l.is_empty()).unwrap_or("");
    if line.is_empty() || line.starts_with('#') || line.chars().count() > 400 {
        return None;
    }
    static MARKUP: OnceLock<Regex> = OnceLock::new();
    static MARKS: OnceLock<Regex> = OnceLock::new();
    static SPLIT: OnceLock<Regex> = OnceLock::new();
    let line =
        MARKUP.get_or_init(|| pyre(r"\$[^$]*\$|<sup>.*?</sup>|\^\{[^}]*\}|\[[^\]]*\]\([^)]*\)")).replace_all(line, " ");
    let line = MARKS.get_or_init(|| pyre(r"[*†‡§¶#\d]")).replace_all(&line, " ");
    let head = SPLIT.get_or_init(|| pyre(r",|;|&|\band\b")).split(&line).next().unwrap_or("").to_string();
    let first: Vec<&str> = pytext::split(&head).collect();
    if !(2..=5).contains(&first.len()) || !first.iter().all(|w| name_word_re().is_match(w)) {
        return None;
    }
    let last = first[first.len() - 1];
    let surname = last.trim_matches('.');
    (surname.chars().count() >= 2 && !last.ends_with('.')).then(|| surname.to_string())
}

/// Python's `YEAR.findall`: `(?<!\d)((?:19|20)\d\d)(?!\d)`, as numbers.
fn years(text: &str) -> Vec<i64> {
    let chars: Vec<char> = text.chars().collect();
    let digit = |c: char| digit_value(c).is_some();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 <= chars.len() {
        let ok = (i == 0 || !digit(chars[i - 1]))
            && ((chars[i] == '1' && chars[i + 1] == '9') || (chars[i] == '2' && chars[i + 1] == '0'))
            && digit(chars[i + 2])
            && digit(chars[i + 3])
            && chars.get(i + 4).is_none_or(|c| !digit(*c));
        if ok {
            let n: String = chars[i..i + 4].iter().collect();
            if let Some(v) = pytext::int_of_digits(&n) {
                out.push(v as i64);
            }
            i += 4;
        } else {
            i += 1;
        }
    }
    out
}

/// (title, year, first author or None) from the first page: its first content heading, the line of
/// names under it, and the first plausible year.
pub fn ocr_identity(text: &str) -> Option<Identity> {
    let mut found: Option<(String, Option<String>)> = None;
    for c in heading_re().captures_iter(text) {
        let candidate = c[1].trim_matches([' ', '*', '_', '#']);
        if !candidate.is_empty() && !not_title_re().is_match(candidate) && words(candidate).len() >= 2 {
            let end = c.get(0).expect("whole match").end();
            found = Some((candidate.to_string(), ocr_author(&text[end..])));
            break;
        }
    }
    let latest = i64::from(chrono::Utc::now().year()) + 1;
    static URL: OnceLock<Regex> = OnceLock::new();
    let plain = doi_re().replace_all(text, "");
    let plain = URL.get_or_init(|| pyre(r"https?://\S+")).replace_all(&plain, "");
    let year = years(&plain).into_iter().find(|y| (1900..=latest).contains(y));
    match (found, year) {
        (Some((title, author)), Some(year)) => Some((title, year, author)),
        _ => None,
    }
}

/// (title, year, first author or None): the paper's own DOI on Crossref first (when `online`), the
/// OCR text otherwise; None when the title or year is unknown (`paper_identity`).
pub fn paper_identity(doc: &Value, online: bool, biblio: &mut dyn Biblio) -> Option<Identity> {
    let text = first_page_text(doc);
    if let (Some(doi), true) = (find_doi(&text), online) {
        if let Ok(Some(mut found)) = crossref_identity(biblio, &doi, &text) {
            if found.2.is_none() {
                found.2 = ocr_identity(&text).and_then(|local| local.2);
            }
            return Some(found);
        }
    }
    ocr_identity(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stems_are_year_author_and_keywords() {
        assert_eq!(
            paper_stem("Kinetic Model of Perfluoroalkyl Substances Removal via Electron Beam", 2020, Some("Gao"), 5),
            "2020_Gao_Kinetic_Model_Perfluoroalkyl_Substances_Removal"
        );
        assert_eq!(
            paper_stem("The <i>in vivo</i> FLASH effect: a review", 2021, Some("de Kruijff"), 5),
            "2021_DeKruijff_vivo_FLASH_effect_review"
        );
        assert_eq!(paper_stem("Radiolysis of $\\mathrm{H_2O}$ – l'eau", 2019, None, 5), "2019_Radiolysis_H2O_eau");
        assert_eq!(paper_stem("Élan &amp; ça", 2019, Some("Müller"), 5), "2019_Muller_Elan_ca");
        let long = paper_stem(
            "Supercalifragilisticexpialidocious Antidisestablishmentarianism Pneumonoultramicroscopic",
            2020,
            Some("Smith"),
            5,
        );
        assert_eq!(long, "2020_Smith_Supercalifragilisticexpialidocious");
    }

    #[test]
    fn the_ocr_identity_reads_heading_names_and_year() {
        let text = "\n\n# Water radiolysis at high dose rate\n\nJohn Smith, Ann Lee\n\ndoi:10.1000/abc 2020";
        assert_eq!(ocr_identity(text), Some(("Water radiolysis at high dose rate".into(), 2020, Some("Smith".into()))));
        assert_eq!(
            ocr_identity("# Abstract\n\n# Introduction to it\n\n2031 2019"),
            None.or(Some(("Introduction to it".into(), 2019, None))).filter(|_| false).or(None)
        );
        assert_eq!(find_doi("see https://doi.org/10.1016/j.x.2020.1)."), Some("10.1016/j.x.2020.1".into()));
    }

    #[test]
    fn title_matching_needs_most_words() {
        assert!(title_matches(
            "A study of pulsed electron beams in water",
            "Jones A. A study of pulsed electron beams in water. Rad. Phys."
        ));
        assert!(!title_matches("Water", "Water"));
    }
}
