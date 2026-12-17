//! `merlit data init|update|migrate`: make a Data root, refresh its template files, or move an
//! old checkout's base into one (ADR 0016).
//!
//! The content agents' instructions are templates of the software repository
//! (`templates/data-root/`), embedded here: [`TEMPLATES`] lists them with their path in a Data root.
//! `init` makes a new Data root (the templates, `papers/`, `notes/`, `env/`, an empty `tags.toml` and
//! `authors.toml`, the generated files) and names it in the User config. `update` rewrites only the
//! template files of an existing Data root, found by its marker `.merlit-data.toml`, and lists what
//! changed; any other file is left alone. `migrate` ([`migrate`]) copies the data paths
//! ([`paths::DATA_PATHS`]) of an old checkout and its PDF store into a Data root.

use std::io::Write;
use std::path::Path;

use crate::{build, dataroot};

pub mod migrate;
pub mod paths;

/// The marker of a Data root: its presence names a folder as one, its `format` the layout.
pub const MARKER: &str = ".merlit-data.toml";
/// The marker format this build writes and reads.
pub const FORMAT: i64 = 1;

/// The template files: (path in the Data root, text). The test `templates_lists_every_file` keeps the list whole.
pub const TEMPLATES: [(&str, &str); 8] = [
    (MARKER, include_str!("../../../templates/data-root/.merlit-data.toml")),
    ("AGENTS.md", include_str!("../../../templates/data-root/AGENTS.md")),
    ("CLAUDE.md", include_str!("../../../templates/data-root/CLAUDE.md")),
    ("tasks/README.md", include_str!("../../../templates/data-root/tasks/README.md")),
    ("issues/README.md", include_str!("../../../templates/data-root/issues/README.md")),
    ("synthesis/README.md", include_str!("../../../templates/data-root/synthesis/README.md")),
    (
        ".claude/skills/ingest-papers/SKILL.md",
        include_str!("../../../templates/data-root/.claude/skills/ingest-papers/SKILL.md"),
    ),
    (
        ".claude/skills/review-draft/SKILL.md",
        include_str!("../../../templates/data-root/.claude/skills/review-draft/SKILL.md"),
    ),
];

/// The folders of a new Data root besides those the templates make.
const FOLDERS: [&str; 3] = ["papers", "notes", "env"];

const TAGS_TOML: &str = "# The tag list: one `name = \"description\"` per tag. Cards may only use these tags.
# Names are kebab-case; a description may be \"\". Edit here or in the Dashboard Tags view.
[tags]
";

const AUTHORS_TOML: &str = "# Author details: one [\"Surname I.\"] table per author, the name as the cards write it.
# Fields (all optional): full_name, orcid, orcid_source, affiliation, affiliation_source, email.
# *_source is crossref, openalex or manual. Edit here or in the Dashboard Authors view;
# `merlit build db` copies full_name, orcid, affiliation and email into records.sql.
";

/// What [`install_templates`] did to one template file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Created,
    Updated,
}

/// Write every template into `root`, leaving a file that already holds the template text alone.
/// Returns the files it created or rewrote, in [`TEMPLATES`] order.
pub fn install_templates(root: &Path) -> Result<Vec<(&'static str, Change)>, String> {
    let mut changed = Vec::new();
    for (rel, text) in TEMPLATES {
        let path = crate::tasks::changes::join_rel(root, rel);
        let change = match std::fs::read(&path) {
            Ok(old) if old == text.as_bytes() => continue,
            Ok(_) => Change::Updated,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Change::Created,
            Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        }
        std::fs::write(&path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        changed.push((rel, change));
    }
    Ok(changed)
}

/// The `format` of the marker of the Data root `root`; Err when it has none or it is unreadable.
pub(crate) fn marker_format(root: &Path) -> Result<i64, String> {
    let path = root.join(MARKER);
    let text = std::fs::read_to_string(&path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!("{} is not a Data root: it has no {MARKER} (`merlit data init <path>` makes one)", root.display())
        } else {
            format!("cannot read {}: {e}", path.display())
        }
    })?;
    let table: toml::Table = text.parse().map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    table
        .get("format")
        .and_then(|v| v.as_integer())
        .ok_or_else(|| format!("{} has no integer `format`", path.display()))
}

/// `merlit data init <path>`: make the Data root `path` (a missing or empty folder), build its
/// generated files and name it in the User config. Prints each file it created.
pub fn init(path: &Path, out: &mut dyn Write) -> Result<(), String> {
    let root = std::path::absolute(path).map_err(|e| format!("cannot make {} absolute: {e}", path.display()))?;
    if root.join(MARKER).exists() {
        return Err(format!(
            "{} is already a Data root (`merlit data update` refreshes its template files)",
            root.display()
        ));
    }
    if root.exists()
        && std::fs::read_dir(&root).map_err(|e| format!("cannot read {}: {e}", root.display()))?.next().is_some()
    {
        return Err(format!(
            "{} is not empty: `data init` makes a new Data root in a missing or empty folder",
            root.display()
        ));
    }
    let io = |e: std::io::Error| format!("cannot write below {}: {e}", root.display());
    std::fs::create_dir_all(&root).map_err(io)?;
    let mut created: Vec<String> = install_templates(&root)?.into_iter().map(|(rel, _)| rel.to_string()).collect();
    for dir in FOLDERS {
        std::fs::create_dir_all(root.join(dir)).map_err(io)?;
        created.push(format!("{dir}/"));
    }
    for (name, text) in [("tags.toml", TAGS_TOML), ("authors.toml", AUTHORS_TOML)] {
        std::fs::write(root.join(name), text).map_err(io)?;
        created.push(name.to_string());
    }
    // the generated files of an empty base: what `check` compares with a fresh build
    let mut sink = Vec::new();
    for (name, code) in [
        ("INDEX.md", build::index::run(&root, &mut sink, &mut std::io::sink())),
        ("library.bib", build::bib::run(&root, None, &mut sink, &mut std::io::sink())),
        ("records.sql and records.sqlite", build::db::run(&root, &mut sink)),
    ] {
        if code != 0 {
            return Err(format!(
                "cannot build {name} in {}: {}",
                root.display(),
                String::from_utf8_lossy(&sink).trim()
            ));
        }
    }
    created.extend(["INDEX.md", "library.bib", "records.sql", "records.sqlite"].map(String::from));
    let named = dataroot::set_data_root(&root)?;
    let _ = writeln!(out, "Data root {}", named.display());
    for file in &created {
        let _ = writeln!(out, "created {file}");
    }
    let _ = writeln!(out, "data_root = {} (in {})", named.display(), dataroot::config_path()?.display());
    Ok(())
}

/// `merlit data update`: rewrite the template files of the Data root `root` that differ from
/// the embedded ones, and list them. No other file is touched.
pub fn update(root: &Path, out: &mut dyn Write) -> Result<(), String> {
    let format = marker_format(root)?;
    if format != FORMAT {
        return Err(format!(
            "{} has format {format}, this build reads format {FORMAT}: install the newer `merlit` to update it",
            root.join(MARKER).display()
        ));
    }
    let changed = install_templates(root)?;
    for (rel, change) in &changed {
        let word = if *change == Change::Created { "created" } else { "updated" };
        let _ = writeln!(out, "{word} {rel}");
    }
    if changed.is_empty() {
        let _ = writeln!(out, "template files are up to date in {}", root.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_lists_every_file() {
        fn walk(dir: &Path, rel: &str, out: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let name = format!("{rel}{}", e.file_name().to_string_lossy());
                if e.file_type().unwrap().is_dir() {
                    walk(&e.path(), &format!("{name}/"), out);
                } else {
                    out.push(name);
                }
            }
        }
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../templates/data-root");
        let mut on_disk = Vec::new();
        walk(&dir, "", &mut on_disk);
        on_disk.sort();
        let mut listed: Vec<String> = TEMPLATES.iter().map(|(p, _)| p.to_string()).collect();
        listed.sort();
        assert_eq!(on_disk, listed);
    }
}
