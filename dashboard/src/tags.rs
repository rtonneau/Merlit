//! The tag list: `tags.toml` at the repo root, a `[tags]` table of `name = "description"` (check.py `load_tag_table`).

use std::fs;
use std::path::Path;

pub const FILE: &str = "tags.toml";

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

fn is_kebab(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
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
}
