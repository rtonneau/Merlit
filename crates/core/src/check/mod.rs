//! The base check (`merlit check`, formerly `tools/base/check.py`): validates the paper
//! folders and the other files of the base, reading them through a [`FileSource`].
//!
//! The layout is flat: every sub-folder of `papers/` is one paper folder. A card has no `topic:`
//! field: the first entry of its `tags:` is the paper's Primary tag (ADR 0007); every tag must be
//! one of `tags.toml`. Every `.lite.md` must carry page markers (`<!-- page N -->`, N = PDF page
//! index) in strictly increasing order; so must a paper's supplement text `<folder>.si.lite.md` (SI
//! PDF page index). A paper's `corrections.yaml` ([`crate::corrections`]) must parse and every
//! correction must hold: exactly (the texts equal the rebuild with the corrections) when the paper
//! has its local `assets/ocr.json` (`ocr.si.json` for the SI), which git does not track; else by a
//! heuristic on the committed text. A paper's `records.yaml` must parse and follow the schema
//! ([`crate::records`]), its pages being page markers of its texts, and a digitised record needs a
//! matching point in its `digitised/` file ([`crate::digitise`]). A paper's `figures.yaml`
//! ([`crate::figures`]) must parse and follow its schema, name images under `assets/`, pages that
//! are page markers and files under `digitised/`, and list only records that carry its export as
//! their `figure.file`. `INDEX.md` and `library.bib` must
//! equal a fresh build; so must `records.sql` and `records.sqlite` once the base has a
//! `records.yaml`. `authors.toml` must be valid ([`crate::authors::validate`]); an entry no card
//! lists is a warning. So must `collections.toml` when there is one ([`crate::collections`]); a paper
//! folder it names that does not exist is a warning. So must `references.bib` ([`crate::references`]): an
//! invalid file or a key a card uses is an error, a Listed reference with the DOI of a paper a warning. Every `tasks/*.md` and `issues/*.md` but README.md follows its README's
//! format; every `synthesis/*.md` but README.md is a synthesis page whose `[@...]` citations follow
//! synthesis/README.md. No OneDrive conflict copy of a file may be left.
//!
//! [`check`] returns every error as a [`Failure`]: its message (what check.py printed), the paper
//! folder it concerns (None when it is not about one paper) and its kind (what failed; the
//! `KIND_*` names are the mechanical ones `merlit tasks generate` repairs). Messages name files by
//! their path under the root as [`Paths`] spells them (check.py's resolved paths).
//!
//! What needs more than the files, git and the SQLite database, comes from an [`Env`].
//!
//! Where check.py stopped with a Python exception (a card, task or issue that is not UTF-8, a list
//! card key, a folder named like a `.md` file), this check reports an error and goes on.

mod collections;
mod corrections;
mod files;
mod generated;
mod paper;
mod references;
mod synthesis;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::Serialize;

use crate::frontmatter;
use crate::pytext::universal_newlines;
use crate::source::FileSource;

pub use collections::collections_problems;
pub use corrections::correction_errors;
pub use files::task_text_errors;
pub use generated::{authors_problems, load_authors};
pub use paper::valid_date;
pub use references::references_problems;

/// The folder of the papers, at the root.
pub const PAPERS_DIR: &str = "papers";
/// The folder of the agent tasks.
pub const TASKS_DIR: &str = "tasks";
/// The folder of the issues.
pub const ISSUES_DIR: &str = "issues";
/// The folder of the synthesis pages.
pub const SYNTHESIS_DIR: &str = "synthesis";

/// A required card field is missing (mechanical: an agent fills it from the paper).
pub const KIND_CARD_FIELD: &str = "card-field";
/// A card tag is not in tags.toml (mechanical).
pub const KIND_STALE_TAG: &str = "stale-tag";
/// corrections.yaml is valid but not applied to the text (mechanical: rebuild the text).
pub const KIND_CORRECTION_STALE: &str = "correction-stale";
/// A correction a human has to look at.
pub const KIND_CORRECTION: &str = "correction";

/// One error of the check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Failure {
    /// The message, as printed after `ERROR `.
    pub message: String,
    /// The paper folder it concerns; None when it is not about one paper.
    pub paper: Option<String>,
    /// What failed: `card-field`, `stale-tag`, `correction-stale`, `correction`, `card`, `lite`,
    /// `markers`, `records`, `figures`, `assets`, `layout`, `tags-list`, `task`, `issue`, `generated`,
    /// `authors`, `collections`, `references`, `synthesis` or `tracked`.
    pub kind: &'static str,
}

impl Failure {
    pub fn new(message: impl Into<String>, paper: Option<&str>, kind: &'static str) -> Failure {
        Failure { message: message.into(), paper: paper.map(str::to_string), kind }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// The outcome of [`check`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Report {
    pub errors: Vec<Failure>,
    /// The number of paper folders (every sub-folder of `papers/`).
    pub papers: usize,
    /// The warnings (an authors.toml entry no card lists, a paper of collections.toml that does not exist, a Listed
    /// reference that became a paper).
    pub warnings: Vec<String>,
}

/// What the check needs beyond the files: this machine's name and the records database (SQLite).
pub trait Env {
    /// This machine's name, which OneDrive puts in the name of a conflict copy.
    fn machine_name(&self) -> String;
    /// The text of `records.sql` of a fresh build of the records database; None when the build
    /// stops on an error (a records.yaml or authors.toml error, reported by their own checks).
    fn fresh_records_sql(&self) -> Option<String>;
    /// The `records.sql` text of the bytes of a `records.sqlite`, or why it is not a database the
    /// schema reads.
    fn sqlite_dump(&self, data: &[u8]) -> Result<String, String>;
}

/// How messages spell a path under the root, and the platform rules check.py followed: Python's
/// resolved root path, the platform's separator, and on Windows case-insensitive sorting and
/// glob matching of names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    root: String,
    sep: char,
    windows: bool,
}

impl Paths {
    /// `root` as it is printed (the resolved root path), `sep` the separator of the platform and
    /// `windows` whether names sort and match case-insensitively.
    pub fn new(root: impl Into<String>, sep: char, windows: bool) -> Paths {
        Paths { root: root.into(), sep, windows }
    }

    /// The path `rel` (parts joined with `/`) under the root, as check.py printed it.
    pub fn show(&self, rel: &str) -> String {
        if rel.is_empty() {
            return self.root.clone();
        }
        let rel: String = rel.chars().map(|c| if c == '/' { self.sep } else { c }).collect();
        if self.root.ends_with(self.sep) {
            format!("{}{rel}", self.root)
        } else {
            format!("{}{}{rel}", self.root, self.sep)
        }
    }

    /// Sort names of one folder as Python sorted their paths (case-insensitively on Windows).
    pub fn sort(&self, names: &mut [String]) {
        if self.windows {
            names.sort_by_cached_key(|n| (n.to_lowercase(), n.clone()));
        } else {
            names.sort();
        }
    }

    /// Does the name match the glob `*<suffix>` (case-insensitively on Windows, as pathlib)?
    pub fn glob(&self, name: &str, suffix: &str) -> bool {
        if self.windows {
            name.to_lowercase().ends_with(&suffix.to_lowercase())
        } else {
            name.ends_with(suffix)
        }
    }
}

/// A file as `Path.read_text(encoding="utf-8")` read it: strict UTF-8, universal newlines. Err is
/// the reason it does not read (where Python raised).
pub(crate) fn read_py(src: &dyn FileSource, rel: &str) -> Result<String, String> {
    let bytes = src.read(rel).map_err(|e| format!("cannot read it ({e})"))?;
    String::from_utf8(bytes).map(|t| universal_newlines(&t)).map_err(|_| "not UTF-8 text".to_string())
}

/// The sorted names of the entries of the folder `rel` that match the glob `*<suffix>`.
pub(crate) fn glob(src: &dyn FileSource, paths: &Paths, rel: &str, suffix: &str) -> Vec<String> {
    let mut names: Vec<String> =
        src.list_dir(rel).unwrap_or_default().into_iter().filter(|n| paths.glob(n, suffix)).collect();
    paths.sort(&mut names);
    names
}

/// The paper folders: every sub-folder of `papers/`, sorted.
pub fn paper_folders(src: &dyn FileSource, paths: &Paths) -> Vec<String> {
    let mut folders: Vec<String> = src
        .list_dir(PAPERS_DIR)
        .unwrap_or_default()
        .into_iter()
        .filter(|d| src.is_dir(&format!("{PAPERS_DIR}/{d}")))
        .collect();
    paths.sort(&mut folders);
    folders
}

/// The paper folders holding a `card.md`, sorted as Python sorted the `papers/*/card.md` paths.
pub fn card_folders(src: &dyn FileSource, paths: &Paths) -> Vec<String> {
    let mut folders: Vec<String> = src
        .list_dir(PAPERS_DIR)
        .unwrap_or_default()
        .into_iter()
        .filter(|d| src.is_file(&format!("{PAPERS_DIR}/{d}/card.md")))
        .collect();
    paths.sort(&mut folders);
    folders
}

/// The allowed tag names of `tags.toml`, in file order, or why the list is unusable (check.py
/// `load_tag_table`: a missing file, malformed TOML, no `[tags]` table, a name that is
/// not kebab-case or a description that is not a string).
pub fn load_tag_table(src: &dyn FileSource, paths: &Paths) -> Result<Vec<String>, String> {
    let f = paths.show(crate::tags::FILE);
    if !src.is_file(crate::tags::FILE) {
        return Err(format!("{f}: no tag list found"));
    }
    let text = src
        .read(crate::tags::FILE)
        .map_err(|e| e.to_string())
        .and_then(|b| String::from_utf8(b).map_err(|e| e.to_string()))
        .and_then(|t| universal_newlines(&t).parse::<toml::Table>().map_err(|e| e.message().to_string()))
        .map_err(|e| format!("{f}: not valid TOML ({e})"))?;
    let table = match text.get("tags").and_then(toml::Value::as_table) {
        // an empty table is valid: a new Data root (`merlit data init`) has no tag yet
        Some(t) => t,
        None => return Err(format!("{f}: needs a [tags] table")),
    };
    for (name, desc) in table {
        if !crate::tags::is_kebab(name) {
            return Err(format!("{f}: tag '{name}' is not kebab-case (lowercase letters, digits, hyphens)"));
        }
        if !desc.is_str() {
            return Err(format!("{f}: the description of tag '{name}' must be a string"));
        }
    }
    Ok(table.keys().cloned().collect())
}

/// check.py `paper_by_key`: the folder of `papers/` that `paper` names, as a folder name or a card
/// key; None when none does.
pub fn paper_by_key(src: &dyn FileSource, paths: &Paths, paper: &str) -> Option<String> {
    if src.is_dir(&format!("{PAPERS_DIR}/{paper}")) {
        return Some(paper.to_string());
    }
    card_folders(src, paths).into_iter().find(|folder| {
        let text = src.read_text(&format!("{PAPERS_DIR}/{folder}/card.md")).map(|t| universal_newlines(&t)).unwrap_or_default();
        matches!(frontmatter::parse_check(&text).and_then(|fm| fm.get("key").cloned()), Some(frontmatter::Value::Text(k)) if k == paper)
    })
}

/// Run every check of the base, in check.py's order: the tag list, the layout, each paper folder
/// (card, texts and their page markers, supplement, corrections, records, assets), the tasks, the
/// issues, the generated files, authors.toml, collections.toml, the records database, the synthesis pages and the
/// OneDrive conflict copies.
pub fn check(src: &dyn FileSource, env: &dyn Env, paths: &Paths) -> Report {
    let mut errors = Vec::new();
    let tags_ok: BTreeSet<String> = match load_tag_table(src, paths) {
        Ok(names) => names.into_iter().collect(),
        Err(e) => {
            errors.push(Failure::new(e, None, "tags-list"));
            BTreeSet::new()
        }
    };
    errors.extend(files::layout_errors(src, paths));
    let folders = if src.is_dir(PAPERS_DIR) { paper_folders(src, paths) } else { Vec::new() };
    // card key -> paper folder (the first card with that key)
    let mut keys: BTreeMap<String, String> = BTreeMap::new();
    for folder in &folders {
        errors.extend(paper::paper_errors(src, paths, folder, &tags_ok, &mut keys));
    }
    errors.extend(files::task_errors(src, paths));
    errors.extend(files::issue_errors(src, paths));
    errors.extend(generated::generated_errors(src, paths));
    let (author_errors, mut warnings) = authors_problems(src, paths);
    errors.extend(author_errors);
    let (collection_errors, missing_papers) = collections_problems(src, paths);
    errors.extend(collection_errors);
    warnings.extend(missing_papers);
    let (reference_errors, taken_over) = references_problems(src, paths, &keys);
    errors.extend(reference_errors);
    warnings.extend(taken_over);
    errors.extend(generated::records_db_errors(src, env, paths));
    errors.extend(synthesis::synthesis_errors(src, paths, &keys, &tags_ok));
    let mut machines = vec![env.machine_name()];
    machines.extend(src.list_dir("env").unwrap_or_default().into_iter().filter(|m| src.is_dir(&format!("env/{m}"))));
    errors.extend(files::conflict_errors(src, paths, &machines));
    Report { errors, papers: folders.len(), warnings }
}

#[cfg(test)]
mod tests;
