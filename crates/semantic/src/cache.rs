//! The **Vector cache**: the gitignored, per-machine SQLite store of Card vectors (several per
//! paper, see [`passages::card_texts`]) and Passage vectors, at a path the caller gives ([`Cache::open`]; the CLI puts it in the state folder of the Data root).
//!
//! Rows are keyed by the model id and revision of the [`Embedder`] that made them, so a new model
//! or revision starts from nothing and never mixes vectors, and by a SHA-256 of the text: one hash
//! per card text and one per page of `.lite.md` / `.si.lite.md` (a page's Passages are re-embedded when
//! its text changes, and only then). Vectors are little-endian `f32` BLOBs, as in endnote-mcp.
//!
//! [`Cache::refresh`] embeds only new or changed texts and drops the texts of removed papers;
//! [`Cache::rebuild`] (`--full`) forgets the model's rows first. The CLI, the MCP process and the
//! Dashboard share the file, so the database is in WAL mode with a busy timeout, every write is a
//! transaction, and embedding (the slow part) happens outside any transaction: a paper's new
//! texts are written together, so an interrupted refresh keeps the papers it finished.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::Path;
use std::time::Duration;

use merlit_core::papers;
use merlit_core::FileSource;
use rusqlite::{params, Connection, Transaction, TransactionBehavior};
use sha2::{Digest, Sha256};

use crate::passages::{self, Page, Source, OVERLAP_WORDS, WINDOW_WORDS};
use crate::{Embedder, Error, Result};

/// How long a writer waits for another process's write lock.
const BUSY_TIMEOUT: Duration = Duration::from_secs(30);

/// Texts sent to the embedder per call.
const EMBED_BATCH: usize = 64;

/// Layout of the tables: a different `user_version` in an existing file drops and recreates them
/// (it is only a cache), except version 2, which only lacks the `text` column of `cards` (the
/// reranker reads the card texts): it is added, and the next refresh fills it without embedding.
const SCHEMA_VERSION: i64 = 3;

/// Versions of the text recipes: changing how a card text is built, or how pages are windowed,
/// changes the hashes and so re-embeds.
const CARD_RECIPE: &str = "card:2";

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS cards (
    model TEXT NOT NULL, revision TEXT NOT NULL, key TEXT NOT NULL,
    idx INTEGER NOT NULL, folder TEXT NOT NULL, title TEXT NOT NULL, hash TEXT NOT NULL, vec BLOB NOT NULL,
    text TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (model, revision, key, idx)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS pages (
    model TEXT NOT NULL, revision TEXT NOT NULL, key TEXT NOT NULL,
    source TEXT NOT NULL, page INTEGER NOT NULL, hash TEXT NOT NULL,
    PRIMARY KEY (model, revision, key, source, page)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS passages (
    model TEXT NOT NULL, revision TEXT NOT NULL, key TEXT NOT NULL,
    source TEXT NOT NULL, page INTEGER NOT NULL, idx INTEGER NOT NULL,
    text TEXT NOT NULL, vec BLOB NOT NULL,
    PRIMARY KEY (model, revision, key, source, page, idx)
) WITHOUT ROWID;
";

/// What a [`Cache::refresh`] did, in texts: one per Card vector text, one per Passage window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RefreshStats {
    pub cards_embedded: usize,
    pub cards_unchanged: usize,
    pub passages_embedded: usize,
    pub passages_unchanged: usize,
    /// Papers whose rows were dropped because the paper is gone from the base.
    pub papers_removed: usize,
}

impl RefreshStats {
    /// Texts embedded, cards and Passages together.
    pub fn embedded(&self) -> usize {
        self.cards_embedded + self.passages_embedded
    }
}

/// One paper's Card vectors, as loaded for ranking: at least one (title, summary and tags), then
/// one per Key finding.
#[derive(Debug, Clone, PartialEq)]
pub struct CardVector {
    pub key: String,
    pub folder: String,
    pub title: String,
    pub vectors: Vec<Vec<f32>>,
    /// The text each vector was made from, in the same order (for the reranker). May be empty
    /// (or shorter than `vectors`) for vectors built by hand; a text is then not a candidate.
    pub texts: Vec<String>,
}

impl CardVector {
    /// The mean of the paper's Card vectors, re-normalised to unit length (the zero vector when
    /// they cancel out; an empty vector when the paper has none).
    pub fn mean(&self) -> Vec<f32> {
        let Some(first) = self.vectors.first() else {
            return Vec::new();
        };
        let mut m = vec![0.0f32; first.len()];
        for v in &self.vectors {
            for (a, b) in m.iter_mut().zip(v) {
                *a += b;
            }
        }
        let norm = m.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm > 0.0 {
            m.iter_mut().for_each(|x| *x /= norm);
        }
        m
    }
}

/// One Passage and its vector.
#[derive(Debug, Clone, PartialEq)]
pub struct PassageVector {
    /// Index of the paper in [`Vectors::cards`].
    pub paper: usize,
    pub source: Source,
    pub page: u32,
    pub text: String,
    pub vector: Vec<f32>,
}

/// All the vectors of one model revision, in memory: what the rankings of [`crate::rank`] read.
/// Cards are sorted by Key, Passages by paper, source and page.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Vectors {
    pub cards: Vec<CardVector>,
    pub passages: Vec<PassageVector>,
}

impl Vectors {
    /// Index of the paper with this Key.
    pub fn paper_index(&self, key: &str) -> Option<usize> {
        self.cards.iter().position(|c| c.key == key)
    }
}

/// What one paper needs of a sync, read from the base and the stored rows ([`Cache::plan`]).
struct Plan {
    card: Vec<String>,
    card_hashes: Vec<String>,
    card_changed: bool,
    stored_texts: Vec<String>,
    stored_folder: Option<String>,
    passages_unchanged: usize,
    /// The pages that are new or changed, with their hash and Passages.
    changed: Vec<(Page, String, Vec<passages::Passage>)>,
    removed_pages: Vec<(Source, u32)>,
}

impl Plan {
    /// Texts to embed: the card's when it changed, and the Passages of the changed pages.
    fn to_embed(&self) -> usize {
        let card = if self.card_changed { self.card.len() } else { 0 };
        card + self.changed.iter().map(|(_, _, ps)| ps.len()).sum::<usize>()
    }
}

pub struct Cache {
    conn: Connection,
}

/// The little-endian `f32` bytes of a vector.
pub fn encode_vector(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// The vector a BLOB holds; `None` when its length is not a multiple of 4.
pub fn decode_vector(b: &[u8]) -> Option<Vec<f32>> {
    if !b.len().is_multiple_of(4) {
        return None;
    }
    Some(b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect())
}

fn text_hash(recipe: &str, text: &str) -> String {
    let digest = Sha256::digest(format!("{recipe}\n{text}").as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn page_hash(page: &Page) -> String {
    text_hash(&format!("page:{WINDOW_WORDS}:{OVERLAP_WORDS}"), &page.text)
}

impl Cache {
    /// Open the cache file at `path`, creating it and its folders when missing.
    pub fn open(path: &Path) -> Result<Cache> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let conn = Connection::open(path)?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        // Readers and one writer at a time across processes; the answer row is of no interest and
        // a lost race for the switch is harmless (the file is then already in WAL mode).
        let _ = conn.query_row("PRAGMA journal_mode=WAL", [], |r| r.get::<_, String>(0));
        Cache::init(conn)
    }

    /// A cache in memory, for tests.
    pub fn open_in_memory() -> Result<Cache> {
        let conn = Connection::open_in_memory()?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        Cache::init(conn)
    }

    fn init(mut conn: Connection) -> Result<Cache> {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version == 2 {
            tx.execute_batch("ALTER TABLE cards ADD COLUMN text TEXT NOT NULL DEFAULT '';")?;
        } else if version != SCHEMA_VERSION {
            tx.execute_batch("DROP TABLE IF EXISTS cards; DROP TABLE IF EXISTS pages; DROP TABLE IF EXISTS passages;")?;
        }
        tx.execute_batch(SCHEMA)?;
        tx.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION};"))?;
        tx.commit()?;
        Ok(Cache { conn })
    }

    /// Bring the cache of the embedder's model up to date with the base: embed the cards and
    /// pages that are new or whose text changed, and drop the papers that are gone.
    pub fn refresh(&mut self, src: &dyn FileSource, embedder: &dyn Embedder) -> Result<RefreshStats> {
        self.sync(src, embedder, None)
    }

    /// `refresh`, calling `progress(embedded, total)` first and after each paper: the texts embedded
    /// so far out of the texts to embed. It reads the base once more beforehand to know the total.
    pub fn refresh_with(
        &mut self,
        src: &dyn FileSource,
        embedder: &dyn Embedder,
        progress: &mut dyn FnMut(usize, usize),
    ) -> Result<RefreshStats> {
        self.sync(src, embedder, Some(progress))
    }

    /// `refresh` after forgetting every vector of the embedder's model and revision (`--full`).
    pub fn rebuild(&mut self, src: &dyn FileSource, embedder: &dyn Embedder) -> Result<RefreshStats> {
        self.forget(embedder)?;
        self.sync(src, embedder, None)
    }

    /// `rebuild`, reporting progress as [`Cache::refresh_with`] does.
    pub fn rebuild_with(
        &mut self,
        src: &dyn FileSource,
        embedder: &dyn Embedder,
        progress: &mut dyn FnMut(usize, usize),
    ) -> Result<RefreshStats> {
        self.forget(embedder)?;
        self.sync(src, embedder, Some(progress))
    }

    fn forget(&mut self, embedder: &dyn Embedder) -> Result<()> {
        let (model, rev) = (embedder.model_id(), embedder.revision());
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for table in ["cards", "pages", "passages"] {
            tx.execute(&format!("DELETE FROM {table} WHERE model = ?1 AND revision = ?2"), params![model, rev])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// What one paper needs: its texts, and which of them are new or changed. `None` for a paper
    /// whose Key was seen already (a second folder with that Key is ignored) or whose card cannot be read.
    fn plan(
        &self,
        src: &dyn FileSource,
        model: &str,
        rev: &str,
        paper: &papers::Paper,
        seen: &mut BTreeSet<String>,
    ) -> Result<Option<Plan>> {
        // Keys are unique in a checked base; a second folder with the same Key is ignored.
        if !seen.insert(paper.key.clone()) {
            return Ok(None);
        }
        let Ok(doc) = src.read_text(&format!("papers/{}/card.md", paper.folder)) else {
            return Ok(None);
        };
        let Ok((_, card)) = passages::card_texts(&paper.folder, &doc) else {
            return Ok(None);
        };
        let card_hashes: Vec<String> = card.iter().map(|t| text_hash(CARD_RECIPE, t)).collect();
        let pages = passages::paper_pages(src, &paper.folder);

        let (stored_hashes, stored_texts, stored_folder) = self.stored_card(model, rev, &paper.key)?;
        let stored_pages = self.stored_pages(model, rev, &paper.key)?;

        // What to embed: the card when new or changed, the windows of each new or changed page.
        let card_changed = stored_hashes != card_hashes;
        let mut passages_unchanged = 0;
        let mut changed: Vec<(Page, String, Vec<passages::Passage>)> = Vec::new();
        let removed_pages: Vec<(Source, u32)> =
            stored_pages.keys().filter(|k| !pages.iter().any(|p| (p.source, p.page) == **k)).copied().collect();
        for page in pages {
            let hash = page_hash(&page);
            match stored_pages.get(&(page.source, page.page)) {
                Some((h, n)) if *h == hash => passages_unchanged += n,
                _ => {
                    let ps = page.passages(&paper.key);
                    changed.push((page, hash, ps));
                }
            }
        }
        Ok(Some(Plan {
            card,
            card_hashes,
            card_changed,
            stored_texts,
            stored_folder,
            passages_unchanged,
            changed,
            removed_pages,
        }))
    }

    fn sync(
        &mut self,
        src: &dyn FileSource,
        embedder: &dyn Embedder,
        mut progress: Option<&mut dyn FnMut(usize, usize)>,
    ) -> Result<RefreshStats> {
        let (model, rev) = (embedder.model_id(), embedder.revision());
        let mut stats = RefreshStats::default();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let library = papers::scan(src);

        let mut total = 0;
        if progress.is_some() {
            let mut counted = BTreeSet::new();
            for paper in &library.papers {
                total += self.plan(src, model, rev, paper, &mut counted)?.map_or(0, |p| p.to_embed());
            }
        }
        let mut done = 0;
        if let Some(report) = progress.as_deref_mut() {
            report(done, total);
        }

        for paper in library.papers {
            let Some(plan) = self.plan(src, model, rev, &paper, &mut seen)? else {
                continue;
            };
            let Plan {
                card,
                card_hashes,
                card_changed,
                stored_texts,
                stored_folder,
                passages_unchanged,
                changed,
                removed_pages,
            } = plan;
            stats.passages_unchanged += passages_unchanged;

            let mut texts: Vec<&str> = Vec::new();
            if card_changed {
                texts.extend(card.iter().map(String::as_str));
            }
            for (_, _, ps) in &changed {
                texts.extend(ps.iter().map(|p| p.text.as_str()));
            }
            let mut vectors = embed_all(embedder, &texts)?.into_iter();

            let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            if card_changed {
                tx.execute(
                    "DELETE FROM cards WHERE model = ?1 AND revision = ?2 AND key = ?3",
                    params![model, rev, paper.key],
                )?;
                for (idx, hash) in card_hashes.iter().enumerate() {
                    let v = vectors.next().expect("one vector per text");
                    tx.execute(
                        "INSERT INTO cards (model, revision, key, idx, folder, title, hash, vec, text) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                        params![model, rev, paper.key, idx as i64, paper.folder, paper.title, hash, encode_vector(&v), card[idx]],
                    )?;
                    stats.cards_embedded += 1;
                }
            } else {
                stats.cards_unchanged += card_hashes.len();
                if stored_texts != card {
                    // a cache of the previous layout: the vectors stay, only the texts are written
                    for (idx, text) in card.iter().enumerate() {
                        tx.execute(
                            "UPDATE cards SET text = ?5 WHERE model = ?1 AND revision = ?2 AND key = ?3 AND idx = ?4",
                            params![model, rev, paper.key, idx as i64, text],
                        )?;
                    }
                }
                if stored_folder.as_deref() != Some(paper.folder.as_str()) {
                    tx.execute(
                        "UPDATE cards SET folder = ?4 WHERE model = ?1 AND revision = ?2 AND key = ?3",
                        params![model, rev, paper.key, paper.folder],
                    )?;
                }
            }
            for (page, hash, ps) in &changed {
                delete_page(&tx, model, rev, &paper.key, page.source, page.page)?;
                tx.execute(
                    "INSERT INTO pages (model, revision, key, source, page, hash) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![model, rev, paper.key, page.source.as_str(), page.page, hash],
                )?;
                for (idx, p) in ps.iter().enumerate() {
                    let v = vectors.next().expect("one vector per text");
                    tx.execute(
                        "INSERT INTO passages (model, revision, key, source, page, idx, text, vec) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                        params![model, rev, paper.key, page.source.as_str(), page.page, idx as i64, p.text, encode_vector(&v)],
                    )?;
                    stats.passages_embedded += 1;
                }
            }
            for (source, page) in removed_pages {
                delete_page(&tx, model, rev, &paper.key, source, page)?;
            }
            tx.commit()?;
            done += texts.len();
            if let Some(report) = progress.as_deref_mut() {
                report(done, total);
            }
        }

        stats.papers_removed = self.drop_papers_not_in(model, rev, &seen)?;
        Ok(stats)
    }

    /// The hashes and the texts of one paper's stored card texts, in order, and its stored folder.
    fn stored_card(&self, model: &str, rev: &str, key: &str) -> Result<(Vec<String>, Vec<String>, Option<String>)> {
        let mut q = self.conn.prepare(
            "SELECT hash, text, folder FROM cards WHERE model = ?1 AND revision = ?2 AND key = ?3 ORDER BY idx",
        )?;
        let (mut hashes, mut texts) = (Vec::new(), Vec::new());
        let mut folder = None;
        for row in q.query_map(params![model, rev, key], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        })? {
            let (h, t, f) = row?;
            hashes.push(h);
            texts.push(t);
            folder = Some(f);
        }
        Ok((hashes, texts, folder))
    }

    /// `(source, page) -> (hash, number of Passages stored)` of one paper.
    fn stored_pages(&self, model: &str, rev: &str, key: &str) -> Result<HashMap<(Source, u32), (String, usize)>> {
        let mut counts: HashMap<(String, u32), usize> = HashMap::new();
        let mut q = self.conn.prepare(
            "SELECT source, page, COUNT(*) FROM passages WHERE model = ?1 AND revision = ?2 AND key = ?3 GROUP BY source, page",
        )?;
        for row in q.query_map(params![model, rev, key], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)?, r.get::<_, i64>(2)?))
        })? {
            let (s, p, n) = row?;
            counts.insert((s, p), n as usize);
        }
        let mut out = HashMap::new();
        let mut q = self
            .conn
            .prepare("SELECT source, page, hash FROM pages WHERE model = ?1 AND revision = ?2 AND key = ?3")?;
        for row in q.query_map(params![model, rev, key], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)?, r.get::<_, String>(2)?))
        })? {
            let (s, p, hash) = row?;
            if let Some(source) = Source::parse(&s) {
                let n = counts.get(&(s, p)).copied().unwrap_or(0);
                out.insert((source, p), (hash, n));
            }
        }
        Ok(out)
    }

    /// Delete every row of the model whose paper Key is not in `keep`; the number of papers dropped.
    fn drop_papers_not_in(&mut self, model: &str, rev: &str, keep: &BTreeSet<String>) -> Result<usize> {
        let mut stored: BTreeSet<String> = BTreeSet::new();
        for table in ["cards", "pages", "passages"] {
            let mut q =
                self.conn.prepare(&format!("SELECT DISTINCT key FROM {table} WHERE model = ?1 AND revision = ?2"))?;
            for key in q.query_map(params![model, rev], |r| r.get::<_, String>(0))? {
                stored.insert(key?);
            }
        }
        let gone: Vec<&String> = stored.iter().filter(|k| !keep.contains(*k)).collect();
        if gone.is_empty() {
            return Ok(0);
        }
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for key in &gone {
            for table in ["cards", "pages", "passages"] {
                tx.execute(
                    &format!("DELETE FROM {table} WHERE model = ?1 AND revision = ?2 AND key = ?3"),
                    params![model, rev, key],
                )?;
            }
        }
        tx.commit()?;
        Ok(gone.len())
    }

    /// Every vector of the model and revision, for ranking.
    pub fn load(&self, model: &str, revision: &str) -> Result<Vectors> {
        let corrupt = || Error::Dimension("a stored vector is not a whole number of f32".into());
        let mut out = Vectors::default();
        let mut index: BTreeMap<String, usize> = BTreeMap::new();
        let mut q = self.conn.prepare(
            "SELECT key, folder, title, vec, text FROM cards WHERE model = ?1 AND revision = ?2 ORDER BY key, idx",
        )?;
        for row in q.query_map(params![model, revision], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Vec<u8>>(3)?,
                r.get::<_, String>(4)?,
            ))
        })? {
            let (key, folder, title, blob, text) = row?;
            let vector = decode_vector(&blob).ok_or_else(corrupt)?;
            match index.get(&key) {
                Some(&i) => {
                    out.cards[i].vectors.push(vector);
                    out.cards[i].texts.push(text);
                }
                None => {
                    index.insert(key.clone(), out.cards.len());
                    out.cards.push(CardVector { key, folder, title, vectors: vec![vector], texts: vec![text] });
                }
            }
        }
        let mut q = self.conn.prepare(
            "SELECT key, source, page, text, vec FROM passages WHERE model = ?1 AND revision = ?2 ORDER BY key, source, page, idx",
        )?;
        for row in q.query_map(params![model, revision], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, u32>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Vec<u8>>(4)?,
            ))
        })? {
            let (key, source, page, text, blob) = row?;
            let (Some(&paper), Some(source)) = (index.get(&key), Source::parse(&source)) else {
                continue;
            };
            out.passages.push(PassageVector {
                paper,
                source,
                page,
                text,
                vector: decode_vector(&blob).ok_or_else(corrupt)?,
            });
        }
        Ok(out)
    }
}

fn delete_page(tx: &Transaction, model: &str, rev: &str, key: &str, source: Source, page: u32) -> Result<()> {
    for table in ["passages", "pages"] {
        tx.execute(
            &format!(
                "DELETE FROM {table} WHERE model = ?1 AND revision = ?2 AND key = ?3 AND source = ?4 AND page = ?5"
            ),
            params![model, rev, key, source.as_str(), page],
        )?;
    }
    Ok(())
}

/// Embed `texts` in batches, checking the embedder answers one vector per text, all the same size.
fn embed_all(embedder: &dyn Embedder, texts: &[&str]) -> Result<Vec<Vec<f32>>> {
    let mut out: Vec<Vec<f32>> = Vec::with_capacity(texts.len());
    for chunk in texts.chunks(EMBED_BATCH) {
        let got = embedder.embed_documents(chunk)?;
        if got.len() != chunk.len() {
            return Err(Error::Dimension(format!("{} vectors for {} texts", got.len(), chunk.len())));
        }
        out.extend(got);
    }
    if let Some(first) = out.first() {
        let dim = first.len();
        if dim == 0 || out.iter().any(|v| v.len() != dim) {
            return Err(Error::Dimension("the embedder's vectors differ in size".into()));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{FakeEmbedder, MODEL_ID, REVISION};
    use merlit_core::MemSource;
    use std::path::PathBuf;

    fn cache_file(root: &Path) -> PathBuf {
        root.join("vectors.sqlite")
    }

    fn card(key: &str, title: &str) -> String {
        format!("---\nkey: {key}\ntitle: \"{title}\"\ntags: [flash]\n---\n\n## One-line summary\nSummary of {title}.\n\n## Key findings\n- Finding.\n")
    }

    fn base() -> MemSource {
        let mut m = MemSource::new();
        m.insert("papers/a/card.md", card("A_1", "Oxygen depletion"));
        m.insert(
            "papers/a/a.lite.md",
            "<!-- page 1 -->\nfirst page of a about oxygen\n<!-- page 2 -->\nsecond page of a about dose rate\n",
        );
        m.insert("papers/a/a.si.lite.md", "<!-- page 1 -->\nsupplement of a\n");
        m.insert("papers/b/card.md", card("B_2", "Pulse structure"));
        m.insert("papers/b/b.lite.md", "<!-- page 1 -->\npulse length and frequency\n");
        m
    }

    #[test]
    fn vectors_round_trip_as_little_endian_blobs() {
        let v = vec![1.0f32, -0.5, 0.25];
        let b = encode_vector(&v);
        assert_eq!(&b[..4], &1.0f32.to_le_bytes());
        assert_eq!(decode_vector(&b), Some(v));
        assert_eq!(decode_vector(&[1, 2, 3]), None);
    }

    // scenario: search/Second refresh embeds nothing
    #[test]
    fn first_refresh_embeds_everything_and_second_embeds_nothing() {
        let (src, e) = (base(), FakeEmbedder::new());
        let mut cache = Cache::open_in_memory().unwrap();
        let s1 = cache.refresh(&src, &e).unwrap();
        // 2 cards of 2 texts each (head + one finding); passages: a p1, a p2, a si p1, b p1
        assert_eq!((s1.cards_embedded, s1.passages_embedded, s1.embedded()), (4, 4, 8));
        assert_eq!(e.texts_embedded(), 8);
        let s2 = cache.refresh(&src, &e).unwrap();
        assert_eq!((s2.embedded(), s2.cards_unchanged, s2.passages_unchanged), (0, 4, 4));
        assert_eq!(e.texts_embedded(), 8, "a second refresh must embed 0 texts");
        let v = cache.load(MODEL_ID, REVISION).unwrap();
        assert_eq!(v.cards.iter().map(|c| c.key.as_str()).collect::<Vec<_>>(), ["A_1", "B_2"]);
        assert_eq!(v.passages.len(), 4);
        assert!(v.cards.iter().all(|c| c.vectors.len() == 2 && c.vectors.iter().all(|x| x.len() == crate::fake::DIM)));
        assert_eq!((v.passages[0].paper, v.passages[0].source, v.passages[0].page), (0, Source::Main, 1));
        assert_eq!((v.passages[2].source, v.passages[2].page), (Source::Si, 1));
    }

    #[test]
    fn refresh_with_reports_the_texts_embedded_out_of_the_total() {
        let (src, e) = (base(), FakeEmbedder::new());
        let mut cache = Cache::open_in_memory().unwrap();
        let mut seen = Vec::new();
        cache.refresh_with(&src, &e, &mut |done, total| seen.push((done, total))).unwrap();
        // 8 texts to embed: the start, then one report per paper (a: 2 + 3, b: 2 + 1)
        assert_eq!(seen, [(0, 8), (5, 8), (8, 8)]);
        let mut again = Vec::new();
        cache.refresh_with(&src, &e, &mut |done, total| again.push((done, total))).unwrap();
        assert_eq!(again, [(0, 0), (0, 0), (0, 0)], "nothing to embed");
    }

    // scenario: search/Edited card embeds only the card
    #[test]
    fn a_card_keeps_one_vector_per_text_and_a_new_finding_re_embeds_the_card() {
        let (mut src, e) = (base(), FakeEmbedder::new());
        let mut cache = Cache::open_in_memory().unwrap();
        cache.refresh(&src, &e).unwrap();
        // a second finding: the card goes from 2 to 3 texts, all re-embedded; passages untouched
        src.insert(
            "papers/b/card.md",
            "---
key: B_2
title: \"Pulse structure\"
tags: [flash]
---

## One-line summary
Summary of Pulse structure.

## Key findings
- Finding.
- Another.
",
        );
        let s = cache.refresh(&src, &e).unwrap();
        assert_eq!((s.cards_embedded, s.passages_embedded), (3, 0));
        let v = cache.load(MODEL_ID, REVISION).unwrap();
        assert_eq!(v.cards[1].vectors.len(), 3);
        // a card cut down to its head text (no Key findings) keeps one vector
        src.insert(
            "papers/b/card.md",
            "---
key: B_2
title: \"Pulse structure\"
tags: [flash]
---

## One-line summary
S.
",
        );
        cache.refresh(&src, &e).unwrap();
        assert_eq!(cache.load(MODEL_ID, REVISION).unwrap().cards[1].vectors.len(), 1);
    }

    #[test]
    fn a_cache_of_the_old_schema_is_discarded_and_rebuilt() {
        let root = std::env::temp_dir().join(format!("merlit-semantic-schema-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (src, e) = (base(), FakeEmbedder::new());
        {
            let mut cache = Cache::open(&cache_file(&root)).unwrap();
            cache.refresh(&src, &e).unwrap();
        }
        // make it look like a version-1 file: one card row per paper, no idx column
        {
            let conn = Connection::open(cache_file(&root)).unwrap();
            conn.execute_batch(
                "DROP TABLE cards; CREATE TABLE cards (model TEXT NOT NULL, revision TEXT NOT NULL, key TEXT NOT NULL,                  folder TEXT NOT NULL, title TEXT NOT NULL, hash TEXT NOT NULL, vec BLOB NOT NULL, PRIMARY KEY (model, revision, key)) WITHOUT ROWID;                  PRAGMA user_version = 1;",
            )
            .unwrap();
        }
        let mut again = Cache::open(&cache_file(&root)).unwrap();
        assert!(again.load(MODEL_ID, REVISION).unwrap().cards.is_empty(), "the old rows are gone");
        assert_eq!(again.refresh(&src, &e).unwrap().embedded(), 8, "everything is embedded again");
        drop(again);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn card_texts_are_stored_and_loaded_with_their_vectors() {
        let (src, e) = (base(), FakeEmbedder::new());
        let mut cache = Cache::open_in_memory().unwrap();
        cache.refresh(&src, &e).unwrap();
        let v = cache.load(MODEL_ID, REVISION).unwrap();
        let a = &v.cards[0];
        assert_eq!(a.texts.len(), a.vectors.len());
        assert!(
            a.texts[0].starts_with("Oxygen depletion") && a.texts[0].contains("Summary of Oxygen depletion."),
            "{:?}",
            a.texts[0]
        );
        assert_eq!(
            a.texts[1],
            "Oxygen depletion
Finding."
        );
    }

    #[test]
    fn a_cache_of_schema_2_keeps_its_vectors_and_only_gains_the_card_texts() {
        let root = std::env::temp_dir().join(format!("merlit-semantic-schema2-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (src, e) = (base(), FakeEmbedder::new());
        {
            let mut cache = Cache::open(&cache_file(&root)).unwrap();
            cache.refresh(&src, &e).unwrap();
        }
        // make it a version-2 file: no `text` column on the cards
        {
            let conn = Connection::open(cache_file(&root)).unwrap();
            conn.execute_batch("ALTER TABLE cards DROP COLUMN text; PRAGMA user_version = 2;").unwrap();
        }
        let mut again = Cache::open(&cache_file(&root)).unwrap();
        let before = again.load(MODEL_ID, REVISION).unwrap();
        assert_eq!(before.cards.len(), 2, "the vectors are kept");
        assert!(before.cards.iter().all(|c| c.texts.iter().all(String::is_empty)), "the texts are not known yet");
        let stats = again.refresh(&src, &e).unwrap();
        assert_eq!(stats.embedded(), 0, "filling the texts embeds nothing");
        let after = again.load(MODEL_ID, REVISION).unwrap();
        assert!(after.cards.iter().all(|c| c.texts.len() == 2 && c.texts.iter().all(|t| !t.is_empty())));
        assert_eq!(
            after.cards.iter().map(|c| &c.vectors).collect::<Vec<_>>(),
            before.cards.iter().map(|c| &c.vectors).collect::<Vec<_>>()
        );
        drop(again);
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: search/Edited page embeds only that page
    #[test]
    fn editing_one_page_re_embeds_only_it() {
        let (mut src, e) = (base(), FakeEmbedder::new());
        let mut cache = Cache::open_in_memory().unwrap();
        cache.refresh(&src, &e).unwrap();
        src.insert(
            "papers/a/a.lite.md",
            "<!-- page 1 -->\nfirst page of a about oxygen\n<!-- page 2 -->\nsecond page EDITED\n",
        );
        let s = cache.refresh(&src, &e).unwrap();
        assert_eq!((s.cards_embedded, s.passages_embedded), (0, 1));
        assert_eq!(s.passages_unchanged, 3);
        let v = cache.load(MODEL_ID, REVISION).unwrap();
        assert!(v.passages.iter().any(|p| p.text == "second page EDITED"));
        assert!(!v.passages.iter().any(|p| p.text.contains("dose rate")));
    }

    // scenario: search/Edited card embeds only the card
    // scenario: search/Removed paper or page is dropped
    #[test]
    fn editing_a_card_re_embeds_only_the_card_and_a_removed_page_is_dropped() {
        let (mut src, e) = (base(), FakeEmbedder::new());
        let mut cache = Cache::open_in_memory().unwrap();
        cache.refresh(&src, &e).unwrap();
        src.insert("papers/b/card.md", card("B_2", "Pulse structure revised"));
        let s = cache.refresh(&src, &e).unwrap();
        assert_eq!((s.cards_embedded, s.passages_embedded), (2, 0));
        assert_eq!(cache.load(MODEL_ID, REVISION).unwrap().cards[1].title, "Pulse structure revised");
        // page 2 of a disappears: no re-embedding, its passage goes
        src.insert("papers/a/a.lite.md", "<!-- page 1 -->\nfirst page of a about oxygen\n");
        let s = cache.refresh(&src, &e).unwrap();
        assert_eq!(s.embedded(), 0);
        assert_eq!(cache.load(MODEL_ID, REVISION).unwrap().passages.len(), 3);
    }

    // scenario: search/Removed paper or page is dropped
    // scenario: search/Rebuild embeds everything
    #[test]
    fn removed_papers_are_dropped_and_rebuild_re_embeds_all() {
        let (mut src, e) = (base(), FakeEmbedder::new());
        let mut cache = Cache::open_in_memory().unwrap();
        cache.refresh(&src, &e).unwrap();
        assert!(src.remove("papers/b/card.md") && src.remove("papers/b/b.lite.md"));
        let s = cache.refresh(&src, &e).unwrap();
        assert_eq!((s.papers_removed, s.embedded()), (1, 0));
        let v = cache.load(MODEL_ID, REVISION).unwrap();
        assert_eq!((v.cards.len(), v.passages.len()), (1, 3));
        assert!(v.paper_index("B_2").is_none());
        let before = e.texts_embedded();
        let s = cache.rebuild(&src, &e).unwrap();
        assert_eq!((s.cards_embedded, s.passages_embedded), (2, 3));
        assert_eq!(e.texts_embedded(), before + 5);
    }

    #[test]
    fn a_new_revision_is_a_separate_cache_entry() {
        struct Rev2(FakeEmbedder);
        impl Embedder for Rev2 {
            fn embed_documents(&self, t: &[&str]) -> Result<Vec<Vec<f32>>> {
                self.0.embed_documents(t)
            }
            fn embed_query(&self, q: &str) -> Result<Vec<f32>> {
                self.0.embed_query(q)
            }
            fn model_id(&self) -> &str {
                MODEL_ID
            }
            fn revision(&self) -> &str {
                "2"
            }
        }
        let (src, e1, e2) = (base(), FakeEmbedder::new(), Rev2(FakeEmbedder::new()));
        let mut cache = Cache::open_in_memory().unwrap();
        cache.refresh(&src, &e1).unwrap();
        assert_eq!(cache.refresh(&src, &e2).unwrap().embedded(), 8);
        assert_eq!(cache.refresh(&src, &e1).unwrap().embedded(), 0);
        assert_eq!(cache.load(MODEL_ID, "2").unwrap().cards.len(), 2);
        assert!(cache.load(MODEL_ID, "3").unwrap().cards.is_empty());
    }

    #[test]
    fn a_wrong_number_of_vectors_is_an_error_and_writes_nothing() {
        struct Broken;
        impl Embedder for Broken {
            fn embed_documents(&self, _: &[&str]) -> Result<Vec<Vec<f32>>> {
                Ok(vec![])
            }
            fn embed_query(&self, _: &str) -> Result<Vec<f32>> {
                Ok(vec![])
            }
            fn model_id(&self) -> &str {
                "broken"
            }
            fn revision(&self) -> &str {
                "1"
            }
        }
        let mut cache = Cache::open_in_memory().unwrap();
        assert!(matches!(cache.refresh(&base(), &Broken), Err(Error::Dimension(_))));
        assert!(cache.load("broken", "1").unwrap().cards.is_empty());
    }

    #[test]
    fn the_cache_file_is_created_under_the_root_and_reopened() {
        let root = std::env::temp_dir().join(format!("merlit-semantic-cache-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (src, e) = (base(), FakeEmbedder::new());
        {
            let mut cache = Cache::open(&cache_file(&root)).unwrap();
            assert_eq!(cache.refresh(&src, &e).unwrap().embedded(), 8);
        }
        assert!(cache_file(&root).is_file());
        let mut again = Cache::open(&cache_file(&root)).unwrap();
        assert_eq!(again.refresh(&src, &e).unwrap().embedded(), 0);
        drop(again);
        let _ = fs::remove_dir_all(&root);
    }
}
