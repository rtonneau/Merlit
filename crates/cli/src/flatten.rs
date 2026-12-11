//! `literarthur flatten`: flatten the LiterArthur base, `<TOPIC>/<folder>/` becomes `papers/<folder>/`
//! (the one-time migration `tools/base/flatten.py` did; same moves, same report, same manifest).
//!
//! Two trees are flattened the same way:
//!
//! - the repository (ROOT): each paper folder moves with `git mv` (a plain rename when ROOT is not
//!   a git work tree or the folder holds nothing tracked); the old per-topic `INDEX.md` files are
//!   removed (git history keeps them) and an interim root `INDEX.md` is written from the cards,
//!   until `literarthur build index` generates the real one;
//! - the PDF store (STORE, default: `pdf_store` of the machine settings): each paper folder is
//!   renamed to `papers/<folder>/` under the store root.
//!
//! Both phases look at what exists now, so a run is safe to repeat: a tree that is already flat has
//! nothing left to move. A move whose destination exists is a conflict: nothing is moved at all.
//!
//! Every executed move is written to a manifest (JSON, paths relative to the repository / to the
//! store, so it never holds the store's own path). `--reverse` reads a manifest and moves the store
//! folders back; repo moves are undone with git. Store paths are printed as `<pdf_store>/...`,
//! never as the real path. Exit 0 when done, 1 on a conflict or failed move, 2 on a usage error.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use literarthur_core::frontmatter::{self, Value};
use serde_json::Value as Json;

use crate::settings;

pub const PAPERS_DIR: &str = "papers";
pub const STORE_LABEL: &str = "<pdf_store>";
pub const LEGACY_TOPICS: [&str; 2] = ["UHDR", "PFAS"];
const INDEX_NAME: &str = "INDEX.md";
/// A folder another process briefly holds open (indexer, antivirus, preview) refuses to move or
/// delete on Windows; try a few times before giving up.
const RETRIES: usize = 3;
const RETRY_WAIT: Duration = Duration::from_millis(500);

/// Why a run stopped: a usage error (exit 2) or a conflict / failed move (exit 1).
#[derive(Debug, PartialEq)]
pub enum Error {
    Usage(String),
    Failed(String),
}

type Fail = String;

pub struct Options {
    pub root: PathBuf,
    pub store: Option<PathBuf>,
    pub topics: Vec<String>,
    pub skip_repo: bool,
    pub skip_store: bool,
    pub dry_run: bool,
    pub manifest: Option<PathBuf>,
    pub reverse: Option<PathBuf>,
}

/// A rename of one folder.
pub type RenameFn = Box<dyn Fn(&Path, &Path) -> io::Result<()>>;

/// The one thing a test replaces: the rename (and how long a refused one waits before the retry).
pub struct Mover {
    pub rename: RenameFn,
    pub retry_wait: Duration,
}

impl Mover {
    /// A plain rename on one volume; never a copy, so a refused move cannot leave a duplicate.
    pub fn real() -> Mover {
        Mover { rename: Box::new(|a, b| std::fs::rename(a, b)), retry_wait: RETRY_WAIT }
    }

    fn rename(&self, src: &Path, dst: &Path) -> io::Result<()> {
        if dst.exists() {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "destination exists"));
        }
        (self.rename)(src, dst)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Repo,
    Store,
}

impl Kind {
    fn name(self) -> &'static str {
        if self == Kind::Repo {
            "repo"
        } else {
            "store"
        }
    }
}

type Move = (String, String);

#[derive(Clone)]
struct Done {
    kind: Kind,
    src: String,
    dst: String,
}

fn rel_path(base: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(base.to_path_buf(), |p, part| p.join(part))
}

/// How a path is shown: store paths never reveal the store's real location.
fn label(kind: Kind, rel: &str) -> String {
    if kind == Kind::Store {
        format!("{STORE_LABEL}/{rel}")
    } else {
        rel.to_string()
    }
}

/// The reason of an OS error as Python's `strerror` has it ("Access is denied", no "(os error 5)").
fn strerror(e: &io::Error) -> String {
    let text = e.to_string();
    text.split(" (os error").next().unwrap_or(&text).trim_end_matches('.').to_string()
}

fn git(root: &Path, args: &[&str]) -> io::Result<std::process::Output> {
    Command::new("git").arg("-C").arg(root).args(args).output()
}

fn in_git(root: &Path) -> bool {
    git(root, &["rev-parse", "--is-inside-work-tree"])
        .is_ok_and(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == "true")
}

fn is_tracked(root: &Path, rel: &str) -> bool {
    git(root, &["ls-files", "--", rel]).is_ok_and(|o| o.status.success() && !String::from_utf8_lossy(&o.stdout).trim().is_empty())
}

fn stderr_of(o: &std::process::Output) -> String {
    String::from_utf8_lossy(&o.stderr).trim().to_string()
}

/// Sorted as Python's `sorted(Path.iterdir())` does: case-insensitively on Windows.
fn sort_key(name: &str) -> String {
    if cfg!(windows) {
        name.to_lowercase()
    } else {
        name.to_string()
    }
}

/// The (src, dst) relative pairs of a tree, and the files left in place.
fn plan_moves(base: &Path, topics: &[String]) -> (Vec<Move>, Vec<String>) {
    let (mut moves, mut loose) = (Vec::new(), Vec::new());
    for topic in topics {
        let Ok(rd) = std::fs::read_dir(base.join(topic)) else { continue };
        let mut entries: Vec<(String, bool)> =
            rd.filter_map(|e| e.ok()).map(|e| (e.file_name().to_string_lossy().into_owned(), e.path().is_dir())).collect();
        entries.sort_by_key(|(n, _)| sort_key(n));
        for (name, is_dir) in entries {
            if is_dir {
                moves.push((format!("{topic}/{name}"), format!("{PAPERS_DIR}/{name}")));
            } else if name != INDEX_NAME {
                loose.push(format!("{topic}/{name}"));
            }
        }
    }
    (moves, loose)
}

/// Messages for destinations that would collide; empty when the plan is safe.
fn conflicts(kind: Kind, base: &Path, moves: &[Move]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen: Vec<(&str, &str)> = Vec::new();
    for (src, dst) in moves {
        if let Some((_, earlier)) = seen.iter().find(|(d, _)| d == dst) {
            out.push(format!("{} and {} both map to {}", label(kind, src), label(kind, earlier), label(kind, dst)));
        }
        seen.retain(|(d, _)| d != dst);
        seen.push((dst, src));
        if rel_path(base, dst).exists() {
            out.push(format!("{} already exists (from {})", label(kind, dst), label(kind, src)));
        }
    }
    out
}

enum MoveError {
    Flat(String),
    Io(io::Error),
}

fn move_repo(mover: &Mover, root: &Path, src: &str, dst: &str, use_git: bool) -> Result<(), MoveError> {
    if use_git && is_tracked(root, src) {
        let r = git(root, &["mv", src, dst]).map_err(MoveError::Io)?;
        if !r.status.success() {
            return Err(MoveError::Flat(format!("git mv {src} {dst} failed: {}", stderr_of(&r))));
        }
        Ok(())
    } else {
        mover.rename(&rel_path(root, src), &rel_path(root, dst)).map_err(MoveError::Io)
    }
}

/// Move one folder; any failure is a message that never shows the store path.
fn run_move(mover: &Mover, kind: Kind, root: &Path, base: &Path, src: &str, dst: &str, use_git: bool) -> Result<(), Fail> {
    for attempt in 0..RETRIES {
        let r = if kind == Kind::Repo {
            move_repo(mover, root, src, dst, use_git)
        } else {
            mover.rename(&rel_path(base, src), &rel_path(base, dst)).map_err(MoveError::Io)
        };
        let e = match r {
            Ok(()) => return Ok(()),
            Err(e) => e,
        };
        if attempt < RETRIES - 1 && rel_path(base, src).exists() {
            std::thread::sleep(mover.retry_wait);
            continue;
        }
        return Err(match e {
            MoveError::Flat(m) => m,
            MoveError::Io(e) => format!("cannot move {} -> {}: {}", label(kind, src), label(kind, dst), strerror(&e)),
        });
    }
    unreachable!("the last attempt returns")
}

/// Move back what a failed run already moved; return the moves that could not be undone.
fn undo_moves(mover: &Mover, root: &Path, bases: &[(Kind, PathBuf)], done: &[Done]) -> Vec<Done> {
    let use_git = in_git(root);
    let mut left = Vec::new();
    for m in done.iter().rev() {
        let base = &bases.iter().find(|(k, _)| *k == m.kind).expect("a base per kind").1;
        if run_move(mover, m.kind, root, base, &m.dst, &m.src, use_git && m.kind == Kind::Repo).is_err() {
            left.push(m.clone());
        }
    }
    left.reverse();
    left
}

fn remove_old_indexes(root: &Path, topics: &[String], use_git: bool) -> Result<(), Fail> {
    for topic in topics {
        let rel = format!("{topic}/{INDEX_NAME}");
        let path = rel_path(root, &rel);
        if !path.is_file() {
            continue;
        }
        if use_git && is_tracked(root, &rel) {
            let r = git(root, &["rm", "-q", "-f", "--", &rel]).map_err(|e| strerror(&e))?;
            if !r.status.success() {
                return Err(format!("git rm {rel} failed: {}", stderr_of(&r)));
            }
        } else {
            std::fs::remove_file(&path).map_err(|e| strerror(&e))?;
        }
    }
    Ok(())
}

/// Python's `str()` of a frontmatter value.
fn py_str(v: Option<&Value>) -> String {
    match v {
        None => String::new(),
        Some(Value::Text(s)) => s.clone(),
        Some(Value::List(items)) => format!("[{}]", items.iter().map(|s| py_repr(s)).collect::<Vec<_>>().join(", ")),
    }
}

fn py_repr(s: &str) -> String {
    if s.contains('\'') && !s.contains('"') {
        format!("\"{s}\"")
    } else {
        format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
    }
}

/// The interim root INDEX.md, from the cards.
pub fn interim_index_text(root: &Path) -> String {
    let mut cards: Vec<PathBuf> = std::fs::read_dir(root.join(PAPERS_DIR))
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path().join("card.md")).filter(|p| p.is_file()).collect())
        .unwrap_or_default();
    cards.sort_by_key(|p| sort_key(&p.to_string_lossy()));
    let mut rows: Vec<[String; 6]> = Vec::new();
    for card in &cards {
        let Ok(bytes) = std::fs::read(card) else { continue };
        let (fm, _) = frontmatter::parse(&String::from_utf8_lossy(&bytes));
        let tags = match fm.get("tags") {
            Some(Value::List(items)) => items.join(", "),
            other => py_str(other),
        };
        let folder = card.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned();
        rows.push([
            py_str(fm.get("year")),
            py_str(fm.get("key")),
            py_str(fm.get("title")).replace('|', "\\|"),
            py_str(fm.get("topic")),
            tags,
            folder,
        ]);
    }
    rows.sort_by(|a, b| (&a[0], &a[1]).cmp(&(&b[0], &b[1])));
    let mut lines: Vec<String> = [
        "# Paper index",
        "",
        "One row per paper, sorted by year then key. Interim index written by",
        "`literarthur flatten` from the cards; the generated index",
        "(`literarthur build index`) replaces it.",
        "",
        "| Key | Year | Title | Topic | Tags | Card |",
        "|---|---|---|---|---|---|",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for [year, key, title, topic, tags, folder] in rows {
        lines.push(format!("| [@{key}] | {year} | {title} | {topic} | {tags} | [{folder}]({PAPERS_DIR}/{folder}/card.md) |"));
    }
    lines.join("\n") + "\n"
}

fn write_interim_index(root: &Path) -> Result<(), Fail> {
    let path = root.join(INDEX_NAME);
    if path.exists() {
        return Ok(());
    }
    std::fs::write(&path, interim_index_text(root).as_bytes()).map_err(|e| strerror(&e))
}

/// Remove a directory that a move left empty; leave it alone if anything is in it.
fn rmdir_if_empty(mover: &Mover, path: &Path) {
    for _ in 0..RETRIES {
        match std::fs::remove_dir(path) {
            Ok(()) => return,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return,
            Err(_) => {
                if !path.is_dir() || std::fs::read_dir(path).is_ok_and(|mut rd| rd.next().is_some()) {
                    return;
                }
                std::thread::sleep(mover.retry_wait); // empty but refused: held open for a moment
            }
        }
    }
}

/// `json.dumps(s)` with its default `ensure_ascii`.
fn json_str(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 || (c as u32) >= 0x80 => {
                let mut units = [0u16; 2];
                for u in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{u:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The manifest text, as `json.dumps(data, indent=2) + "\n"` wrote it.
fn manifest_text(created: &str, moves: &[Done]) -> String {
    let mut out = format!("{{\n  \"version\": 1,\n  \"created\": {},\n  \"moves\": ", json_str(created));
    if moves.is_empty() {
        out.push_str("[]");
    } else {
        out.push_str("[\n");
        let items: Vec<String> = moves
            .iter()
            .map(|m| {
                format!(
                    "    {{\n      \"kind\": {},\n      \"src\": {},\n      \"dst\": {}\n    }}",
                    json_str(m.kind.name()),
                    json_str(&m.src),
                    json_str(&m.dst)
                )
            })
            .collect();
        out.push_str(&items.join(",\n"));
        out.push_str("\n  ]");
    }
    out.push_str("\n}\n");
    out
}

fn write_manifest(path: &Path, moves: &[Done]) -> Result<(), Fail> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| strerror(&e))?;
    }
    let created = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
    std::fs::write(path, manifest_text(&created, moves).as_bytes()).map_err(|e| strerror(&e))
}

fn default_manifest(root: &Path) -> PathBuf {
    crate::dataroot::state_path(root, &format!("flatten-manifest-{}.json", chrono::Utc::now().format("%Y%m%dT%H%M%SZ")))
}

fn do_flatten(o: &Options, mover: &Mover, out: &mut dyn FnMut(&str)) -> Result<(), Fail> {
    let root = std::path::absolute(&o.root).map_err(|e| strerror(&e))?;
    let (repo, store_too) = (!o.skip_repo, !o.skip_store);
    let topics = &o.topics;
    let mut plans: Vec<(Kind, PathBuf, Vec<Move>)> = Vec::new();
    let mut loose_all: Vec<(Kind, String)> = Vec::new();
    if repo {
        let (moves, loose) = plan_moves(&root, topics);
        plans.push((Kind::Repo, root.clone(), moves));
        loose_all.extend(loose.into_iter().map(|p| (Kind::Repo, p)));
    }
    if store_too {
        let store = o.store.clone().expect("a store when the store is flattened");
        let (moves, loose) = plan_moves(&store, topics);
        plans.push((Kind::Store, store, moves));
        loose_all.extend(loose.into_iter().map(|p| (Kind::Store, p)));
    }

    let problems: Vec<String> = plans.iter().flat_map(|(kind, base, moves)| conflicts(*kind, base, moves)).collect();
    if !problems.is_empty() {
        return Err(format!("conflicts, nothing moved:\n  {}", problems.join("\n  ")));
    }

    let (mut old_indexes, mut new_index) = (Vec::new(), false);
    if repo {
        old_indexes = topics.iter().map(|t| format!("{t}/{INDEX_NAME}")).filter(|rel| rel_path(&root, rel).is_file()).collect();
        let repo_moves = &plans.iter().find(|(k, _, _)| *k == Kind::Repo).expect("the repo plan").2;
        new_index = (!repo_moves.is_empty() || !old_indexes.is_empty()) && !root.join(INDEX_NAME).exists();
    }

    let prefix = if o.dry_run { "dry-run: " } else { "" };
    for (kind, _, moves) in &plans {
        if moves.is_empty() {
            out(&format!("{prefix}{}: nothing to move", kind.name()));
        }
        for (src, dst) in moves {
            out(&format!("{prefix}{:<5} {} -> {}", kind.name(), label(*kind, src), label(*kind, dst)));
        }
    }
    for rel in &old_indexes {
        out(&format!("{prefix}repo  remove {rel}"));
    }
    if new_index {
        out(&format!("{prefix}repo  write {INDEX_NAME} (interim index from the cards)"));
    }
    for (kind, p) in &loose_all {
        out(&format!("{prefix}{}: leaving {} in place (not a paper folder)", kind.name(), label(*kind, p)));
    }
    let count = |k: Kind| plans.iter().find(|(kind, _, _)| *kind == k).map_or(0, |(_, _, m)| m.len());
    out(&format!(
        "{prefix}{} repo move(s), {} store move(s){}",
        count(Kind::Repo),
        count(Kind::Store),
        if o.dry_run { "; nothing changed" } else { "" }
    ));
    if o.dry_run {
        return Ok(());
    }

    let mut done: Vec<Done> = Vec::new();
    let manifest = o.manifest.clone().unwrap_or_else(|| default_manifest(&root));
    let bases: Vec<(Kind, PathBuf)> = plans.iter().map(|(k, b, _)| (*k, b.clone())).collect();
    let result = (|| -> Result<(), Fail> {
        let moved: Result<(), Fail> = (|| {
            for (kind, base, moves) in &plans {
                if moves.is_empty() {
                    continue;
                }
                let dir = base.join(PAPERS_DIR);
                if !dir.exists() {
                    std::fs::create_dir(&dir).map_err(|e| strerror(&e))?;
                }
                let use_git = *kind == Kind::Repo && in_git(&root);
                for (src, dst) in moves {
                    run_move(mover, *kind, &root, base, src, dst, use_git)?;
                    done.push(Done { kind: *kind, src: src.clone(), dst: dst.clone() });
                }
            }
            Ok(())
        })();
        if let Err(why) = moved {
            let left = undo_moves(mover, &root, &bases, &done);
            for (_, base) in &bases {
                rmdir_if_empty(mover, &base.join(PAPERS_DIR));
            }
            done = left;
            return Err(if done.is_empty() {
                format!("{why}\n  the moves made so far were undone")
            } else {
                format!("{why}\n  could not undo {} move(s); they are in the manifest", done.len())
            });
        }
        if repo {
            remove_old_indexes(&root, topics, in_git(&root))?;
            if new_index {
                write_interim_index(&root)?;
            }
        }
        for (_, base) in &bases {
            for t in topics {
                rmdir_if_empty(mover, &base.join(t));
            }
        }
        Ok(())
    })();
    if !done.is_empty() {
        write_manifest(&manifest, &done)?;
        out(&format!("manifest: {}", manifest.display()));
    }
    result
}

fn do_reverse(manifest: &Path, store: &Path, dry_run: bool, mover: &Mover, out: &mut dyn FnMut(&str)) -> Result<(), Fail> {
    let text = std::fs::read(manifest).map_err(|e| format!("{}: {}", manifest.display(), strerror(&e)))?;
    let data: Json = serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", manifest.display()))?;
    let all = data.get("moves").and_then(Json::as_array).cloned().unwrap_or_default();
    let field = |m: &Json, name: &str| m.get(name).and_then(Json::as_str).unwrap_or_default().to_string();
    let is_store = |m: &Json| m.get("kind").and_then(Json::as_str) == Some("store");
    let store_moves: Vec<Done> =
        all.iter().filter(|m| is_store(m)).map(|m| Done { kind: Kind::Store, src: field(m, "src"), dst: field(m, "dst") }).collect();
    let skipped = all.iter().filter(|m| !is_store(m)).count();
    let (mut problems, mut todo, mut already) = (Vec::new(), Vec::new(), 0);
    for m in &store_moves {
        let dst_ok = rel_path(store, &m.dst).is_dir();
        let src_ok = rel_path(store, &m.src).exists();
        if src_ok && !dst_ok {
            already += 1; // moved back by an earlier, interrupted reverse
        } else if dst_ok && !src_ok {
            todo.push(m.clone());
        } else if dst_ok && src_ok {
            problems.push(format!("{} and {} both exist", label(Kind::Store, &m.src), label(Kind::Store, &m.dst)));
        } else {
            problems.push(format!("{} is missing, cannot move it back", label(Kind::Store, &m.dst)));
        }
    }
    if !problems.is_empty() {
        return Err(format!("cannot reverse, nothing moved:\n  {}", problems.join("\n  ")));
    }
    let prefix = if dry_run { "dry-run: " } else { "" };
    if already > 0 {
        out(&format!("{prefix}{already} store folder(s) already moved back, skipped"));
    }
    for m in todo.iter().rev() {
        out(&format!("{prefix}store {} -> {}", label(Kind::Store, &m.dst), label(Kind::Store, &m.src)));
        if !dry_run {
            if let Some(parent) = rel_path(store, &m.src).parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("cannot create the parent of {}: {}", label(Kind::Store, &m.src), strerror(&e)))?;
            }
            run_move(mover, Kind::Store, store, store, &m.dst, &m.src, false)?;
        }
    }
    if !dry_run {
        rmdir_if_empty(mover, &store.join(PAPERS_DIR));
    }
    out(&format!(
        "{prefix}{} store move(s) reversed{}",
        todo.len(),
        if skipped > 0 { format!("; {skipped} repo move(s) are undone with git") } else { String::new() }
    ));
    Ok(())
}

/// Run the command: `machine` names the settings file that holds the default `pdf_store`.
pub fn run(o: &Options, machine: &str, mover: &Mover, out: &mut dyn FnMut(&str)) -> Result<(), Error> {
    let need_store = o.reverse.is_some() || !o.skip_store;
    let store = o.store.clone().or_else(|| settings::load(&o.root, machine).ok().and_then(|s| s.pdf_store()));
    if need_store {
        let Some(store) = &store else {
            return Err(Error::Usage(format!(
                "pdf_store is not set in {}: set it, or pass --store (or --skip-store).",
                settings::path(&o.root, machine).display()
            )));
        };
        if !store.is_dir() {
            return Err(Error::Usage(format!("the PDF store ({STORE_LABEL}) is not a directory.")));
        }
    }
    if let Some(manifest) = &o.reverse {
        return do_reverse(manifest, store.as_deref().expect("checked"), o.dry_run, mover, out).map_err(Error::Failed);
    }
    if o.skip_repo && o.skip_store {
        return Err(Error::Usage("--skip-repo and --skip-store leave nothing to do.".into()));
    }
    let o = Options {
        root: o.root.clone(),
        store: if o.skip_store { None } else { store },
        topics: o.topics.clone(),
        skip_repo: o.skip_repo,
        skip_store: o.skip_store,
        dry_run: o.dry_run,
        manifest: o.manifest.clone(),
        reverse: None,
    };
    do_flatten(&o, mover, out).map_err(Error::Failed)
}
