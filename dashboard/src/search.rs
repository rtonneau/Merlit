//! In-memory full-text index of the base and the `/api/search` logic.
//!
//! Indexed files: `papers/<folder>/*.lite.md` (also `*.si.lite.md`),
//! `papers/<folder>/card.md` and `notes/*.md`. Each file keeps its original text, its
//! page markers and a search key: the stripped text (see `strip.rs`) with white space
//! removed, lower-cased, with a per-character map back to the original byte span.
//!
//! Matching is plain text, case-insensitive and ignores white space on both sides, so
//! `2 µm` finds `2 \( \mu \) m` and a number the OCR spaced out (`1 0 ^ {9}`) is still
//! found. A watcher (`notify`) re-indexes a changed file without a restart.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::thread;
use std::time::Duration;

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::Serialize;

use crate::strip;

/// Characters of original text shown on each side of a match.
const CONTEXT_CHARS: usize = 80;
/// Quiet time before a burst of file events is applied.
const DEBOUNCE: Duration = Duration::from_millis(150);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Lite,
    Si,
    Card,
    Note,
}

struct Doc {
    kind: Kind,
    paper: Option<String>,
    /// The original text.
    text: String,
    /// `(byte offset, page)` of each `<!-- page N -->` marker, in file order.
    markers: Vec<(usize, u32)>,
    /// Search key: lower-cased stripped text without white space.
    key: Vec<char>,
    /// Original byte span of each key character.
    spans: Vec<(u32, u32)>,
    /// Original byte spans of the math spans (delimiters included), in order.
    math: Vec<(u32, u32)>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Hit {
    /// Path relative to the repository root, with `/`.
    pub file: String,
    /// Paper folder; null for a note.
    pub paper: Option<String>,
    pub kind: Kind,
    /// PDF page of the nearest preceding marker; null when there is none.
    pub page: Option<u32>,
    /// Byte offset of the match in the original file.
    pub offset: usize,
    /// Original text before, of and after the match.
    pub before: String,
    pub matched: String,
    pub after: String,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct SearchResult {
    pub query: String,
    /// Number of matches in the whole index (may exceed `hits.len()`).
    pub total: usize,
    pub indexed_files: usize,
    pub hits: Vec<Hit>,
}

pub struct SearchIndex {
    root: PathBuf,
    docs: RwLock<BTreeMap<String, Doc>>,
}

/// Fold a character for matching: lower case, Greek mu to the micro sign.
fn fold(c: char, out: &mut Vec<char>) -> usize {
    let before = out.len();
    for l in c.to_lowercase() {
        out.push(if l == 'μ' { 'µ' } else { l });
    }
    out.len() - before
}

fn query_key(q: &str) -> Vec<char> {
    let mut key = Vec::new();
    for c in q.chars().filter(|c| !c.is_whitespace()) {
        fold(c, &mut key);
    }
    key
}

fn parse_markers(text: &str) -> Vec<(usize, u32)> {
    text.match_indices("<!-- page ")
        .filter_map(|(at, m)| {
            let rest = &text[at + m.len()..];
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            if digits == 0 || !rest[digits..].starts_with(" -->") {
                return None;
            }
            Some((at, rest[..digits].parse().ok()?))
        })
        .collect()
}

fn make_doc(kind: Kind, paper: Option<String>, text: String) -> Doc {
    let stripped = strip::strip(&text);
    let mut key = Vec::with_capacity(stripped.chars.len());
    let mut spans = Vec::with_capacity(stripped.chars.len());
    for (c, sp) in stripped.chars.iter().zip(&stripped.spans) {
        if c.is_whitespace() {
            continue;
        }
        let n = fold(*c, &mut key);
        spans.extend(std::iter::repeat(*sp).take(n));
    }
    let markers = parse_markers(&text);
    Doc {
        kind,
        paper,
        text,
        markers,
        key,
        spans,
        math: stripped.math,
    }
}

/// What a path relative to the root is in the index, if anything.
fn classify(rel: &str) -> Option<(Kind, Option<String>)> {
    let parts: Vec<&str> = rel.split('/').collect();
    match parts.as_slice() {
        ["papers", folder, file] if !folder.starts_with('.') => {
            let kind = if *file == "card.md" {
                Kind::Card
            } else if file.ends_with(".si.lite.md") {
                Kind::Si
            } else if file.ends_with(".lite.md") {
                Kind::Lite
            } else {
                return None;
            };
            Some((kind, Some((*folder).to_string())))
        }
        ["notes", file] if file.ends_with(".md") && !file.starts_with('.') => {
            Some((Kind::Note, None))
        }
        _ => None,
    }
}

fn read_text(path: &Path) -> std::io::Result<String> {
    fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned())
}

impl SearchIndex {
    /// Index every file of the base under `root`.
    pub fn build(root: &Path) -> SearchIndex {
        let index = SearchIndex {
            root: root.to_path_buf(),
            docs: RwLock::new(BTreeMap::new()),
        };
        index.scan_dir(&root.join("papers"));
        index.scan_dir(&root.join("notes"));
        index
    }

    /// Index the files of `dir` and, one level down, of its sub-folders.
    fn scan_dir(&self, dir: &Path) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                if let Ok(inner) = fs::read_dir(&p) {
                    for f in inner.flatten() {
                        self.update_file(&f.path());
                    }
                }
            } else {
                self.update_file(&p);
            }
        }
    }

    pub fn file_count(&self) -> usize {
        self.docs.read().unwrap_or_else(|e| e.into_inner()).len()
    }

    fn rel(&self, path: &Path) -> Option<String> {
        let rel = path.strip_prefix(&self.root).ok().map(Path::to_path_buf).or_else(|| {
            let p = crate::canonicalize(path).ok()?;
            let r = crate::canonicalize(&self.root).ok()?;
            p.strip_prefix(r).ok().map(Path::to_path_buf)
        })?;
        Some(
            rel.components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/"),
        )
    }

    /// Re-read one file: index it, or drop it when it is gone or no longer indexable.
    /// Returns true when the index changed.
    pub fn update_file(&self, path: &Path) -> bool {
        let Some(rel) = self.rel(path) else {
            return false;
        };
        let Some((kind, paper)) = classify(&rel) else {
            return false;
        };
        match read_text(path) {
            Ok(text) => {
                let doc = make_doc(kind, paper, text);
                self.docs
                    .write()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(rel, doc);
                true
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => self
                .docs
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&rel)
                .is_some(),
            // unreadable for now (being written): keep the old entry, a later event follows
            Err(_) => false,
        }
    }

    /// Apply a file-system event for `path`: a file, or a whole folder created,
    /// renamed or removed.
    pub fn update_path(&self, path: &Path) {
        if path.is_dir() {
            self.scan_dir(path);
            return;
        }
        if self.update_file(path) {
            return;
        }
        // a removed file or folder: drop every entry under that path
        if let Some(rel) = self.rel(path) {
            if !path.exists() {
                let prefix = format!("{rel}/");
                self.docs
                    .write()
                    .unwrap_or_else(|e| e.into_inner())
                    .retain(|k, _| *k != rel && !k.starts_with(&prefix));
            }
        }
    }

    /// Plain-text, case-insensitive search. `limit` caps the hits returned, not `total`.
    pub fn search(&self, q: &str, limit: usize) -> SearchResult {
        let docs = self.docs.read().unwrap_or_else(|e| e.into_inner());
        let mut result = SearchResult {
            query: q.to_string(),
            total: 0,
            indexed_files: docs.len(),
            hits: Vec::new(),
        };
        let needle = query_key(q);
        if needle.is_empty() {
            return result;
        }
        for (rel, doc) in docs.iter() {
            let mut i = 0;
            while i + needle.len() <= doc.key.len() {
                if doc.key[i] == needle[0] && doc.key[i..i + needle.len()] == needle[..] {
                    result.total += 1;
                    if result.hits.len() < limit {
                        result.hits.push(make_hit(rel, doc, i, i + needle.len()));
                    }
                    i += needle.len();
                } else {
                    i += 1;
                }
            }
        }
        result
    }
}

fn make_hit(rel: &str, doc: &Doc, from: usize, to: usize) -> Hit {
    let span = &doc.spans[from..to];
    let mut start = span.iter().map(|s| s.0).min().unwrap_or(0);
    let mut end = span.iter().map(|s| s.1).max().unwrap_or(0);
    // a match that ends inside a math span shows the whole span, delimiters included
    for &(ms, me) in &doc.math {
        if ms < start && start < me {
            start = ms;
        }
        if ms < end && end < me {
            end = me;
        }
    }
    let (start, end) = (start as usize, end as usize);
    let text = &doc.text;
    let before_start = text[..start]
        .char_indices()
        .rev()
        .take(CONTEXT_CHARS)
        .last()
        .map_or(start, |(i, _)| i);
    let after_end = text[end..]
        .char_indices()
        .nth(CONTEXT_CHARS)
        .map_or(text.len(), |(i, _)| end + i);
    // page of the nearest marker at or before the match start
    let page = match doc.markers.partition_point(|&(off, _)| off <= start) {
        0 => None,
        n => Some(doc.markers[n - 1].1),
    };
    Hit {
        file: rel.to_string(),
        paper: doc.paper.clone(),
        kind: doc.kind,
        page,
        offset: start,
        before: text[before_start..start].to_string(),
        matched: text[start..end].to_string(),
        after: text[end..after_end].to_string(),
    }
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
                // a top-level folder that was missing at startup
                if let (Some(w), Some(parent)) = (weak.upgrade(), p.parent()) {
                    if parent == index.root && p.is_dir() {
                        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                        if name == "papers" || name == "notes" {
                            let _ = w
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .watch(&p, RecursiveMode::Recursive);
                        }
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

    #[test]
    fn indexes_the_right_files() {
        let root = fixture("files");
        let idx = SearchIndex::build(&root);
        assert_eq!(idx.file_count(), 4);
        let r = idx.search("mylar", 100);
        let mut files: Vec<_> = r.hits.iter().map(|h| h.file.as_str()).collect();
        files.sort();
        assert_eq!(
            files,
            [
                "notes/2026-01-01_x_y.md",
                "papers/2099_A_x/2099_A_x.lite.md",
                "papers/2099_A_x/2099_A_x.si.lite.md",
                "papers/2099_A_x/card.md",
            ]
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn micro_query_finds_latex_written_text() {
        let root = fixture("micro");
        let idx = SearchIndex::build(&root);
        for q in ["2 µm", "2 μm", "2µm", "2 \u{b5}M", "2 µ m of mylar"] {
            let r = idx.search(q, 10);
            assert_eq!(r.total, 1, "{q}");
            let h = &r.hits[0];
            assert_eq!(h.file, "papers/2099_A_x/2099_A_x.lite.md");
            assert_eq!(h.paper.as_deref(), Some("2099_A_x"));
            assert_eq!(h.kind, Kind::Lite);
            assert_eq!(h.page, Some(2));
            assert!(h.matched.starts_with("2 \\( \\mu \\) m"), "{:?}", h.matched);
            // the snippet is original text, not stripped text
            assert!(h.before.ends_with("A layer of "), "{:?}", h.before);
            assert!(h.after.contains("Mylar") || q.contains("mylar"));
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn page_comes_from_the_nearest_preceding_marker_and_supplements_have_their_own() {
        let root = fixture("page");
        let idx = SearchIndex::build(&root);
        let r = idx.search("Intro", 10);
        assert_eq!(r.hits[0].page, Some(1));
        let r = idx.search("Supplement", 10);
        assert_eq!(r.hits[0].kind, Kind::Si);
        assert_eq!(r.hits[0].page, Some(3));
        let r = idx.search("card mentions", 10);
        assert_eq!(r.hits[0].kind, Kind::Card);
        assert_eq!(r.hits[0].page, None);
        let r = idx.search("A note", 10);
        assert_eq!(r.hits[0].kind, Kind::Note);
        assert_eq!(r.hits[0].paper, None);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_match_inside_math_shows_the_whole_math_span() {
        let root = tmp("mathspan");
        write(&root, "notes/n.md", "Reduction by e$_{aq}$$^{-}$ is fast.
");
        let idx = SearchIndex::build(&root);
        let r = idx.search("e aq", 10);
        assert_eq!(r.total, 1);
        assert_eq!(r.hits[0].matched, "e$_{aq}$");
        assert_eq!(r.hits[0].after, "$^{-}$ is fast.
");
        let r = idx.search("aq-", 10);
        assert_eq!(r.hits[0].matched, "$_{aq}$$^{-}$");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn emphasis_does_not_break_a_match_and_snippet_keeps_it() {
        let root = fixture("emph");
        let idx = SearchIndex::build(&root);
        let r = idx.search("says mylar again", 10);
        assert_eq!(r.total, 1);
        assert_eq!(r.hits[0].matched, "says **Mylar** again");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn markers_are_not_searchable_and_empty_query_is_empty() {
        let root = fixture("markers");
        let idx = SearchIndex::build(&root);
        assert_eq!(idx.search("page 2", 10).total, 0);
        assert_eq!(idx.search("   ", 10).total, 0);
        assert_eq!(idx.search("", 10).hits.len(), 0);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn limit_caps_hits_not_total() {
        let root = fixture("limit");
        let idx = SearchIndex::build(&root);
        let r = idx.search("mylar", 2);
        assert_eq!(r.total, 4);
        assert_eq!(r.hits.len(), 2);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn snippets_cut_on_char_boundaries() {
        let root = tmp("utf8");
        let filler = "é".repeat(200);
        write(&root, "notes/n.md", &format!("{filler} needle {filler}"));
        let idx = SearchIndex::build(&root);
        let r = idx.search("needle", 10);
        assert_eq!(r.hits[0].before.chars().count(), CONTEXT_CHARS);
        assert_eq!(r.hits[0].after.chars().count(), CONTEXT_CHARS);
        assert_eq!(r.hits[0].matched, "needle");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn classify_paths() {
        assert_eq!(classify("papers/a/card.md"), Some((Kind::Card, Some("a".into()))));
        assert_eq!(classify("papers/a/a.lite.md"), Some((Kind::Lite, Some("a".into()))));
        assert_eq!(classify("papers/a/a.si.lite.md"), Some((Kind::Si, Some("a".into()))));
        assert_eq!(classify("notes/x.md"), Some((Kind::Note, None)));
        assert_eq!(classify("papers/a/not_to_use/a.md"), None);
        assert_eq!(classify("papers/a/assets/references.md"), None);
        assert_eq!(classify("papers/a/records.yaml"), None);
        assert_eq!(classify("synthesis/x.md"), None);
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
