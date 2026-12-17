//! Semantic search over HTTP: `GET /api/semantic` and `GET /api/related` (ADR 0011, ADR 0012).
//!
//! The server loads the embedding model on the first request and keeps it; every request holds the
//! one lock for its whole run, so requests wait on the same instance and two never refresh the
//! Vector cache at once. The file watcher (`search.rs`) raises the stale flag when a `card.md` or a
//! `.lite.md` changes; the next request then refreshes the cache incrementally. Like the MCP tools
//! (`merlit_cli::mcp::semantic`), a first build of a large base is refused: it takes minutes,
//! so the answer points to `merlit embed`. The embedder is picked by `merlit_cli::semantic`
//! (the test hook `MERLIT_SEMANTIC_FAKE=1` applies); tests give their own factory.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use merlit_cli::mcp::semantic::COLD_BUILD_MAX_PAPERS;
use merlit_semantic::rank::{self, RelatedResult, SemanticResult};
use merlit_semantic::{Bm25Index, Cache, DiskSource, Embedder, Error, Reranker};

/// How a request failed: the status and the message the handler sends.
#[derive(Debug, PartialEq)]
pub enum Failure {
    /// 400: the request itself is wrong.
    BadRequest(String),
    /// 404: no such paper in the vector cache.
    NotFound(String),
    /// 503: the model, the cache or the first build is not available.
    Unavailable(String),
}

type Factory = Box<dyn Fn() -> Result<Box<dyn Embedder + Send>, String> + Send + Sync>;

type RerankFactory = Box<dyn Fn() -> Result<Box<dyn Reranker + Send>, String> + Send + Sync>;

/// The shared model and the stale flag of the Vector cache.
pub struct Semantic {
    /// True when the base may have changed since the cache was last refreshed (true at start).
    stale: Arc<AtomicBool>,
    model: Mutex<Option<Box<dyn Embedder + Send>>>,
    factory: Factory,
    /// The cross-encoder, loaded by the first reranked request and kept (locked before `model`).
    reranker: Mutex<Option<Box<dyn Reranker + Send>>>,
    reranker_factory: RerankFactory,
}

/// The folders of `papers/` that hold a `card.md`.
fn papers_in(root: &Path) -> usize {
    std::fs::read_dir(root.join("papers"))
        .map(|d| d.flatten().filter(|e| e.path().join("card.md").is_file()).count())
        .unwrap_or(0)
}

fn cache_error(e: Error) -> Failure {
    Failure::Unavailable(format!("the vector cache: {e}"))
}

impl Semantic {
    /// The stale flag is shared with the search index, whose watcher raises it.
    #[cfg(not(test))]
    pub fn new(stale: Arc<AtomicBool>) -> Semantic {
        Semantic::with_factory(
            stale,
            Box::new(merlit_cli::semantic::embedder),
            Box::new(merlit_cli::semantic::reranker),
        )
    }

    pub fn with_factory(stale: Arc<AtomicBool>, factory: Factory, reranker_factory: RerankFactory) -> Semantic {
        Semantic { stale, model: Mutex::new(None), factory, reranker: Mutex::new(None), reranker_factory }
    }

    /// Load the model when needed, bring the cache up to date when it is stale, then run `rank`.
    fn with_vectors<T>(
        &self,
        root: &Path,
        rank: impl FnOnce(&dyn Embedder, &merlit_semantic::Vectors) -> Result<T, Error>,
    ) -> Result<T, Failure> {
        if !root.join("papers").is_dir() {
            return Err(Failure::Unavailable(format!("no papers/ folder under {}", root.display())));
        }
        let mut model = self.model.lock().unwrap_or_else(|e| e.into_inner());
        if model.is_none() {
            let loaded = (self.factory)().map_err(|e| {
                Failure::Unavailable(format!(
                    "cannot load the embedding model: {e}. Run `merlit embed` once in a terminal: it downloads the \
                     model and builds the vector cache."
                ))
            })?;
            *model = Some(loaded);
        }
        let embedder: &dyn Embedder = model.as_deref().ok_or_else(|| Failure::Unavailable("no model".into()))?;
        let mut cache = Cache::open(&merlit_cli::semantic::cache_path(root)).map_err(cache_error)?;
        if self.stale.swap(false, Ordering::SeqCst) {
            let refreshed = (|| {
                if papers_in(root) > COLD_BUILD_MAX_PAPERS {
                    let warm = cache.load(embedder.model_id(), embedder.revision()).map_err(cache_error)?;
                    if warm.cards.is_empty() {
                        return Err(Failure::Unavailable(format!(
                            "the vector cache has no vectors yet and the base holds {} papers: a first build takes \
                             several minutes. Run `merlit embed` in a terminal (it can be left to finish), then \
                             try again.",
                            papers_in(root)
                        )));
                    }
                }
                cache.refresh(&DiskSource::new(root), embedder).map(|_| ()).map_err(cache_error)
            })();
            if let Err(e) = refreshed {
                self.stale.store(true, Ordering::SeqCst);
                return Err(e);
            }
        }
        let vectors = cache.load(embedder.model_id(), embedder.revision()).map_err(cache_error)?;
        rank(embedder, &vectors).map_err(|e| match e {
            Error::UnknownKey(k) => Failure::NotFound(format!("unknown paper key: {k}")),
            other => Failure::Unavailable(other.to_string()),
        })
    }

    /// Semantic search, or Hybrid search (BM25 fused in) when `hybrid`.
    /// The top candidates are reranked by the cross-encoder when `rerank`, which loads it on first use.
    pub fn search(
        &self,
        root: &Path,
        query: &str,
        hybrid: bool,
        limit: usize,
        rerank: bool,
    ) -> Result<SemanticResult, Failure> {
        if query.trim().is_empty() {
            return Err(Failure::BadRequest("q is required".into()));
        }
        let mut slot = self.reranker.lock().unwrap_or_else(|e| e.into_inner());
        if rerank && slot.is_none() {
            let loaded = (self.reranker_factory)().map_err(|e| {
                Failure::Unavailable(format!(
                    "cannot load the reranking model: {e}. Retry, or search without reranking."
                ))
            })?;
            *slot = Some(loaded);
        }
        let reranker = if rerank { slot.as_deref().map(|r| r as &dyn Reranker) } else { None };
        self.with_vectors(root, |e, v| {
            if hybrid {
                let bm25 = Bm25Index::build(&DiskSource::new(root));
                rank::hybrid_search_with(v, &bm25, e, reranker, query, limit)
            } else {
                rank::semantic_search_with(v, e, reranker, query, limit)
            }
        })
    }

    /// The papers nearest in meaning to the card `key`.
    pub fn related(&self, root: &Path, key: &str, limit: usize) -> Result<RelatedResult, Failure> {
        if key.trim().is_empty() {
            return Err(Failure::BadRequest("key is required".into()));
        }
        self.with_vectors(root, |_, v| rank::related(v, key, limit))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use merlit_semantic::fake::FakeEmbedder;

    fn tmp(name: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("semantic-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn paper(root: &Path, folder: &str, key: &str, title: &str, text: &str) {
        let dir = root.join("papers").join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("card.md"),
            format!("---\nkey: {key}\ntitle: {title}\ntags: [flash]\n---\n\n{title}\n"),
        )
        .unwrap();
        std::fs::write(dir.join(format!("{folder}.lite.md")), format!("<!-- page 1 -->\n\n{text}\n")).unwrap();
    }

    fn fixture(name: &str) -> std::path::PathBuf {
        let root = tmp(name);
        paper(
            &root,
            "2099_A_oxygen",
            "A_2099",
            "Oxygen depletion in water",
            "Oxygen depletion in irradiated water protects tissue.",
        );
        paper(
            &root,
            "2099_B_oxygen",
            "B_2099",
            "Oxygen depletion in tissue",
            "Oxygen depletion in irradiated tissue under flash.",
        );
        paper(
            &root,
            "2099_C_pfas",
            "C_2099",
            "Fluorinated compounds",
            "Defluorination of perfluorinated chains by hydrated electrons.",
        );
        root
    }

    fn fake(stale: &Arc<AtomicBool>) -> Semantic {
        Semantic::with_factory(
            stale.clone(),
            Box::new(|| Ok(Box::new(FakeEmbedder::new()))),
            Box::new(|| Ok(Box::new(merlit_semantic::rerank::fake::FakeReranker::new()))),
        )
    }

    #[test]
    fn search_hybrid_and_related_run_with_the_fake_embedder() {
        let root = fixture("run");
        let s = fake(&Arc::new(AtomicBool::new(true)));
        let r = s.search(&root, "oxygen depletion", false, 5, false).unwrap();
        assert!(!r.hybrid);
        assert!(r.papers[0].key.ends_with("_2099") && r.papers[0].key != "C_2099");
        let h = s.search(&root, "oxygen depletion", true, 5, false).unwrap();
        assert!(h.hybrid);
        let rel = s.related(&root, "A_2099", 5).unwrap();
        assert_eq!(rel.key, "A_2099");
        assert_eq!(rel.papers[0].key, "B_2099");
        assert!(rel.papers.iter().all(|p| p.key != "A_2099"));
        assert_eq!(s.related(&root, "Nobody_1", 5), Err(Failure::NotFound("unknown paper key: Nobody_1".into())));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_rerank_flag_reranks_and_loads_the_reranker_lazily() {
        let root = fixture("rerank");
        let loads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let l = loads.clone();
        let s = Semantic::with_factory(
            Arc::new(AtomicBool::new(true)),
            Box::new(|| Ok(Box::new(FakeEmbedder::new()))),
            Box::new(move || {
                l.fetch_add(1, Ordering::SeqCst);
                Ok(Box::new(merlit_semantic::rerank::fake::FakeReranker::new()))
            }),
        );
        let plain = s.search(&root, "oxygen depletion", false, 5, false).unwrap();
        assert!(!plain.reranked);
        assert_eq!(loads.load(Ordering::SeqCst), 0, "no reranker without the flag");
        let r = s.search(&root, "oxygen depletion", false, 5, true).unwrap();
        assert!(r.reranked && r.papers[0].rerank_score.is_some());
        let h = s.search(&root, "oxygen depletion", true, 5, true).unwrap();
        assert!(h.hybrid && h.reranked);
        assert_eq!(loads.load(Ordering::SeqCst), 1, "loaded once, kept");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_reranker_load_failure_is_unavailable_only_when_reranking() {
        let root = fixture("rerank-fail");
        let s = Semantic::with_factory(
            Arc::new(AtomicBool::new(true)),
            Box::new(|| Ok(Box::new(FakeEmbedder::new()))),
            Box::new(|| Err("no network".into())),
        );
        match s.search(&root, "oxygen", false, 3, true) {
            Err(Failure::Unavailable(m)) => assert!(m.contains("no network"), "{m}"),
            other => panic!("{other:?}"),
        }
        assert!(s.search(&root, "oxygen", false, 3, false).is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_changed_card_is_picked_up_only_once_the_flag_is_raised() {
        let root = fixture("stale");
        let stale = Arc::new(AtomicBool::new(true));
        let s = fake(&stale);
        assert_eq!(s.related(&root, "A_2099", 5).unwrap().papers.len(), 2);
        paper(&root, "2099_D_oxygen", "D_2099", "Oxygen depletion again", "More oxygen depletion.");
        // not yet marked: the cache is not refreshed
        assert_eq!(s.related(&root, "A_2099", 5).unwrap().papers.len(), 2);
        stale.store(true, Ordering::SeqCst);
        assert_eq!(s.related(&root, "A_2099", 5).unwrap().papers.len(), 3);
        assert!(!stale.load(Ordering::SeqCst));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_load_failure_is_unavailable_and_retried() {
        let root = fixture("load");
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let c = calls.clone();
        let s = Semantic::with_factory(
            Arc::new(AtomicBool::new(true)),
            Box::new(move || {
                if c.fetch_add(1, Ordering::SeqCst) == 0 {
                    Err("no network".into())
                } else {
                    Ok(Box::new(FakeEmbedder::new()))
                }
            }),
            Box::new(|| Ok(Box::new(merlit_semantic::rerank::fake::FakeReranker::new()))),
        );
        match s.search(&root, "oxygen", false, 3, false) {
            Err(Failure::Unavailable(m)) => assert!(m.contains("no network") && m.contains("merlit embed"), "{m}"),
            other => panic!("{other:?}"),
        }
        assert!(s.search(&root, "oxygen", false, 3, false).is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_large_base_with_no_vectors_is_refused() {
        let root = tmp("cold");
        for i in 0..=COLD_BUILD_MAX_PAPERS {
            paper(&root, &format!("2099_P{i}_x"), &format!("P{i}_2099"), "Title", "Text.");
        }
        let stale = Arc::new(AtomicBool::new(true));
        let s = fake(&stale);
        match s.search(&root, "title", false, 3, false) {
            Err(Failure::Unavailable(m)) => assert!(m.contains("merlit embed"), "{m}"),
            other => panic!("{other:?}"),
        }
        assert!(stale.load(Ordering::SeqCst), "the next request retries");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_empty_query_or_key_is_a_bad_request() {
        let root = fixture("empty");
        let s = fake(&Arc::new(AtomicBool::new(true)));
        assert!(matches!(s.search(&root, "  ", false, 3, false), Err(Failure::BadRequest(_))));
        assert!(matches!(s.related(&root, "", 3), Err(Failure::BadRequest(_))));
        let _ = std::fs::remove_dir_all(&root);
    }
}
