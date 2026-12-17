//! The citation graph of the base, kept between requests.
//!
//! Building it reads every card and reference list of the base, which is most of what opening
//! a paper costs. The graph is kept with the modification time and size of each file it reads;
//! a request that finds any of them changed (a paper added, removed or renamed, a card or a
//! reference list edited, here, by an agent or by a OneDrive sync) builds it again.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use merlit_core::citations::Graph;

use crate::source::DiskSource;

/// The files of one paper folder the graph reads.
const READ: [&str; 3] = ["card.md", "assets/references.md", "assets/references.bib"];

/// Per paper folder, the modification time and size of each file of [`READ`] (None: absent).
type Stamp = Vec<(String, [Option<(SystemTime, u64)>; 3])>;

fn stamp(root: &Path) -> Stamp {
    let papers = root.join("papers");
    let mut out: Stamp = std::fs::read_dir(&papers)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| {
            let dir = e.path();
            let files = READ.map(|f| {
                std::fs::metadata(dir.join(f)).ok().map(|m| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()))
            });
            (e.file_name().to_string_lossy().into_owned(), files)
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[derive(Default)]
pub struct CiteGraph {
    slot: Mutex<Option<(Stamp, Arc<Graph>)>>,
}

impl CiteGraph {
    /// The graph of the base at `root`, built again when a file it reads has changed.
    pub fn get(&self, root: &Path) -> Arc<Graph> {
        // The stamp is taken before the build: a file changed during it makes the next one differ.
        let now = stamp(root);
        let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((s, g)) = slot.as_ref() {
            if *s == now {
                return g.clone();
            }
        }
        let g = Arc::new(Graph::build(&DiskSource::new(root)));
        *slot = Some((now, g.clone()));
        g
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(root: &Path, folder: &str, key: &str, title: &str) {
        let dir = root.join("papers").join(folder).join("assets");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            root.join("papers").join(folder).join("card.md"),
            format!("---\nkey: {key}\ntitle: {title}\n---\n"),
        )
        .unwrap();
    }

    fn cited_by(g: &Graph, root: &Path, folder: &str) -> Vec<String> {
        g.citations(&DiskSource::new(root), folder).cited_by.into_iter().map(|c| c.folder).collect()
    }

    #[test]
    fn is_kept_until_a_file_it_reads_changes() {
        let dir = std::env::temp_dir().join(format!("citegraph-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.as_path();
        card(root, "a", "A_1", "A long enough title about radiolysis");
        card(root, "b", "B_2", "Another paper");
        let cache = CiteGraph::default();
        let first = cache.get(root);
        assert!(cited_by(&first, root, "a").is_empty());
        assert!(Arc::ptr_eq(&first, &cache.get(root)), "nothing changed: the same graph");

        // b now cites a: a new reference list is seen.
        std::fs::write(
            root.join("papers/b/assets/references.md"),
            "<a id=\"ref-1\"></a>**[1]** X, “A long enough title about radiolysis,” J., 2020.\n",
        )
        .unwrap();
        let second = cache.get(root);
        assert_eq!(cited_by(&second, root, "a"), ["b"]);

        // A new paper is seen too.
        card(root, "c", "C_3", "Third");
        assert!(!Arc::ptr_eq(&second, &cache.get(root)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
