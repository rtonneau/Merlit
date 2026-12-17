//! The data paths: what of a checkout's root is base content, not code (ADR 0016). The single list
//! that `merlit data migrate` copies out of an old checkout (and deletes there with
//! `--delete-sources`), and that the publication audit forbids at the root of the public
//! repository; `merlit data paths` (hidden) prints it.

/// The data paths, relative to the root of an old checkout (a Data root has the same layout). One
/// ending in `/` is a folder, every file below it; the others are single files. `env/` holds the
/// machine settings, `env/<MACHINE>/settings.toml`.
pub const DATA_PATHS: [&str; 16] = [
    "papers/",
    "issues/",
    "tasks/",
    "notes/",
    "synthesis/",
    "styles/",
    "tags.toml",
    "authors.toml",
    "collections.toml",
    "references.bib",
    "INDEX.md",
    "library.bib",
    "records.sql",
    "records.sqlite",
    "eval/semantic-questions.yaml",
    "env/",
];

/// Is `rel` (`/`-separated, below the root) a machine settings file, `env/<MACHINE>/settings.toml`?
pub fn is_settings(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    matches!(parts.as_slice(), [env, machine, file] if *env == crate::settings::ENV_DIR && !machine.is_empty() && *file == crate::settings::FILE_NAME)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_files_are_one_level_below_env() {
        assert!(is_settings("env/PC/settings.toml"));
        assert!(
            !is_settings("env/settings.toml")
                && !is_settings("env/PC/x/settings.toml")
                && !is_settings("env/PC/other.toml")
        );
    }
}
