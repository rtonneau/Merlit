//! The tag list: `tags.toml` at the repo root, a `[tags]` table of `name = "description"` (check.py `load_tag_table`).
//! This module also edits it: add a tag, describe or rename one, remove one. A rename or a removal
//! rewrites only the `tags:` line of the cards that use the tag. Every edit rebuilds INDEX.md and
//! library.bib through `cardmeta::write_and_rebuild` (which puts every file back when it fails)
//! and commits nothing.
//!
//! `build.py bib` reads no tag (library.bib has no keywords field, and without `--card-wins` it
//! keeps the fields already there), so the bib run is a no-op today. It is still run, because the
//! ticket asks for both rebuilds and it stays correct if a bib field is ever built from tags.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::cardmeta::{self, Builder};
use crate::frontmatter::{self, Value};

pub const FILE: &str = "tags.toml";

/// Longest description the editor accepts (characters).
const MAX_DESCRIPTION: usize = 300;

/// The header written when `tags.toml` has none.
const DEFAULT_HEADER: &str = "# The tag list: one `name = \"description\"` per tag. Cards may only use these tags.\n# Names are kebab-case; a description may be \"\". Edit here or in the Dashboard Tags view.\n";

/// The (name, description) pairs in file order. Empty when the file is missing or malformed
/// (check.py reports why); a name that is not kebab-case is skipped.
pub fn load(root: &Path) -> Vec<(String, String)> {
    let Ok(text) = fs::read_to_string(root.join(FILE)) else { return vec![] };
    let Ok(doc) = text.parse::<toml::Table>() else { return vec![] };
    let Some(table) = doc.get("tags").and_then(|t| t.as_table()) else { return vec![] };
    table
        .iter()
        .filter(|(name, _)| is_kebab(name))
        .map(|(name, desc)| (name.clone(), desc.as_str().unwrap_or("").to_string()))
        .collect()
}

/// check.py `TAG_NAME`: lowercase letters and digits in groups joined by single hyphens.
pub fn is_kebab(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

#[derive(Debug)]
pub enum TagError {
    NotFound,
    /// A bad name or description; nothing was written.
    Invalid(String),
    /// A tag of that name exists, or an Ingest run is live; nothing was written.
    Conflict(String),
    /// Reading, writing or the rebuild failed; the files were put back.
    Failed(String),
}

/// A card that uses a tag.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CardRef {
    pub key: String,
    pub folder: String,
}

#[derive(Debug, Serialize)]
pub struct TagInfo {
    pub name: String,
    pub description: String,
    pub count: usize,
    pub cards: Vec<CardRef>,
}

/// Every tag of `tags.toml`, in file order, with the cards that use it.
pub fn list(root: &Path) -> Vec<TagInfo> {
    let lib = crate::papers::scan(root);
    load(root)
        .into_iter()
        .map(|(name, description)| {
            let cards: Vec<CardRef> = lib
                .papers
                .iter()
                .filter(|p| p.tags.contains(&name))
                .map(|p| CardRef { key: p.key.clone(), folder: p.folder.clone() })
                .collect();
            TagInfo { name, description, count: cards.len(), cards }
        })
        .collect()
}

/// The outcome of a write.
#[derive(Debug, Serialize)]
pub struct Written {
    /// The tag list after the write (as `list`).
    pub tags: Vec<TagInfo>,
    /// Cards whose `tags:` line was rewritten.
    pub changed: Vec<CardRef>,
}

/// A TOML basic string for `s` (a description: see `check_description`).
fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The text of `tags.toml` for `tags`: the header of `existing` (what precedes its `[tags]` line;
/// the default header when there is none), `[tags]`, then one `name = "description"` per line in
/// list order. The line ending of `existing` is kept.
pub fn render(existing: Option<&str>, tags: &[(String, String)]) -> String {
    let nl = if existing.is_some_and(|t| t.contains("\r\n")) { "\r\n" } else { "\n" };
    let mut header = String::new();
    for line in existing.unwrap_or("").split_inclusive('\n') {
        if line.trim() == "[tags]" {
            break;
        }
        header.push_str(line.trim_end_matches(['\r', '\n']));
        header.push_str(nl);
    }
    if header.trim().is_empty() {
        header = DEFAULT_HEADER.replace('\n', nl);
    }
    let mut out = format!("{header}[tags]{nl}");
    for (name, desc) in tags {
        out.push_str(&format!("{name} = {}{nl}", quote(desc)));
    }
    out
}

fn check_name(name: &str) -> Result<(), TagError> {
    if is_kebab(name) {
        Ok(())
    } else {
        Err(TagError::Invalid(format!(
            "'{name}' is not a valid tag name (lowercase letters, digits and single hyphens, e.g. dose-per-pulse)"
        )))
    }
}

fn check_description(desc: &str) -> Result<(), TagError> {
    if desc.chars().any(|c| c.is_control() && c != '\t') {
        return Err(TagError::Invalid("a description is one line of plain text".into()));
    }
    if desc.chars().count() > MAX_DESCRIPTION {
        return Err(TagError::Invalid(format!("a description is at most {MAX_DESCRIPTION} characters")));
    }
    Ok(())
}

/// The tag list for a write: like `load`, but a file that exists and does not parse, a name that
/// is not kebab-case or a description that is not a string is an error (a write would drop or
/// rewrite what it cannot read). A missing file is an empty list.
fn load_strict(root: &Path) -> Result<Vec<(String, String)>, TagError> {
    let bad = |why: String| TagError::Invalid(format!("{FILE} is not valid ({why}); fix it by hand first, nothing was written"));
    let text = match fs::read(root.join(FILE)) {
        Ok(b) => String::from_utf8(b).map_err(|_| bad("not UTF-8".into()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(TagError::Failed(format!("cannot read {FILE}: {e}"))),
    };
    let doc = text.parse::<toml::Table>().map_err(|e| bad(e.message().to_string()))?;
    let table = doc.get("tags").and_then(|t| t.as_table()).ok_or_else(|| bad("no [tags] table".into()))?;
    let mut out = vec![];
    for (name, desc) in table {
        if !is_kebab(name) {
            return Err(bad(format!("tag '{name}' is not kebab-case")));
        }
        let desc = desc.as_str().ok_or_else(|| bad(format!("the description of tag '{name}' is not a string")))?;
        out.push((name.clone(), desc.to_string()));
    }
    Ok(out)
}

/// One card whose `tags:` line changes: its path, the new text, who it is, its new tag list, and
/// its text before the change.
struct CardEdit {
    path: PathBuf,
    bytes: Vec<u8>,
    who: CardRef,
    tags: Vec<String>,
    before: Vec<u8>,
}

/// What a rename or a removal would write, without writing it (a Confirm request shows it and
/// checks it again before it runs): the cards whose `tags:` line changes, and the current bytes of
/// `tags.toml` and of those cards (None: the file is missing).
#[derive(Debug)]
pub struct Planned {
    pub cards: Vec<CardRef>,
    pub files: Vec<(PathBuf, Option<Vec<u8>>)>,
}

/// The tag list a write leaves and its card edits.
type Plan = (Vec<(String, String)>, Vec<CardEdit>);

fn planned(root: &Path, cards: Vec<CardEdit>) -> Planned {
    let mut files = vec![(root.join(FILE), fs::read(root.join(FILE)).ok())];
    let mut refs = vec![];
    for c in cards {
        files.push((c.path, Some(c.before)));
        refs.push(c.who);
    }
    Planned { cards: refs, files }
}

/// The cards whose tag list `f` changes (`None` keeps it), in folder order, each rewritten on its
/// `tags:` line only and checked to read back as intended.
fn plan_cards(root: &Path, f: impl Fn(&[String]) -> Option<Vec<String>>) -> Result<Vec<CardEdit>, TagError> {
    let Ok(entries) = fs::read_dir(root.join("papers")) else { return Ok(vec![]) };
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.join("card.md").is_file()).collect();
    dirs.sort();
    let mut out = vec![];
    for dir in dirs {
        let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let path = dir.join("card.md");
        let before = fs::read(&path).map_err(|e| TagError::Failed(format!("cannot read {folder}/card.md: {e}")))?;
        let Ok(doc) = String::from_utf8(before.clone()) else { continue };
        let (fm, body) = frontmatter::parse(&doc);
        let Some(Value::List(old)) = fm.get("tags") else { continue };
        let Some(new) = f(old) else { continue };
        let new_doc =
            cardmeta::rewrite_tags(&doc, &new).map_err(|e| TagError::Failed(format!("{folder}/card.md: {e}")))?;
        let (new_fm, new_body) = frontmatter::parse(&new_doc);
        let others_same = fm.iter().all(|(n, v)| n == "tags" || new_fm.get(n) == Some(v));
        if new_body != body || new_fm.get("tags") != Some(&Value::List(new.clone())) || !others_same {
            return Err(TagError::Failed(format!(
                "internal: {folder}/card.md does not read back as intended; nothing saved"
            )));
        }
        let key = match fm.get("key") {
            Some(Value::Text(k)) => k.clone(),
            _ => String::new(),
        };
        out.push(CardEdit { path, bytes: new_doc.into_bytes(), who: CardRef { key, folder }, tags: new, before });
    }
    Ok(out)
}

/// Write `tags.toml` (from `tags`) and the edited cards, then rebuild; put everything back on failure.
fn commit(root: &Path, builder: &Builder, tags: &[(String, String)], cards: Vec<CardEdit>) -> Result<Written, TagError> {
    let existing = fs::read_to_string(root.join(FILE)).ok();
    let text = render(existing.as_deref(), tags);
    // The file must read back as the list we mean.
    let back: Option<Vec<(String, String)>> = text.parse::<toml::Table>().ok().and_then(|d| {
        let t = d.get("tags")?.as_table()?;
        Some(t.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or("\u{0}").to_string())).collect())
    });
    if back.as_deref() != Some(tags) {
        return Err(TagError::Failed("internal: tags.toml does not read back as intended; nothing saved".into()));
    }
    let mut files = vec![(root.join(FILE), text.into_bytes())];
    let mut changed = vec![];
    for c in cards {
        files.push((c.path, c.bytes));
        changed.push(c.who);
    }
    cardmeta::write_and_rebuild(root, builder, &files, &["bib".to_string()], false).map_err(TagError::Failed)?;
    Ok(Written { tags: list(root), changed })
}

fn guard(live: bool) -> Result<(), TagError> {
    if live {
        Err(TagError::Conflict(
            "an Ingest run is live; it rebuilds INDEX.md and library.bib too. Edit the tags when it has ended.".into(),
        ))
    } else {
        Ok(())
    }
}

/// Add a tag at the end of the list.
pub fn add(root: &Path, builder: &Builder, live: bool, name: &str, description: &str) -> Result<Written, TagError> {
    guard(live)?;
    let (name, description) = (name.trim(), description.trim());
    check_name(name)?;
    check_description(description)?;
    let mut tags = load_strict(root)?;
    if tags.iter().any(|(n, _)| n == name) {
        return Err(TagError::Conflict(format!("the tag '{name}' exists already")));
    }
    tags.push((name.to_string(), description.to_string()));
    commit(root, builder, &tags, vec![])
}

/// The new name an edit of the tag `name` that asks for `requested` gives it: a rename.
pub fn new_name<'a>(name: &str, requested: Option<&'a str>) -> Option<&'a str> {
    requested.map(str::trim).filter(|n| *n != name)
}

/// Change the description of a tag, rename it (every card using it is rewritten), or both.
pub fn update(
    root: &Path,
    builder: &Builder,
    live: bool,
    name: &str,
    requested: Option<&str>,
    description: Option<&str>,
) -> Result<Written, TagError> {
    guard(live)?;
    let (tags, cards) = plan_update(root, name, requested, description)?;
    commit(root, builder, &tags, cards)
}

/// What a rename of `name` to `new` would write, refused as `update` would refuse it.
pub fn preview_rename(root: &Path, live: bool, name: &str, new: &str) -> Result<Planned, TagError> {
    guard(live)?;
    if new_name(name, Some(new)).is_none() {
        return Err(TagError::Invalid(format!("'{name}' is the name of the tag already: nothing to rename")));
    }
    let (_, cards) = plan_update(root, name, Some(new), None)?;
    Ok(planned(root, cards))
}

/// What a removal of `name` would write, refused as `remove` would refuse it.
pub fn preview_remove(root: &Path, live: bool, name: &str) -> Result<Planned, TagError> {
    guard(live)?;
    let (_, cards) = plan_remove(root, name)?;
    Ok(planned(root, cards))
}

/// The tag list and the card edits of `update`.
fn plan_update(
    root: &Path,
    name: &str,
    requested: Option<&str>,
    description: Option<&str>,
) -> Result<Plan, TagError> {
    let mut tags = load_strict(root)?;
    let at = tags.iter().position(|(n, _)| n == name).ok_or(TagError::NotFound)?;
    if let Some(d) = description {
        let d = d.trim();
        check_description(d)?;
        tags[at].1 = d.to_string();
    }
    let mut cards = vec![];
    if let Some(new) = new_name(name, requested) {
        check_name(new)?;
        if tags.iter().any(|(n, _)| n == new) {
            return Err(TagError::Conflict(format!("the tag '{new}' exists already; a rename cannot merge two tags")));
        }
        tags[at].0 = new.to_string();
        cards = plan_cards(root, |old| {
            old.iter().any(|t| t == name).then(|| {
                let mut out: Vec<String> = vec![];
                for t in old {
                    let t = if t == name { new.to_string() } else { t.clone() };
                    if !out.contains(&t) {
                        out.push(t);
                    }
                }
                out
            })
        })?;
    }
    Ok((tags, cards))
}

/// Remove a tag from the list and strip it from every card that uses it. Refused (nothing written)
/// when a card would be left with no tag or the list would be empty.
pub fn remove(root: &Path, builder: &Builder, live: bool, name: &str) -> Result<Written, TagError> {
    guard(live)?;
    let (tags, cards) = plan_remove(root, name)?;
    commit(root, builder, &tags, cards)
}

/// The tag list and the card edits of `remove`.
fn plan_remove(root: &Path, name: &str) -> Result<Plan, TagError> {
    let mut tags = load_strict(root)?;
    let at = tags.iter().position(|(n, _)| n == name).ok_or(TagError::NotFound)?;
    if tags.len() == 1 {
        return Err(TagError::Conflict(format!(
            "'{name}' is the last tag of {FILE}; check.py rejects an empty tag list. Add another tag first."
        )));
    }
    tags.remove(at);
    let cards = plan_cards(root, |old| {
        old.iter().any(|t| t == name).then(|| old.iter().filter(|t| *t != name).cloned().collect())
    })?;
    let blocked: Vec<&str> = cards.iter().filter(|c| c.tags.is_empty()).map(|c| c.who.key.as_str()).collect();
    if !blocked.is_empty() {
        return Err(TagError::Conflict(format!(
            "'{name}' is the only tag of {}; check.py requires every card to have a tag. Tag them differently first. Nothing was written.",
            blocked.join(", ")
        )));
    }
    Ok((tags, cards))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_repo_tags_in_file_order() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let tags = load(root);
        assert_eq!(tags.first().map(|t| t.0.as_str()), Some("flash"));
        assert_eq!(tags.get(1).map(|t| t.0.as_str()), Some("pfas"));
        assert!(tags.iter().any(|t| t.0 == "thesis"));
    }

    #[test]
    fn missing_file_gives_no_tags() {
        assert!(load(Path::new("no-such-dir-for-tags")).is_empty());
    }

    fn pair(n: &str, d: &str) -> (String, String) {
        (n.to_string(), d.to_string())
    }

    #[test]
    fn render_keeps_the_header_and_escapes_descriptions() {
        let old = "# my header\n# line two\n[tags]\na = \"\"\n";
        let tags = vec![pair("a", "say \"hi\" \\ tab\t"), pair("b-2", "")];
        let text = render(Some(old), &tags);
        assert_eq!(text, "# my header\n# line two\n[tags]\na = \"say \\\"hi\\\" \\\\ tab\\t\"\nb-2 = \"\"\n");
        let doc = text.parse::<toml::Table>().unwrap();
        assert_eq!(doc["tags"]["a"].as_str(), Some("say \"hi\" \\ tab\t"));
        // no file yet: the default header; CRLF is kept
        assert!(render(None, &tags).starts_with("# The tag list:"));
        let crlf = render(Some("# h\r\n[tags]\r\n"), &tags);
        assert!(!crlf.replace("\r\n", "").contains('\n'));
    }

    #[test]
    fn names_and_descriptions_are_checked() {
        for ok in ["flash", "dose-per-pulse", "a1", "2d"] {
            assert!(is_kebab(ok), "{ok}");
        }
        for bad in ["", "Flash", "a_b", "-a", "a-", "a--b", "a b", "é"] {
            assert!(!is_kebab(bad), "{bad}");
        }
        assert!(check_description("fine, with: punctuation # and \"quotes\"").is_ok());
        assert!(check_description("two\nlines").is_err());
        assert!(check_description(&"x".repeat(MAX_DESCRIPTION + 1)).is_err());
    }
}
