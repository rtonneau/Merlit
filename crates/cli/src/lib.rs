//! The file-system side of the `literarthur` command: machine settings, issue files, the git
//! hook. The Dashboard server links this library, so the settings are parsed in one place. The
//! core (`literarthur-core`) stays pure and never comes here.

pub mod dedup;
pub mod flatten;
pub mod hooks;
pub mod issue;
pub mod page;
pub mod review;
pub mod settings;

use std::path::{Path, PathBuf};

/// The repository root: the nearest ancestor of `start` (itself included) that holds `papers/`
/// and `tags.toml`. None outside a LiterArthur checkout.
pub fn find_root(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|d| d.join("papers").is_dir() && d.join("tags.toml").is_file())
        .map(Path::to_path_buf)
}
