//! The synthesis pages (`synthesis/*.md` but README.md; format in synthesis/README.md): the name
//! `<tag>_<slug>.md` with `<tag>` a tag of tags.toml, the `tag:` and `question:` frontmatter, and
//! every `[@...]` citation outside code: `[@Key#type-N]` (a record that exists;
//! `[@Key#type-N, unverified]` exactly when it has no `verified`), `[@Key, PDF p. N]` (N a page
//! marker of the `.lite.md`; optional `, §Section`), `[@Key, SI p. N]` (N a page marker of the
//! `.si.lite.md`) or `[@Key, card]` (optional `, §Section`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::OnceLock;

use regex::Regex;

use super::paper::file_marker_pages;
use super::{glob, read_py, Failure, Paths, PAPERS_DIR, SYNTHESIS_DIR};
use crate::frontmatter::{self, Value};
use crate::pytext::{int_of_digits, splitlines};
use crate::records::{self, Scalar};
use crate::source::FileSource;

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("synthesis regex"))
}

fn name_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(&RE, r"^([a-z0-9]+(?:-[a-z0-9]+)*)_[a-z0-9]+(?:-[a-z0-9]+)*\.md$")
}

/// check.py `CITE_RE`, its `\s` Python's (Unicode white space and U+001C to U+001F).
fn cite_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(&RE, r"^\[@([^\]\s\x1C-\x1F,#]+)(?:#([^\]\s\x1C-\x1F,]+))?(?:,[\s\x1C-\x1F]*([^\]]*))?\]$")
}

fn pdf_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(&RE, r"^PDF p\. (\d+)(?:, §.+)?$")
}

fn si_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(&RE, r"^SI p\. (\d+)(?:, §.+)?$")
}

fn card_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(&RE, r"^card(?:, §.+)?$")
}

/// `re.sub(r"^(```|~~~).*?^\1[ \t]*$", "", text, flags=re.S | re.M)`: remove each fenced block,
/// from its opening fence to the end of its closing fence line (the line break stays).
pub fn remove_fences(text: &str) -> String {
    let starts: Vec<usize> =
        std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1)).filter(|&i| i <= text.len()).collect();
    let mut out = String::with_capacity(text.len());
    let mut kept = 0; // text[..kept] is done
    let mut k = 0;
    while k < starts.len() {
        let p = starts[k];
        k += 1;
        if p < kept {
            continue;
        }
        let Some(fence) = ["```", "~~~"].into_iter().find(|f| text[p..].starts_with(f)) else { continue };
        // the first later line that opens with the same fence and holds only blanks after it
        let close = starts[k..].iter().enumerate().find_map(|(j, &q)| {
            if q < p + fence.len() || !text[q..].starts_with(fence) {
                return None;
            }
            let after = &text[q + fence.len()..];
            let blanks = after.len() - after.trim_start_matches([' ', '\t']).len();
            let end = q + fence.len() + blanks;
            (end == text.len() || text[end..].starts_with('\n')).then_some((j, end))
        });
        if let Some((j, end)) = close {
            out.push_str(&text[kept..p]);
            kept = end;
            k += j + 1;
        }
    }
    out.push_str(&text[kept..]);
    out
}

/// Python's truth value of a record field's value.
fn truthy(v: &records::Value) -> bool {
    match v {
        records::Value::Map(m) => !m.is_empty(),
        records::Value::Scalar(Scalar::Text(t)) => !t.is_empty(),
        records::Value::Scalar(Scalar::Int(i)) => !i.trim_start_matches('-').trim_start_matches('0').is_empty(),
        records::Value::Scalar(Scalar::Float(f)) => *f != 0.0,
    }
}

/// The error of one `[@...]` text (what follows `<page>: citation '<raw>': `), None when it is valid.
fn citation_error(
    src: &dyn FileSource,
    raw: &str,
    cards: &BTreeMap<String, String>,
    loaded: &mut HashMap<String, records::Doc>,
) -> Option<String> {
    let Some(c) = cite_re().captures(raw) else {
        return Some("malformed (want [@Key#type-N], [@Key, PDF p. N], [@Key, SI p. N] or [@Key, card])".into());
    };
    let key = c.get(1).map_or("", |m| m.as_str());
    let rid = c.get(2).map(|m| m.as_str());
    let extra = c.get(3).map(|m| m.as_str());
    let Some(folder) = cards.get(key) else {
        return Some(format!("no paper with card key '{key}'"));
    };
    let dir = format!("{PAPERS_DIR}/{folder}");
    if let Some(rid) = rid {
        let doc = loaded.entry(key.to_string()).or_insert_with(|| {
            // records.py load_records: parsed even with errors; no file is no record
            let text = src.read_text(&format!("{dir}/{}", records::RECORDS_NAME)).unwrap_or_default();
            records::parse(&text).0
        });
        let Some(rec) = doc.find(&format!("{key}#{rid}")) else {
            return Some(format!("record {key}#{rid} does not exist"));
        };
        let verified = rec.get("verified").is_some_and(truthy);
        return if !verified && extra != Some("unverified") {
            Some(format!("record is unverified; cite it as [@{key}#{rid}, unverified]"))
        } else if verified && extra.is_some() {
            Some(format!(
                "record is verified; drop ', {}' (only unverified records are marked)",
                extra.unwrap_or_default()
            ))
        } else if !matches!(extra, None | Some("unverified")) {
            Some(format!(
                "unknown suffix '{}' (a record is cited alone or with ', unverified')",
                extra.unwrap_or_default()
            ))
        } else {
            None
        };
    }
    let Some(extra) = extra else {
        return Some("say where: ', PDF p. N' or ', SI p. N' (optionally ', §Section') or ', card'".into());
    };
    if let Some(m) = pdf_re().captures(extra) {
        let lite = format!("{dir}/{folder}.lite.md");
        let page = int_of_digits(&m[1]).and_then(|p| i64::try_from(p).ok()).unwrap_or(i64::MAX);
        if src.is_file(&lite) && !file_marker_pages(src, &lite).contains(&page) {
            return Some(format!(
                "the .lite.md has no '<!-- page {} -->' marker",
                int_of_digits(&m[1]).unwrap_or_default()
            ));
        }
        None
    } else if let Some(m) = si_re().captures(extra) {
        let name = format!("{folder}.si.lite.md");
        let si = format!("{dir}/{name}");
        let page = int_of_digits(&m[1]).and_then(|p| i64::try_from(p).ok()).unwrap_or(i64::MAX);
        if !src.is_file(&si) {
            Some(format!("the paper has no SI text ({name})"))
        } else if !file_marker_pages(src, &si).contains(&page) {
            Some(format!("the .si.lite.md has no '<!-- page {} -->' marker", int_of_digits(&m[1]).unwrap_or_default()))
        } else {
            None
        }
    } else if !card_re().is_match(extra) {
        Some(format!(
            "bad location '{extra}' (want 'PDF p. N', 'SI p. N' or 'card', each optionally followed by ', §Section')"
        ))
    } else {
        None
    }
}

/// check.py `synthesis_errors`: `cards` maps each card key to its paper folder, `tags_ok` is the
/// tag list.
pub fn synthesis_errors(
    src: &dyn FileSource,
    paths: &Paths,
    cards: &BTreeMap<String, String>,
    tags_ok: &BTreeSet<String>,
) -> Vec<Failure> {
    if !src.is_dir(SYNTHESIS_DIR) {
        return Vec::new();
    }
    static INLINE: OnceLock<Regex> = OnceLock::new();
    static FOUND: OnceLock<Regex> = OnceLock::new();
    let inline = re(&INLINE, r"`[^`\n]*`");
    let found = re(&FOUND, r"\[@[^\]]*\]?");
    let mut errors = Vec::new();
    let mut loaded = HashMap::new();
    for name in glob(src, paths, SYNTHESIS_DIR, ".md") {
        if name == "README.md" {
            continue;
        }
        let rel = format!("{SYNTHESIS_DIR}/{name}");
        let page = paths.show(&rel);
        let m = name_re().captures(&name);
        let prefix = m.as_ref().and_then(|m| m.get(1)).map(|g| g.as_str());
        match prefix {
            None => {
                errors.push(format!("{page}: bad name (want <tag>_<question-slug>.md, both lowercase with hyphens)"))
            }
            Some(p) if !tags_ok.contains(p) => {
                errors.push(format!(
                    "{page}: name prefix '{p}' is not a tag of tags.toml (want <tag>_<question-slug>.md)"
                ));
            }
            Some(_) => {}
        }
        let text = match read_py(src, &rel) {
            Ok(t) => t,
            Err(e) => {
                errors.push(format!("{page}: {e}"));
                continue;
            }
        };
        match frontmatter::parse_check(&text) {
            None => errors.push(format!("{page}: no frontmatter (want tag: and question:)")),
            Some(fm) => {
                if fm.contains_key("topic") {
                    errors.push(format!("{page}: obsolete field 'topic' (use 'tag:', the file name prefix)"));
                }
                for f in ["tag", "question"] {
                    if !fm.get(f).is_some_and(Value::truthy) {
                        errors.push(format!("{page}: missing frontmatter field '{f}'"));
                    }
                }
                if let (Some(p), Some(tag)) = (prefix, fm.get("tag").filter(|t| t.truthy())) {
                    if !matches!(tag, Value::Text(t) if t == p) {
                        errors
                            .push(format!("{page}: tag '{}' does not match the file name prefix '{p}'", tag.py_str()));
                    }
                }
            }
        }
        let body = inline.replace_all(&remove_fences(&text), "").into_owned();
        for line in splitlines(&body) {
            for raw in found.find_iter(line).map(|m| m.as_str()) {
                if let Some(e) = citation_error(src, raw, cards, &mut loaded) {
                    errors.push(format!("{page}: citation '{raw}': {e}"));
                }
            }
        }
    }
    errors.into_iter().map(|e| Failure::new(e, None, "synthesis")).collect()
}
