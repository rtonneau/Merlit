//! collections.toml: the Collections and the paper folders they name.

use super::{paper_folders, Failure, Paths};
use crate::collections::{self, Content};
use crate::source::FileSource;

/// (errors, warnings) of collections.toml: an invalid file is an error, a paper folder that does not
/// exist is a warning. No file, neither.
pub fn collections_problems(src: &dyn FileSource, paths: &Paths) -> (Vec<Failure>, Vec<String>) {
    let f = paths.show(collections::FILE);
    let collections = match collections::load(src) {
        Ok(c) => c,
        Err(errors) => {
            return (
                errors.into_iter().map(|e| Failure::new(format!("{f}: {e}"), None, "collections")).collect(),
                Vec::new(),
            )
        }
    };
    let folders = paper_folders(src, paths);
    let mut warnings = Vec::new();
    for c in collections.list() {
        if let Content::Papers(papers) = &c.content {
            warnings.extend(
                papers
                    .iter()
                    .filter(|p| !folders.contains(p))
                    .map(|p| format!("{f}: collection '{}': no paper folder '{p}'", c.name)),
            );
        }
    }
    (Vec::new(), warnings)
}
