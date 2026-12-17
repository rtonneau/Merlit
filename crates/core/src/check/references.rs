//! references.bib: the Listed references, their keys and the papers that took them over.

use std::collections::BTreeMap;

use super::{card_folders, Failure, Paths};
use crate::index;
use crate::references::{self, Found};
use crate::source::FileSource;

/// (errors, warnings) of references.bib: an invalid file, or a key a card also uses, is an error; a
/// reference with the DOI of a paper is a warning. No file, neither. `keys` is the card keys (as
/// [`super::check`] collected them).
pub fn references_problems(
    src: &dyn FileSource,
    paths: &Paths,
    keys: &BTreeMap<String, String>,
) -> (Vec<Failure>, Vec<String>) {
    let f = paths.show(references::FILE);
    let failure = |e: String| Failure::new(format!("{f}: {e}"), None, "references");
    let refs = match references::load(src) {
        Ok(r) => r,
        Err(errors) => return (errors.into_iter().map(failure).collect(), Vec::new()),
    };
    let errors = refs
        .list()
        .iter()
        .filter_map(|r| {
            keys.get(&r.key)
                .map(|folder| failure(format!("the key '{}' is also the key of the card in {folder}", r.key)))
        })
        .collect();
    // a card that does not read is reported by the check of its paper
    let cards = index::load_cards(src, &card_folders(src, paths)).unwrap_or_default();
    let papers = references::known_papers(&cards);
    let warnings = refs
        .known()
        .iter()
        .filter_map(|r| match references::find(&papers, r.doi.as_deref(), "", None)? {
            Found::Doi(p) => Some(format!(
                "{f}: '{}' has the DOI of the paper '{}': the paper is cited in its place, remove the Listed reference",
                r.key, p.key
            )),
            Found::Likely(_) => None,
        })
        .collect();
    (errors, warnings)
}
