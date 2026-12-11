//! Semantic search of the base (ADR 0011): the engine behind `literarthur embed|semantic|related`,
//! the MCP semantic tools and the Dashboard's Semantic view. Not used by the core or wasm crates.
//!
//! Vocabulary (`.work/GLOSSARY.md`):
//!
//! - **Card vector**: one of the several embeddings of a paper made from its card: its title with
//!   summary and tags, and one per Key finding ([`passages::card_texts`]);
//! - **Passage**: a window of about 200 words of a `.lite.md` or `.si.lite.md`, inside one page
//!   ([`passages::paper_passages`]);
//! - **Vector cache**: the per-machine SQLite store of both kinds of vector, keyed by
//!   model and text hash ([`cache::Cache`]);
//! - **Semantic search**, **Hybrid search**, **Related papers**: the rankings of [`rank`]; the first
//!   two can be reranked by a cross-encoder ([`rerank::Reranker`]).
//!
//! The model is behind the [`Embedder`] trait; [`fake::FakeEmbedder`] (feature `fake`, or this
//! crate's own tests) is a deterministic stand-in. A typical use:
//!
//! ```ignore
//! let src = DiskSource::new(root);
//! let mut cache = Cache::open(&path)?;                     // a file in the state folder
//! cache.refresh(&src, &embedder)?;                       // incremental
//! let vectors = cache.load(embedder.model_id(), embedder.revision())?;
//! let result = rank::semantic_search(&vectors, &embedder, "oxygen depletion", 10)?;
//! ```

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use literarthur_core::FileSource;

pub mod bge;
pub mod bm25;
pub mod cache;
pub mod eval;
pub mod passages;
pub mod rank;
pub mod rerank;

pub use bge::Bge;
pub use bm25::Bm25Index;
pub use cache::{Cache, RefreshStats, Vectors};
pub use passages::{Passage, Source};
pub use rank::{PaperHit, PassageHit, RelatedHit, RelatedResult, SemanticResult};
pub use rerank::{CrossEncoder, Reranker};

/// Why a semantic operation failed.
#[derive(Debug)]
pub enum Error {
    /// The embedder failed (model missing, tokenizer error, ...).
    Embed(String),
    /// The Vector cache (SQLite) failed.
    Cache(rusqlite::Error),
    /// A file or folder of the cache could not be created.
    Io(io::Error),
    /// A paper Key the cache does not know (for Related papers).
    UnknownKey(String),
    /// Vectors of different sizes were compared, or the embedder answered the wrong number of vectors.
    Dimension(String),
}

impl Error {
    /// An embedder's failure, for an implementation of [`Embedder`].
    pub fn embed(message: impl fmt::Display) -> Error {
        Error::Embed(message.to_string())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Embed(m) => write!(f, "embedding failed: {m}"),
            Error::Cache(e) => write!(f, "vector cache: {e}"),
            Error::Io(e) => write!(f, "vector cache folder: {e}"),
            Error::UnknownKey(k) => write!(f, "unknown paper key: {k}"),
            Error::Dimension(m) => write!(f, "vector size mismatch: {m}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Cache(e) => Some(e),
            Error::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Error {
        Error::Cache(e)
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Error {
        Error::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// A text-embedding model: texts in, one L2-normalised vector per text out, so that the cosine
/// of two vectors is their dot product.
///
/// A search query and a document (a card or a Passage) are embedded differently by an asymmetric
/// model such as bge, so the trait has two entry points: a Vector cache is built with
/// [`Embedder::embed_documents`], a search embeds its question with [`Embedder::embed_query`].
pub trait Embedder {
    /// Embed a batch of documents (cards, Passages); the answer has one vector per text, in
    /// order, all of the same length and L2-normalised.
    fn embed_documents(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>>;

    /// Embed one search query (with the model's query instruction, if it has one): one vector, of
    /// the same length as the document vectors and L2-normalised.
    fn embed_query(&self, query: &str) -> Result<Vec<f32>>;

    /// The model's name (`BAAI/bge-small-en-v1.5`): part of the Vector cache key.
    fn model_id(&self) -> &str;

    /// The model's pinned revision: part of the Vector cache key, so a new revision re-embeds.
    fn revision(&self) -> &str;
}

#[cfg(any(test, feature = "fake"))]
pub mod fake {
    //! A deterministic embedder for tests: hashed bag of words into 384 dimensions, normalised.
    //! Texts that share words have a high cosine, so rankings built on it are meaningful.

    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::{Embedder, Result};

    /// Dimensions of the fake vectors (those of bge-small-en-v1.5).
    pub const DIM: usize = 384;

    /// The fake model's name and revision in the Vector cache.
    pub const MODEL_ID: &str = "fake/hashed-bag-of-words";
    pub const REVISION: &str = "1";

    /// Counts the texts it was asked to embed, so a test can say "this refresh embedded 1 text".
    #[derive(Debug, Default)]
    pub struct FakeEmbedder {
        embedded: AtomicUsize,
    }

    impl FakeEmbedder {
        pub fn new() -> FakeEmbedder {
            FakeEmbedder::default()
        }

        /// How many texts [`Embedder::embed`] has embedded so far.
        pub fn texts_embedded(&self) -> usize {
            self.embedded.load(Ordering::Relaxed)
        }
    }

    fn fnv1a(word: &str) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for b in word.bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x100000001b3);
        }
        h
    }

    /// The fake vector of one text: each lower-cased alphanumeric word adds +1 or -1 (by one bit of
    /// its hash) to the dimension its hash picks. A text with no word is the first unit vector.
    pub fn vector(text: &str) -> Vec<f32> {
        let mut v = vec![0f32; DIM];
        for word in text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
            let h = fnv1a(word);
            let sign = if (h >> 40) & 1 == 0 { 1.0 } else { -1.0 };
            v[(h % DIM as u64) as usize] += sign;
        }
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm == 0.0 {
            v[0] = 1.0;
        } else {
            v.iter_mut().for_each(|x| *x /= norm);
        }
        v
    }

    impl Embedder for FakeEmbedder {
        fn embed_documents(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>> {
            self.embedded.fetch_add(texts.len(), Ordering::Relaxed);
            Ok(texts.iter().map(|t| vector(t)).collect())
        }

        /// A query has the vector of a document of the same words (the fake has no instruction),
        /// and is not counted in [`FakeEmbedder::texts_embedded`], which counts the cache's texts.
        fn embed_query(&self, query: &str) -> Result<Vec<f32>> {
            Ok(vector(query))
        }

        fn model_id(&self) -> &str {
            MODEL_ID
        }

        fn revision(&self) -> &str {
            REVISION
        }
    }
}

/// The base on disk under `root`: a [`FileSource`] for the cache to read cards and texts from.
/// Same behaviour as the CLI's `DiskSource` (links followed, bytes passed through untouched).
#[derive(Debug, Clone, Copy)]
pub struct DiskSource<'a> {
    root: &'a Path,
}

impl<'a> DiskSource<'a> {
    pub fn new(root: &'a Path) -> DiskSource<'a> {
        DiskSource { root }
    }

    fn path(&self, rel: &str) -> PathBuf {
        rel.split('/').filter(|part| !part.is_empty()).fold(self.root.to_path_buf(), |p, part| p.join(part))
    }
}

impl FileSource for DiskSource<'_> {
    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        fs::read(self.path(path))
    }

    fn list_dir(&self, path: &str) -> io::Result<Vec<String>> {
        Ok(fs::read_dir(self.path(path))?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
    }

    fn is_file(&self, path: &str) -> bool {
        self.path(path).is_file()
    }

    fn is_dir(&self, path: &str) -> bool {
        self.path(path).is_dir()
    }
}
