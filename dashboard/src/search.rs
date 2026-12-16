//! The search index on disk: the core's in-memory full-text index
//! (`merlit_core::search`) over the base under a root, read through a `DiskSource`, and
//! the watcher (`notify`) that re-indexes a changed file without a restart. Indexed files,
//! matching and snippets: see the core module.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::Duration;

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};

pub use merlit_core::search::SearchResult;

use crate::source::DiskSource;

/// Quiet time before a burst of file events is applied.
const DEBOUNCE: Duration = Duration::from_millis(150);

/// The core index of the base under `root`.
pub struct SearchIndex {
    root: PathBuf,
    index: merlit_core::search::SearchIndex,
    /// Raised when a card or a `.lite.md` may have changed: the semantic search then refreshes its
    /// Vector cache on the next request (`semantic.rs`). True at start.
    semantic_stale: Arc<AtomicBool>,
}

impl SearchIndex {
    /// Index every file of the base under `root`.
    pub fn build(root: &Path) -> SearchIndex {
        SearchIndex {
            root: root.to_path_buf(),
            index: merlit_core::search::SearchIndex::build(&DiskSource::new(root)),
            semantic_stale: Arc::new(AtomicBool::new(true)),
        }
    }

    /// The stale flag of the Vector cache, shared with `semantic::Semantic`.
    pub fn semantic_stale(&self) -> Arc<AtomicBool> {
        self.semantic_stale.clone()
    }

    pub fn file_count(&self) -> usize {
        self.index.file_count()
    }

    /// Plain-text, case-insensitive search. `limit` caps the hits returned, not `total`.
    #[cfg(test)]
    pub fn search(&self, q: &str, limit: usize) -> SearchResult {
        self.index.search(q, limit)
    }

    /// As `search`, in the files of `papers` (paper folders) only; None: in every file.
    pub fn search_in(&self, q: &str, limit: usize, papers: Option<&HashSet<String>>) -> SearchResult {
        self.index.search_in(q, limit, papers)
    }

    /// `path` relative to the root, `/`-separated (through the canonical paths when the root is
    /// spelled otherwise); None outside the root.
    fn rel(&self, path: &Path) -> Option<String> {
        let rel = path.strip_prefix(&self.root).ok().map(Path::to_path_buf).or_else(|| {
            let r = crate::canonicalize(&self.root).ok()?;
            // a removed path cannot be resolved, but macOS (FSEvents) reports it already resolved
            // (/private/var/... for a root under /var/...)
            path.strip_prefix(&r).ok().map(Path::to_path_buf).or_else(|| {
                let p = crate::canonicalize(path).ok()?;
                p.strip_prefix(r).ok().map(Path::to_path_buf)
            })
        })?;
        Some(
            rel.components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/"),
        )
    }

    /// Apply a file-system event for `path`: a file, or a whole folder created,
    /// renamed or removed. A path outside the root changes nothing.
    pub fn update_path(&self, path: &Path) {
        if let Some(rel) = self.rel(path) {
            if marks_cache_stale(&rel) {
                self.semantic_stale.store(true, Ordering::SeqCst);
            }
            self.index.update_path(&DiskSource::new(&self.root), &rel);
        }
    }
}

/// Does a change at `rel` (relative, `/`-separated) touch what the Vector cache is built from: a
/// card or a `.lite.md` (main or SI) under `papers/`, or a whole paper folder created, renamed or removed?
fn marks_cache_stale(rel: &str) -> bool {
    let Some(rest) = rel.strip_prefix("papers/") else { return false };
    let name = rest.rsplit('/').next().unwrap_or("");
    name == "card.md" || name.ends_with(".lite.md") || (!rest.contains('/') && !name.contains('.'))
}

/// Keeps the watcher (and its worker thread) alive; dropping it stops both.
pub struct Watch {
    _watcher: Arc<Mutex<RecommendedWatcher>>,
}

/// Watch `papers/` and `notes/` under the index root and re-index what changes.
pub fn watch(index: Arc<SearchIndex>) -> notify::Result<Watch> {
    let (tx, rx) = mpsc::channel::<PathBuf>();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(ev) = res {
            if matches!(ev.kind, EventKind::Access(_)) {
                return;
            }
            for p in ev.paths {
                let _ = tx.send(p);
            }
        }
    })?;
    let root = index.root.clone();
    // The root itself (not recursive) shows when `papers/` or `notes/` appears later.
    watcher.watch(&root, RecursiveMode::NonRecursive)?;
    for sub in ["papers", "notes"] {
        let p = root.join(sub);
        if p.is_dir() {
            watcher.watch(&p, RecursiveMode::Recursive)?;
        }
    }
    let watcher = Arc::new(Mutex::new(watcher));
    let weak: Weak<Mutex<RecommendedWatcher>> = Arc::downgrade(&watcher);
    thread::spawn(move || {
        while let Ok(first) = rx.recv() {
            let mut batch = vec![first];
            while let Ok(p) = rx.recv_timeout(DEBOUNCE) {
                batch.push(p);
            }
            batch.sort();
            batch.dedup();
            for p in batch {
                // a top-level folder that was missing at startup (compared through `rel`: macOS
                // reports the path resolved, /private/var/... for a root under /var/...)
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if (name == "papers" || name == "notes") && p.is_dir() && index.rel(&p).as_deref() == Some(name) {
                    if let Some(w) = weak.upgrade() {
                        let _ = w
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .watch(&p, RecursiveMode::Recursive);
                    }
                }
                index.update_path(&p);
            }
        }
    });
    Ok(Watch { _watcher: watcher })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::Instant;

    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("search-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn write(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn fixture(name: &str) -> PathBuf {
        let root = tmp(name);
        write(
            &root,
            "papers/2099_A_x/2099_A_x.lite.md",
            "<!-- page 1 -->\n\nIntro text.\n\n<!-- page 2 -->\n\nA layer of 2 \\( \\mu \\) m of Mylar.\n",
        );
        write(
            &root,
            "papers/2099_A_x/2099_A_x.si.lite.md",
            "<!-- page 3 -->\n\nSupplement says **Mylar** again.\n",
        );
        write(&root, "papers/2099_A_x/card.md", "---\nkey: A_2099\n---\nThe card mentions mylar.\n");
        write(&root, "papers/2099_A_x/not_to_use/full.md", "mylar in a file that is not indexed");
        write(&root, "papers/2099_A_x/records.yaml", "mylar: no");
        write(&root, "notes/2026-01-01_x_y.md", "A note on Mylar.\n");
        write(&root, "notes/ignored.txt", "mylar");
        root
    }

    fn wait_until(what: &str, mut f: impl FnMut() -> bool) {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(10) {
            if f() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        panic!("timed out waiting for: {what}");
    }

    // scenario: dashboard/Search follows the files
    #[test]
    fn watcher_picks_up_folders_that_did_not_exist_at_startup() {
        let root = tmp("watch-empty");
        let idx = Arc::new(SearchIndex::build(&root));
        assert_eq!(idx.file_count(), 0);
        let _w = watch(idx.clone()).unwrap();
        write(&root, "notes/first.md", "quokka\n");
        wait_until("first note", || idx.search("quokka", 10).total == 1);
        write(&root, "papers/2099_C_z/card.md", "another quokka\n");
        wait_until("first card", || idx.search("quokka", 10).total == 2);
        // a whole folder removed
        fs::remove_dir_all(root.join("papers/2099_C_z")).unwrap();
        wait_until("removed folder", || idx.search("quokka", 10).total == 1);
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Search follows the files
    #[test]
    fn watcher_reindexes_changes_without_a_restart() {
        let root = fixture("watch");
        let idx = Arc::new(SearchIndex::build(&root));
        let _w = watch(idx.clone()).unwrap();
        assert_eq!(idx.search("zebrafish", 10).total, 0);

        // a changed file
        let lite = root.join("papers/2099_A_x/2099_A_x.lite.md");
        fs::write(&lite, "<!-- page 1 -->\n\nNow it mentions a Zebrafish.\n").unwrap();
        wait_until("changed file", || idx.search("zebrafish", 10).total == 1);
        assert_eq!(idx.search("2 µm", 10).total, 0);
        assert_eq!(idx.search("zebrafish", 10).hits[0].page, Some(1));

        // a new file in a new folder
        write(&root, "papers/2099_B_y/card.md", "A zebrafish card.\n");
        wait_until("new file", || idx.search("zebrafish", 10).total == 2);

        // a new note, in a folder that did not exist at startup
        write(&root, "notes/new.md", "zebrafish note\n");
        wait_until("new note", || idx.search("zebrafish", 10).total == 3);

        // a removed file
        fs::remove_file(&lite).unwrap();
        wait_until("removed file", || idx.search("zebrafish", 10).total == 2);
        let _ = fs::remove_dir_all(&root);
    }
}
