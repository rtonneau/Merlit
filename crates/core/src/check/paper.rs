//! The checks of one paper folder: card, `.lite.md` and its page markers, the supplement text,
//! the corrections ([`super::corrections`]), `records.yaml`, `figures.yaml` and `assets/`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use regex::Regex;

use super::{glob, read_py, Failure, Paths, KIND_CARD_FIELD, KIND_STALE_TAG, PAPERS_DIR};
use crate::figures;
use crate::frontmatter::{self, Frontmatter, Value};
use crate::pytext::{digit_value, head, int_of_digits, splitlines};
use crate::records;
use crate::source::FileSource;

/// The card fields every card must have.
pub const REQUIRED: [&str; 8] = ["key", "title", "authors", "year", "added", "doi", "tags", "type"];

fn key_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // check.py KEY_RE `^[A-Za-z][A-Za-z\-]*_\d{4}[a-z]?$`, its `\d` Unicode as Python's
    RE.get_or_init(|| Regex::new(r"^[A-Za-z][A-Za-z\-]*_\d{4}[a-z]?$").expect("key regex"))
}

/// `re.fullmatch(r"\d+", s)` (Unicode digits, as Python's `\d`), with `count` digits when given.
pub(crate) fn all_digits(s: &str, count: Option<usize>) -> bool {
    !s.is_empty() && s.chars().all(|c| digit_value(c).is_some()) && count.is_none_or(|n| s.chars().count() == n)
}

/// check.py `valid_date`: a real calendar date written YYYY-MM-DD (`date.fromisoformat` reads
/// ASCII digits only; year 1 to 9999).
pub fn valid_date(value: &str) -> bool {
    let b = value.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let num = |r: std::ops::Range<usize>| -> Option<u32> {
        value.get(r).filter(|s| s.bytes().all(|c| c.is_ascii_digit())).and_then(|s| s.parse().ok())
    };
    let (Some(y), Some(m), Some(d)) = (num(0..4), num(5..7), num(8..10)) else { return false };
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    y >= 1 && (1..=days).contains(&d)
}

/// The page of a marker line, as check.py's `MARKER_RE` (`^<!-- page (\d+) -->$`) and `int()`
/// read it: any Unicode decimal digits.
pub(crate) fn marker_number(line: &str) -> Option<u64> {
    let n = line.strip_prefix("<!-- page ")?.strip_suffix(" -->")?;
    int_of_digits(n)
}

/// check.py `marker_pages`: the pages the markers of a text announce.
pub(crate) fn marker_pages(text: &str) -> BTreeSet<i64> {
    splitlines(text).into_iter().filter_map(marker_number).filter_map(|p| i64::try_from(p).ok()).collect()
}

/// The marker pages of the text file `rel` (none when it does not read).
pub(crate) fn file_marker_pages(src: &dyn FileSource, rel: &str) -> BTreeSet<i64> {
    marker_pages(&src.read_text(rel).map(|t| crate::pytext::universal_newlines(&t)).unwrap_or_default())
}

/// check.py `marker_errors`: a text whose page markers are absent, malformed or not strictly
/// increasing.
pub fn marker_errors(src: &dyn FileSource, paths: &Paths, rel: &str) -> Vec<String> {
    let shown = paths.show(rel);
    let text = match read_py(src, rel) {
        Ok(t) => t,
        Err(e) => return vec![format!("{shown}: {e}")],
    };
    let mut errors = Vec::new();
    let (mut previous, mut found) = (0u64, 0usize);
    for (i, line) in splitlines(&text).into_iter().enumerate() {
        let number = i + 1;
        if !line.starts_with("<!-- page") {
            continue;
        }
        let Some(page) = marker_number(line) else {
            errors
                .push(format!("{shown}:{number}: malformed page marker '{}' (want '<!-- page N -->')", head(line, 40)));
            continue;
        };
        found += 1;
        if page < 1 {
            errors.push(format!("{shown}:{number}: page marker {page} (PDF page indexes start at 1)"));
        } else if page <= previous {
            errors.push(format!(
                "{shown}:{number}: page marker {page} does not follow page {previous} (must be strictly increasing)"
            ));
        }
        previous = previous.max(page);
    }
    if found == 0 && errors.is_empty() {
        errors.push(format!("{shown}: no page markers; run `merlit build lite <folder>`"));
    }
    errors
}

fn tagged<'a>(errors: Vec<String>, folder: &'a str, kind: &'static str) -> impl Iterator<Item = Failure> + 'a {
    errors.into_iter().map(move |e| Failure::new(e, Some(folder), kind))
}

/// check.py `nested_hint`: the extra text for a `papers/` child that holds paper folders instead
/// of a card (the first one in listing order).
fn nested_hint(src: &dyn FileSource, dir: &str, folder: &str) -> String {
    let inner = src
        .list_dir(dir)
        .unwrap_or_default()
        .into_iter()
        .find(|c| src.is_dir(&format!("{dir}/{c}")) && src.is_file(&format!("{dir}/{c}/card.md")));
    match inner {
        Some(first) => {
            format!(" ('{folder}' holds paper folders ({first}, ...): the layout is flat, papers/<folder>/)")
        }
        None => String::new(),
    }
}

/// The card checks: frontmatter, required fields, key shape and uniqueness, year, added date,
/// the obsolete `topic`, the tags.
fn card_errors(
    card_shown: &str,
    folder: &str,
    fm: &Frontmatter,
    tags_ok: &BTreeSet<String>,
    keys: &mut BTreeMap<String, String>,
    paths: &Paths,
) -> Vec<Failure> {
    let mut out = Vec::new();
    let mut push = |message: String, kind: &'static str| out.push(Failure::new(message, Some(folder), kind));
    for f in REQUIRED {
        if !fm.get(f).is_some_and(Value::truthy) {
            push(format!("{card_shown}: missing field '{f}'"), KIND_CARD_FIELD);
        }
    }
    if let Some(key) = fm.get("key").filter(|k| k.truthy()).map(Value::py_str) {
        if !key_re().is_match(&key) {
            push(format!("{card_shown}: bad key shape '{key}' (want FirstAuthor_Year[a-z])"), "card");
        }
        match keys.get(&key) {
            Some(other) => push(
                format!(
                    "{card_shown}: duplicate key '{key}' (also in {})",
                    paths.show(&format!("{PAPERS_DIR}/{other}/card.md"))
                ),
                "card",
            ),
            None => {
                keys.insert(key, folder.to_string());
            }
        }
    }
    if let Some(year) = fm.get("year").filter(|v| v.truthy()).map(Value::py_str) {
        if !all_digits(&year, Some(4)) {
            push(format!("{card_shown}: bad year '{year}'"), "card");
        }
    }
    if let Some(added) = fm.get("added").filter(|v| v.truthy()) {
        if !matches!(added, Value::Text(t) if valid_date(t)) {
            push(format!("{card_shown}: bad added date '{}' (want YYYY-MM-DD)", added.py_str()), "card");
        }
    }
    if fm.contains_key("topic") {
        push(
            format!("{card_shown}: obsolete field 'topic' (the first tag of `tags:` is the paper's Primary tag; delete the line and put that tag first)"),
            "card",
        );
    }
    match fm.get("tags") {
        Some(Value::List(tags)) => {
            for t in tags {
                if !tags_ok.contains(t) {
                    push(format!("{card_shown}: tag '{t}' not in tags.toml"), KIND_STALE_TAG);
                }
            }
        }
        Some(v) if v.truthy() => push(format!("{card_shown}: tags must be a list"), "card"),
        _ => {}
    }
    out
}

/// check.py `records_errors`: the paper's records.yaml unparsable, off the schema, anchored on a
/// page its texts have no marker for, or digitised from a missing or non-matching file. `key` is
/// the card key (None when the card has none).
fn records_errors(src: &dyn FileSource, paths: &Paths, folder: &str, key: Option<&str>) -> Vec<Failure> {
    let dir = format!("{PAPERS_DIR}/{folder}");
    let rel = format!("{dir}/{}", records::RECORDS_NAME);
    if !src.is_file(&rel) {
        return Vec::new();
    }
    let shown = paths.show(&rel);
    let prefixed = |errors: Vec<String>| {
        errors.into_iter().map(|e| Failure::new(format!("{shown}: {e}"), Some(folder), "records")).collect::<Vec<_>>()
    };
    // records.py read the file as UTF-8 bytes, line breaks untouched
    let text = match src
        .read(&rel)
        .map_err(|e| format!("cannot read it ({e})"))
        .and_then(|b| String::from_utf8(b).map_err(|_| "not UTF-8 text".to_string()))
    {
        Ok(t) => t,
        Err(e) => return prefixed(vec![e]),
    };
    let (doc, errors) = records::parse(&text);
    if !errors.is_empty() {
        return prefixed(errors);
    }
    let lite = format!("{dir}/{folder}.lite.md");
    let pages = src.is_file(&lite).then(|| file_marker_pages(src, &lite));
    let si = format!("{dir}/{folder}.si.lite.md");
    // no SI text: no page is valid
    let si_pages = if src.is_file(&si) { file_marker_pages(src, &si) } else { BTreeSet::new() };
    let errors = records::validate(&doc, key, pages.as_ref(), Some(&si_pages));
    if !errors.is_empty() {
        return prefixed(errors);
    }
    prefixed(crate::digitise::digitised_errors(src, folder, &doc))
}

/// The paper's figures.yaml unparsable, off the schema, or disagreeing with the paper's files
/// (image, page markers, `digitised/` files, the records of its blocks). `key` is the card key.
fn figures_errors(src: &dyn FileSource, paths: &Paths, folder: &str, key: Option<&str>) -> Vec<Failure> {
    let dir = format!("{PAPERS_DIR}/{folder}");
    let rel = format!("{dir}/{}", figures::FIGURES_NAME);
    if !src.is_file(&rel) {
        return Vec::new();
    }
    let shown = paths.show(&rel);
    let prefixed = |errors: Vec<String>| {
        errors.into_iter().map(|e| Failure::new(format!("{shown}: {e}"), Some(folder), "figures")).collect::<Vec<_>>()
    };
    let text = match src
        .read(&rel)
        .map_err(|e| format!("cannot read it ({e})"))
        .and_then(|b| String::from_utf8(b).map_err(|_| "not UTF-8 text".to_string()))
    {
        Ok(t) => t,
        Err(e) => return prefixed(vec![e]),
    };
    let list = match figures::load(&text, key) {
        Ok(l) => l,
        Err(errors) => return prefixed(errors),
    };
    let lite = format!("{dir}/{folder}.lite.md");
    let pages = src.is_file(&lite).then(|| file_marker_pages(src, &lite));
    let si = format!("{dir}/{folder}.si.lite.md");
    let si_pages = if src.is_file(&si) { file_marker_pages(src, &si) } else { BTreeSet::new() };
    // records.yaml: none is an empty list; one that does not parse is reported by its own check
    let records_rel = format!("{dir}/{}", records::RECORDS_NAME);
    let doc = if src.is_file(&records_rel) {
        src.read_utf8(&records_rel)
            .map(|t| records::parse(&t))
            .filter(|(_, errors)| errors.is_empty())
            .map(|(doc, _)| doc)
    } else {
        Some(records::Doc::default())
    };
    prefixed(figures::file_errors(src, folder, &list, doc.as_ref(), pages.as_ref(), &si_pages))
}

/// Every check of the paper folder `papers/<folder>`; `keys` collects the card keys (key ->
/// folder) for the duplicate check and the synthesis pages.
pub fn paper_errors(
    src: &dyn FileSource,
    paths: &Paths,
    folder: &str,
    tags_ok: &BTreeSet<String>,
    keys: &mut BTreeMap<String, String>,
) -> Vec<Failure> {
    let dir = format!("{PAPERS_DIR}/{folder}");
    let card = format!("{dir}/card.md");
    let card_shown = paths.show(&card);
    let mut out = Vec::new();
    let mut fm = None;
    if !src.is_file(&card) {
        out.push(Failure::new(
            format!("{card_shown}: missing card.md{}", nested_hint(src, &dir, folder)),
            Some(folder),
            "card",
        ));
    } else {
        match read_py(src, &card) {
            Err(e) => out.push(Failure::new(format!("{card_shown}: {e}"), Some(folder), "card")),
            Ok(text) => {
                fm = frontmatter::parse_check(&text);
                if fm.is_none() {
                    out.push(Failure::new(format!("{card_shown}: no frontmatter"), Some(folder), "card"));
                }
            }
        }
    }
    if let Some(fm) = &fm {
        out.extend(card_errors(&card_shown, folder, fm, tags_ok, keys, paths));
    }
    let lite = format!("{dir}/{folder}.lite.md");
    if !src.is_file(&lite) {
        let mut found: Vec<String> =
            glob(src, paths, &dir, ".lite.md").into_iter().filter(|n| !n.ends_with(".si.lite.md")).collect();
        found.sort();
        let extra = if found.is_empty() { String::new() } else { format!(" (found {})", found.join(", ")) };
        out.push(Failure::new(
            format!("{}: missing .lite.md named after the folder{extra}", paths.show(&lite)),
            Some(folder),
            "lite",
        ));
    } else {
        out.extend(tagged(marker_errors(src, paths, &lite), folder, "markers"));
    }
    let expected = format!("{folder}.si.lite.md");
    for si in glob(src, paths, &dir, ".si.lite.md") {
        let rel = format!("{dir}/{si}");
        if si != expected {
            out.push(Failure::new(
                format!("{}: the SI text must be named {expected}", paths.show(&rel)),
                Some(folder),
                "lite",
            ));
        } else {
            out.extend(tagged(marker_errors(src, paths, &rel), folder, "markers"));
        }
    }
    out.extend(super::corrections::correction_errors(src, paths, folder));
    // check.py passed `fm.get("key") if fm else None`: an empty frontmatter has no key either
    let key = fm.as_ref().filter(|f| !f.is_empty()).and_then(|f| f.get("key")).map(Value::py_str);
    out.extend(records_errors(src, paths, folder, key.as_deref()));
    out.extend(figures_errors(src, paths, folder, key.as_deref()));
    if !src.is_dir(&format!("{dir}/assets")) {
        out.push(Failure::new(
            format!("{}: missing assets/ directory", paths.show(&format!("{dir}/assets"))),
            Some(folder),
            "assets",
        ));
    }
    out
}
