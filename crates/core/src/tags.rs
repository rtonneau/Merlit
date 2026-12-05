//! The tag list, read side: `tags.toml` at the repo root, a `[tags]` table of
//! `name = "description"` (check.py `load_tag_table`), and the cards that use each tag. Editing
//! the list (add, describe, rename, remove) is the server's.
//!
//! Entry points: [`load`] (the list in file order) and [`list`] (with the cards using each tag).

use serde::Serialize;

use crate::source::FileSource;

pub const FILE: &str = "tags.toml";

/// The (name, description) pairs in file order. Empty when the file is missing, not UTF-8 or
/// malformed (check.py reports why); a name that is not kebab-case is skipped.
pub fn load(src: &dyn FileSource) -> Vec<(String, String)> {
    let Some(text) = src.read_utf8(FILE) else { return vec![] };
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

/// A card that uses a tag.
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CardRef {
    pub key: String,
    pub folder: String,
}

#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[derive(Debug, Serialize)]
pub struct TagInfo {
    pub name: String,
    pub description: String,
    pub count: usize,
    pub cards: Vec<CardRef>,
}

/// Every tag of `tags.toml`, in file order, with the cards that use it.
pub fn list(src: &dyn FileSource) -> Vec<TagInfo> {
    let lib = crate::papers::scan(src);
    load(src)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemSource;

    #[test]
    fn missing_file_gives_no_tags() {
        assert!(load(&MemSource::new()).is_empty());
    }

    #[test]
    fn file_order_and_skipped_names() {
        let mut src = MemSource::new();
        src.insert(FILE, "# header\n[tags]\nzeta = \"last letter\"\nalpha = \"\"\nBad_Name = \"skipped\"\nn2 = 3\n");
        assert_eq!(
            load(&src),
            [("zeta".to_string(), "last letter".to_string()), ("alpha".into(), "".into()), ("n2".into(), "".into())]
        );
        // not UTF-8, malformed, or without a [tags] table: no tags
        for bad in [&b"[tags]\na = \"\xff\"\n"[..], b"[tags\n", b"a = \"b\"\n"] {
            src.insert(FILE, bad);
            assert!(load(&src).is_empty(), "{bad:?}");
        }
    }

    #[test]
    fn list_carries_the_cards_using_each_tag() {
        let src: MemSource = [
            (FILE, "[tags]\nflash = \"UHDR\"\npfas = \"\"\nunused = \"\"\n"),
            ("papers/a/card.md", "---\nkey: A_1\ntitle: A\ntags: [flash, pfas]\n---\n"),
            ("papers/b/card.md", "---\nkey: B_2\ntitle: B\ntags: flash\n---\n"),
        ]
        .into_iter()
        .collect();
        let l = list(&src);
        let row = |i: usize| (l[i].name.as_str(), l[i].count, l[i].cards.iter().map(|c| c.key.as_str()).collect::<Vec<_>>());
        assert_eq!(row(0), ("flash", 2, vec!["A_1", "B_2"]));
        assert_eq!(row(1), ("pfas", 1, vec!["A_1"]));
        assert_eq!(row(2), ("unused", 0, vec![]));
        assert_eq!(l[0].description, "UHDR");
    }
}
