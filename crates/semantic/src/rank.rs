//! The rankings: **Semantic search**, **Hybrid search** and **Related papers**, over the vectors
//! of the Vector cache loaded in memory ([`Vectors`]), plus the result DTOs the CLI, the MCP
//! server and the Dashboard share (with `ts`, their TypeScript types are generated from these).
//!
//! Vectors are L2-normalised, so cosine similarity is the dot product, computed brute force.
//! Hits below [`MIN_SIMILARITY`] are dropped, as in endnote-mcp.
//!
//! - Semantic search ranks papers by reciprocal rank fusion (RRF, k = 60) of two lists: papers by
//!   their card score ([`card_score`]: the head Card vector blended with the best finding Card
//!   vector) against the query, and papers by their best Passage's similarity.
//! - Hybrid search fuses a third list in: the BM25 term ranking of [`crate::Bm25Index`].
//! - Related papers lists the papers nearest to a paper, the paper excluded, comparing the
//!   re-normalised mean of each paper's Card vectors ([`CardVector::mean`]).
//!
//! Each hit carries up to [`PASSAGES_PER_PAPER`] of the paper's best Passages.
//!
//! Semantic and Hybrid search can then **rerank** (the `_with` functions given a [`Reranker`]): the
//! candidate texts of the top papers of the ranking above ([`RERANK_CANDIDATES`] of them: each
//! paper's best Passages and best card text) are scored against the query by the cross-encoder,
//! and the papers with a scored candidate are reordered by [`blend`] (RRF of their earlier rank and
//! their rank by best reranker score); the rest follow in their earlier order. Related papers is
//! never reranked.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use serde::Serialize;

use crate::bm25::Bm25Index;
use crate::cache::{CardVector, Vectors};
use crate::passages::Source;
use crate::rerank::Reranker;
use crate::{Embedder, Error, Result};

/// The RRF constant: a paper at rank `r` (1-based) in a list adds `1 / (RRF_K + r)`.
pub const RRF_K: f64 = 60.0;
/// Cosine similarity under which a card or Passage hit is dropped.
pub const MIN_SIMILARITY: f32 = 0.1;
/// Passages listed per paper.
pub const PASSAGES_PER_PAPER: usize = 3;
/// Weight of the head Card vector (title, summary, tags) in the card score; the best finding
/// Card vector takes the rest. Chosen on `semantic-eval` among 0.3, 0.5 and 0.7 (ticket 04,
/// correction pass 1): scoring by the best vector alone (max) was worse than the head alone.
pub const HEAD_WEIGHT: f32 = 0.7;
/// Candidate texts (Passages and card texts) a reranker scores per search. 30 rather than 50
/// halves the time for the same metrics (ticket 05, correction pass 1).
pub const RERANK_CANDIDATES: usize = 30;
/// Passages of each paper offered to the reranker (its best by similarity); the paper's best
/// card text is offered besides.
pub const RERANK_PASSAGES_PER_PAPER: usize = 2;

/// One Passage of a result.
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PassageHit {
    pub source: Source,
    /// PDF page index (of the supplement PDF when `source` is `si`).
    pub page: u32,
    /// Cosine similarity to the query.
    pub similarity: f32,
    /// The reranker's score of this Passage (a raw logit: only comparable within one search);
    /// absent when the search was not reranked or this Passage was not among its candidates.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rerank_score: Option<f32>,
    pub text: String,
}

/// One paper of a Semantic or Hybrid search.
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PaperHit {
    pub key: String,
    pub folder: String,
    pub title: String,
    /// The RRF score of the search before reranking (higher is better). A reranked search is
    /// ordered by the blend of this rank and the rank by `rerank_score`, the papers with no
    /// `rerank_score` following in the order of this score.
    pub score: f64,
    /// The best reranker score among this paper's candidate texts (its best Passages and card
    /// text); absent when the search was not reranked or none of its texts was a candidate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rerank_score: Option<f32>,
    /// The paper's card score for the query (0.7 times the head Card vector's similarity plus 0.3
    /// times the best finding Card vector's; the head's alone for a card without findings); null
    /// when it fell below the cut-off (a paper found by its text only).
    pub card_similarity: Option<f32>,
    /// The paper's best Passages, best first; empty when none reached the cut-off.
    pub passages: Vec<PassageHit>,
}

#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SemanticResult {
    pub query: String,
    /// True when the BM25 term ranking took part.
    pub hybrid: bool,
    /// True when a reranker reordered the candidates.
    pub reranked: bool,
    pub papers: Vec<PaperHit>,
}

/// One paper of a Related papers lookup.
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RelatedHit {
    pub key: String,
    pub folder: String,
    pub title: String,
    /// Cosine similarity of the mean of its Card vectors to that of the paper's own.
    pub similarity: f32,
}

#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RelatedResult {
    /// The paper asked about.
    pub key: String,
    pub papers: Vec<RelatedHit>,
}

/// Reciprocal rank fusion: each list is item ids best first; the answer is `(id, score)`, best
/// first, ties by lower id. An item missing from a list gets nothing from it.
pub fn rrf(lists: &[&[usize]]) -> Vec<(usize, f64)> {
    let mut scores: BTreeMap<usize, f64> = BTreeMap::new();
    for list in lists {
        for (rank0, id) in list.iter().enumerate() {
            *scores.entry(*id).or_default() += 1.0 / (RRF_K + rank0 as f64 + 1.0);
        }
    }
    let mut out: Vec<(usize, f64)> = scores.into_iter().collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    out
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// The card score of a paper for the query `q`: [`HEAD_WEIGHT`] times the similarity of its head
/// Card vector (title, summary, tags: the first) plus the rest times that of its best finding
/// Card vector (the others); the head's alone when the card has no findings.
pub fn card_score(card: &CardVector, q: &[f32]) -> f32 {
    let Some((head, findings)) = card.vectors.split_first() else {
        return f32::NEG_INFINITY;
    };
    let head = dot(head, q);
    match findings.iter().map(|v| dot(v, q)).reduce(f32::max) {
        Some(best) => HEAD_WEIGHT * head + (1.0 - HEAD_WEIGHT) * best,
        None => head,
    }
}

fn by_similarity_desc(a: f32, b: f32) -> Ordering {
    b.total_cmp(&a)
}

fn check_dimension(vectors: &Vectors, query: &[f32]) -> Result<()> {
    let sizes = vectors
        .cards
        .iter()
        .flat_map(|c| c.vectors.iter().map(Vec::len))
        .chain(vectors.passages.iter().map(|p| p.vector.len()));
    for n in sizes {
        if n != query.len() {
            return Err(Error::Dimension(format!("the query has {} dimensions, a stored vector {n}", query.len())));
        }
    }
    Ok(())
}

/// Embed the query: one normalised vector, made as the model makes a query (not a document).
fn embed_query(embedder: &dyn Embedder, query: &str) -> Result<Vec<f32>> {
    embedder.embed_query(query)
}

/// Papers ranked by the semantic search of `query`: RRF of the card ranking and the best-Passage ranking.
pub fn semantic_search(
    vectors: &Vectors,
    embedder: &dyn Embedder,
    query: &str,
    limit: usize,
) -> Result<SemanticResult> {
    search(vectors, None, embedder, None, query, limit)
}

/// [`semantic_search`], reranked when a `reranker` is given.
pub fn semantic_search_with(
    vectors: &Vectors,
    embedder: &dyn Embedder,
    reranker: Option<&dyn Reranker>,
    query: &str,
    limit: usize,
) -> Result<SemanticResult> {
    search(vectors, None, embedder, reranker, query, limit)
}

/// Papers ranked by Hybrid search of `query`: RRF of the BM25, card and best-Passage rankings.
pub fn hybrid_search(
    vectors: &Vectors,
    bm25: &Bm25Index,
    embedder: &dyn Embedder,
    query: &str,
    limit: usize,
) -> Result<SemanticResult> {
    search(vectors, Some(bm25), embedder, None, query, limit)
}

/// [`hybrid_search`], reranked when a `reranker` is given.
pub fn hybrid_search_with(
    vectors: &Vectors,
    bm25: &Bm25Index,
    embedder: &dyn Embedder,
    reranker: Option<&dyn Reranker>,
    query: &str,
    limit: usize,
) -> Result<SemanticResult> {
    search(vectors, Some(bm25), embedder, reranker, query, limit)
}

/// What the reranker scored: the candidate texts offered for the top papers of a search, and
/// the score of each.
struct Reranked {
    /// Best score per paper (a paper index), over its candidate texts.
    paper: BTreeMap<usize, f32>,
    /// Score per Passage index (an index into [`Vectors::passages`]).
    passage: BTreeMap<usize, f32>,
}

/// Offer the candidate texts of the papers in `fused` order to the reranker, [`RERANK_CANDIDATES`]
/// at most: per paper its best card text (the Card vector nearest to the query) and its
/// [`RERANK_PASSAGES_PER_PAPER`] best Passages.
fn rerank(
    reranker: &dyn Reranker,
    vectors: &Vectors,
    per_paper: &BTreeMap<usize, Vec<(f32, usize)>>,
    q: &[f32],
    query: &str,
    fused: &[(usize, f64)],
) -> Result<Reranked> {
    // (paper, Passage index when the text is a Passage, text)
    let mut candidates: Vec<(usize, Option<usize>, &str)> = Vec::new();
    for &(paper, _) in fused {
        if candidates.len() >= RERANK_CANDIDATES {
            break;
        }
        let card = &vectors.cards[paper];
        let nearest =
            card.vectors.iter().zip(&card.texts).map(|(v, t)| (dot(v, q), t)).max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, text)) = nearest {
            candidates.push((paper, None, text));
        }
        for &(_, i) in per_paper.get(&paper).into_iter().flatten().take(RERANK_PASSAGES_PER_PAPER) {
            candidates.push((paper, Some(i), vectors.passages[i].text.as_str()));
        }
    }
    candidates.truncate(RERANK_CANDIDATES);
    let texts: Vec<&str> = candidates.iter().map(|c| c.2).collect();
    let scores = reranker.score(query, &texts)?;
    if scores.len() != texts.len() {
        return Err(Error::Dimension(format!("the reranker scored {} of {} texts", scores.len(), texts.len())));
    }
    let mut out = Reranked { paper: BTreeMap::new(), passage: BTreeMap::new() };
    for ((paper, passage, _), score) in candidates.into_iter().zip(scores) {
        let best = out.paper.entry(paper).or_insert(score);
        *best = best.max(score);
        if let Some(i) = passage {
            out.passage.insert(i, score);
        }
    }
    Ok(out)
}

/// The order of the reranked papers: RRF (with the constant [`RRF_K`], as the search fuses its own
/// lists) of two rankings of the same papers, the one before reranking (`scored`, in that order)
/// and the one by best reranker score. A paper both rankings like goes first; one the
/// cross-encoder alone loves (or hates) is pulled back towards its earlier rank. Ties keep the
/// earlier order. Chosen on `semantic-eval` over the cross-encoder's order alone and over weighted
/// sums of the two scores (ticket 05, correction pass 1: `notes/eval-rerank.txt`).
fn blend(scored: Vec<(usize, f64)>, ce: &BTreeMap<usize, f32>) -> Vec<(usize, f64)> {
    let mut by_ce: Vec<usize> = scored.iter().map(|s| s.0).collect();
    by_ce.sort_by(|a, b| ce[b].total_cmp(&ce[a]));
    let mut keyed: Vec<(f64, (usize, f64))> = scored
        .into_iter()
        .enumerate()
        .map(|(before, s)| {
            let after = by_ce.iter().position(|p| *p == s.0).unwrap_or(by_ce.len());
            (1.0 / (RRF_K + before as f64 + 1.0) + 1.0 / (RRF_K + after as f64 + 1.0), s)
        })
        .collect();
    keyed.sort_by(|a, b| b.0.total_cmp(&a.0));
    keyed.into_iter().map(|k| k.1).collect()
}

fn search(
    vectors: &Vectors,
    bm25: Option<&Bm25Index>,
    embedder: &dyn Embedder,
    reranker: Option<&dyn Reranker>,
    query: &str,
    limit: usize,
) -> Result<SemanticResult> {
    let mut result =
        SemanticResult { query: query.to_string(), hybrid: bm25.is_some(), reranked: false, papers: Vec::new() };
    if query.trim().is_empty() || limit == 0 {
        return Ok(result);
    }
    let q = embed_query(embedder, query)?;
    check_dimension(vectors, &q)?;

    // Card ranking: a paper counts by its card score (head vector blended with its best finding).
    let card_sim: Vec<f32> = vectors.cards.iter().map(|c| card_score(c, &q)).collect();
    let mut by_card: Vec<usize> = (0..card_sim.len()).filter(|&i| card_sim[i] >= MIN_SIMILARITY).collect();
    by_card.sort_by(|&a, &b| by_similarity_desc(card_sim[a], card_sim[b]).then(a.cmp(&b)));

    // Passages: similarity of each, then per paper the best ones.
    let mut per_paper: BTreeMap<usize, Vec<(f32, usize)>> = BTreeMap::new();
    for (i, p) in vectors.passages.iter().enumerate() {
        let s = dot(&p.vector, &q);
        if s >= MIN_SIMILARITY {
            per_paper.entry(p.paper).or_default().push((s, i));
        }
    }
    for list in per_paper.values_mut() {
        list.sort_by(|a, b| by_similarity_desc(a.0, b.0).then(a.1.cmp(&b.1)));
    }
    let mut by_passage: Vec<usize> = per_paper.keys().copied().collect();
    by_passage.sort_by(|&a, &b| by_similarity_desc(per_paper[&a][0].0, per_paper[&b][0].0).then(a.cmp(&b)));

    // BM25 ranking, as paper indexes (a paper the cache does not know is left out).
    let by_text: Vec<usize> = match bm25 {
        Some(index) => index.rank(query).iter().filter_map(|(key, _)| vectors.paper_index(key)).collect(),
        None => Vec::new(),
    };

    let mut lists: Vec<&[usize]> = vec![&by_card, &by_passage];
    if bm25.is_some() {
        lists.push(&by_text);
    }
    let mut fused = rrf(&lists);

    // Reranking: the papers with a scored text come first, in the blend order of [`blend`]; the
    // others follow in RRF order.
    let reranked = match reranker {
        Some(r) => Some(rerank(r, vectors, &per_paper, &q, query, &fused)?),
        None => None,
    };
    if let Some(rr) = &reranked {
        let (mut scored, unscored): (Vec<_>, Vec<_>) =
            fused.iter().copied().partition(|(p, _)| rr.paper.contains_key(p));
        scored = blend(scored, &rr.paper);
        scored.extend(unscored);
        fused = scored;
        result.reranked = true;
    }

    for (paper, score) in fused.into_iter().take(limit) {
        let card = &vectors.cards[paper];
        let mut list: Vec<(f32, usize)> =
            per_paper.get(&paper).map(|l| l.iter().take(PASSAGES_PER_PAPER).copied().collect()).unwrap_or_default();
        if let Some(rr) = &reranked {
            // the scored Passages first, best score first; the others keep their similarity order
            list.sort_by(|a, b| match (rr.passage.get(&a.1), rr.passage.get(&b.1)) {
                (Some(x), Some(y)) => y.total_cmp(x),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            });
        }
        let passages = list
            .into_iter()
            .map(|(similarity, i)| {
                let p = &vectors.passages[i];
                PassageHit {
                    source: p.source,
                    page: p.page,
                    similarity,
                    rerank_score: reranked.as_ref().and_then(|rr| rr.passage.get(&i).copied()),
                    text: p.text.clone(),
                }
            })
            .collect();
        result.papers.push(PaperHit {
            key: card.key.clone(),
            folder: card.folder.clone(),
            title: card.title.clone(),
            score,
            rerank_score: reranked.as_ref().and_then(|rr| rr.paper.get(&paper).copied()),
            card_similarity: (card_sim[paper] >= MIN_SIMILARITY).then_some(card_sim[paper]),
            passages,
        });
    }
    Ok(result)
}

/// The papers nearest to the paper `key`, nearest first, the paper itself excluded: cosine of the
/// re-normalised mean of the Card vectors of each. An unknown Key (no Card vector in the cache)
/// is an error.
pub fn related(vectors: &Vectors, key: &str, limit: usize) -> Result<RelatedResult> {
    let me = vectors.paper_index(key).ok_or_else(|| Error::UnknownKey(key.to_string()))?;
    let mine = vectors.cards[me].mean();
    let mut sims: Vec<(f32, usize)> = Vec::new();
    for (i, c) in vectors.cards.iter().enumerate() {
        if i == me {
            continue;
        }
        let theirs = c.mean();
        if theirs.len() != mine.len() {
            return Err(Error::Dimension(format!("{} and {} have vectors of different sizes", key, c.key)));
        }
        sims.push((dot(&theirs, &mine), i));
    }
    sims.sort_by(|a, b| by_similarity_desc(a.0, b.0).then(a.1.cmp(&b.1)));
    let papers = sims
        .into_iter()
        .take(limit)
        .map(|(similarity, i)| {
            let c = &vectors.cards[i];
            RelatedHit { key: c.key.clone(), folder: c.folder.clone(), title: c.title.clone(), similarity }
        })
        .collect();
    Ok(RelatedResult { key: key.to_string(), papers })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::{Cache, CardVector, PassageVector};
    use crate::fake::{FakeEmbedder, MODEL_ID, REVISION};
    use crate::rerank::fake::FakeReranker;
    use merlit_core::MemSource;

    fn card(key: &str, title: &str, summary: &str) -> String {
        format!("---\nkey: {key}\ntitle: \"{title}\"\ntags: [flash]\n---\n\n## One-line summary\n{summary}\n\n## Key findings\n- {summary}\n")
    }

    fn corpus() -> MemSource {
        let mut m = MemSource::new();
        m.insert(
            "papers/a/card.md",
            card("A_1", "Oxygen depletion", "Oxygen depletion in irradiated water protects normal tissue"),
        );
        m.insert("papers/a/a.lite.md", "<!-- page 1 -->\nfunding acknowledgements and authors\n<!-- page 2 -->\noxygen depletion was measured in water under ultra high dose rate\n<!-- page 3 -->\nthe oxygen level fell with dose\n");
        m.insert("papers/a/a.si.lite.md", "<!-- page 1 -->\noxygen sensor calibration details\n");
        m.insert(
            "papers/b/card.md",
            card("B_2", "Pulse structure", "Pulse length and repetition frequency of the electron beam"),
        );
        m.insert("papers/b/b.lite.md", "<!-- page 1 -->\nthe pulse length was one microsecond\n");
        m.insert(
            "papers/c/card.md",
            card("C_3", "Oxygen and pulses", "Oxygen depletion depends on the pulse structure of the beam"),
        );
        m.insert("papers/c/c.lite.md", "<!-- page 1 -->\ndepletion with pulse structure and oxygen\n");
        m
    }

    fn loaded() -> (MemSource, FakeEmbedder, Vectors) {
        let (src, e) = (corpus(), FakeEmbedder::new());
        let mut cache = Cache::open_in_memory().unwrap();
        cache.refresh(&src, &e).unwrap();
        let v = cache.load(MODEL_ID, REVISION).unwrap();
        (src, e, v)
    }

    #[test]
    fn rrf_orders_by_summed_reciprocal_ranks() {
        // 1 is 2nd then 1st; 2 is 3rd then 2nd; 0 is only 1st in one list.
        let out = rrf(&[&[0, 1, 2], &[1, 2]]);
        assert_eq!(out.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [1, 2, 0]);
        assert!((out[0].1 - (1.0 / 62.0 + 1.0 / 61.0)).abs() < 1e-12);
        assert!((out[2].1 - 1.0 / 61.0).abs() < 1e-12);
        // equal scores: lower id first; an empty list changes nothing
        assert_eq!(rrf(&[&[3], &[2], &[]]).iter().map(|(i, _)| *i).collect::<Vec<_>>(), [2, 3]);
        assert!(rrf(&[]).is_empty());
    }

    // scenario: search/Paper and best passages are found
    #[test]
    fn semantic_search_finds_the_paper_and_its_passages() {
        let (_, e, v) = loaded();
        let r = semantic_search(&v, &e, "oxygen depletion in water", 10).unwrap();
        assert!(!r.hybrid && r.query == "oxygen depletion in water");
        assert_eq!(r.papers[0].key, "A_1");
        let a = &r.papers[0];
        assert!(a.card_similarity.unwrap() > 0.3);
        assert!(a.passages.len() <= PASSAGES_PER_PAPER && !a.passages.is_empty());
        // best passage first: page 2 shares the most words with the query
        assert_eq!((a.passages[0].source, a.passages[0].page), (Source::Main, 2));
        assert!(a.passages.windows(2).all(|w| w[0].similarity >= w[1].similarity));
        assert!(a.passages.iter().all(|p| p.similarity >= MIN_SIMILARITY));
        // scores strictly ordered, B (about pulses only) is below A
        assert!(r.papers.windows(2).all(|w| w[0].score >= w[1].score));
        assert_eq!(semantic_search(&v, &e, "oxygen", 1).unwrap().papers.len(), 1);
        assert!(semantic_search(&v, &e, "  ", 5).unwrap().papers.is_empty());
        assert!(semantic_search(&v, &e, "oxygen", 0).unwrap().papers.is_empty());
    }

    /// Hand-made 2-D vectors: unit vectors at chosen angles, a query along x.
    struct AlongX;
    impl Embedder for AlongX {
        fn embed_documents(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>> {
            Ok(texts.iter().map(|_| vec![1.0, 0.0]).collect())
        }
        fn embed_query(&self, _: &str) -> Result<Vec<f32>> {
            Ok(vec![1.0, 0.0])
        }
        fn model_id(&self) -> &str {
            "x"
        }
        fn revision(&self) -> &str {
            "1"
        }
    }

    fn angle(deg: f32) -> Vec<f32> {
        let r = deg.to_radians();
        vec![r.cos(), r.sin()]
    }

    fn handmade() -> Vectors {
        let c = |key: &str, deg: f32| CardVector {
            key: key.into(),
            folder: key.to_lowercase(),
            title: key.into(),
            vectors: vec![angle(deg)],
            texts: vec![],
        };
        let p = |paper: usize, page: u32, deg: f32| PassageVector {
            paper,
            source: Source::Main,
            page,
            text: format!("p{page}"),
            vector: angle(deg),
        };
        Vectors {
            // cosines with the query: A 0.0 (orthogonal), B 0.866, C 0.5, D 0.95
            cards: vec![c("A", 90.0), c("B", 30.0), c("C", 60.0), c("D", 18.2)],
            passages: vec![
                p(0, 1, 90.0),
                p(1, 1, 45.0),
                p(2, 1, 0.0),
                p(2, 2, 10.0),
                p(2, 3, 20.0),
                p(2, 4, 40.0),
                p(2, 5, 89.0),
            ],
        }
    }

    // scenario: search/Weak hits are dropped
    #[test]
    fn hits_under_0_1_are_dropped_and_each_paper_keeps_three_passages() {
        let v = handmade();
        let r = semantic_search(&v, &AlongX, "q", 10).unwrap();
        // A: card 0.0 and passage 0.0: nowhere -> not listed
        assert!(r.papers.iter().all(|p| p.key != "A"));
        // C: best passage 1.0 (rank 1), card 0.5 (rank 3 of B 0.87, C 0.5, D 0.95 -> D, B, C)
        // passages: B 0.707 (rank 2), C 1.0, 0.98, 0.94, 0.77, 0.017 -> C first
        let keys: Vec<&str> = r.papers.iter().map(|p| p.key.as_str()).collect();
        // card ranks D=1 B=2 C=3; passage ranks C=1 B=2; fused: C = 1/63+1/61, B = 1/62+1/62, D = 1/61
        assert_eq!(keys, ["C", "B", "D"]);
        let c = &r.papers[0];
        assert_eq!(c.passages.len(), 3, "five passages, one below 0.1 and capped at three");
        assert_eq!(c.passages.iter().map(|p| p.page).collect::<Vec<_>>(), [1, 2, 3]);
        assert!((c.card_similarity.unwrap() - 0.5).abs() < 1e-5);
        assert!(r.papers[2].passages.is_empty(), "D has no passage");
    }

    // scenario: search/Weak hits are dropped
    #[test]
    fn a_card_under_the_cutoff_has_no_card_similarity() {
        let mut v = handmade();
        v.cards[2].vectors = vec![angle(85.0)]; // cosine 0.087 with the query; its passages stay
        let r = semantic_search(&v, &AlongX, "q", 10).unwrap();
        let c = r.papers.iter().find(|p| p.key == "C").unwrap();
        assert_eq!(c.card_similarity, None);
        assert!(!c.passages.is_empty());
    }

    // scenario: search/Card score blends head and best finding
    #[test]
    fn a_paper_counts_by_its_head_blended_with_its_best_finding() {
        let q = [1.0, 0.0];
        let card = |vectors: Vec<Vec<f32>>| CardVector {
            key: "K".into(),
            folder: "k".into(),
            title: "K".into(),
            vectors,
            texts: vec![],
        };
        // head at 60 degrees (cosine 0.5); findings at 90 (0.0) and 0 (1.0): the best one counts
        let c = card(vec![angle(60.0), angle(90.0), angle(0.0)]);
        assert!((card_score(&c, &q) - (0.7 * 0.5 + 0.3 * 1.0)).abs() < 1e-5);
        // no findings: the head alone; a finding closer than the head does not replace it
        assert!((card_score(&card(vec![angle(60.0)]), &q) - 0.5).abs() < 1e-5);
        assert!(card_score(&c, &q) < 1.0, "not the max over the vectors");
        // a finding orthogonal to the query adds nothing: only the head's share is left
        let far = card(vec![angle(60.0), angle(90.0)]);
        assert!((card_score(&far, &q) - 0.7 * 0.5).abs() < 1e-5);
        assert_eq!(card_score(&card(vec![]), &q), f32::NEG_INFINITY);
    }

    // scenario: search/Card score blends head and best finding
    #[test]
    fn search_ranks_by_the_card_score_and_reports_it() {
        let mut v = handmade();
        // A: head orthogonal (0.0), one finding at 0 degrees (1.0): score 0.3, a hit
        v.cards[0].vectors.push(angle(0.0));
        // D: head 18.2 degrees (0.95), one finding orthogonal: 0.7 * 0.95 = 0.665
        v.cards[3].vectors.push(angle(90.0));
        let r = semantic_search(&v, &AlongX, "q", 10).unwrap();
        let a = r.papers.iter().find(|p| p.key == "A").expect("A is found through its finding");
        assert!((a.card_similarity.unwrap() - 0.3).abs() < 1e-5);
        let d = r.papers.iter().find(|p| p.key == "D").unwrap();
        assert!((d.card_similarity.unwrap() - 0.7 * 18.2f32.to_radians().cos()).abs() < 1e-4);
        // a blend under the cut-off is not reported: head 0.0, finding 0.3 -> 0.09
        v.cards[0].vectors = vec![angle(90.0), angle(72.54)];
        let r = semantic_search(&v, &AlongX, "q", 10).unwrap();
        assert!(r.papers.iter().all(|p| p.key != "A"), "0.09 is under {MIN_SIMILARITY}");
    }

    // scenario: search/Nearest cards are listed without the paper
    #[test]
    fn related_compares_the_renormalised_means_of_the_card_vectors() {
        let mut v = handmade();
        // B: vectors at 0 and 60 degrees -> mean direction 30 degrees; D: 18.2 -> unchanged.
        v.cards[1].vectors = vec![angle(0.0), angle(60.0)];
        let mean = v.cards[1].mean();
        assert!((mean.iter().map(|x| x * x).sum::<f32>() - 1.0).abs() < 1e-5, "unit length");
        assert!((mean[0] - 30f32.to_radians().cos()).abs() < 1e-5 && (mean[1] - 30f32.to_radians().sin()).abs() < 1e-5);
        // from D (18.2 deg): B's mean is at 30 deg (cos 11.8), C at 60 (41.8), A at 90 (71.8)
        let r = related(&v, "D", 10).unwrap();
        assert_eq!(r.papers.iter().map(|p| p.key.as_str()).collect::<Vec<_>>(), ["B", "C", "A"]);
        assert!((r.papers[0].similarity - 11.8f32.to_radians().cos()).abs() < 1e-4);
        // a lone vector is its own mean
        assert_eq!(handmade().cards[3].mean().len(), 2);
    }

    // scenario: search/Hybrid brings back a word match
    #[test]
    fn hybrid_fuses_the_bm25_list_in() {
        let v = handmade();
        // A is invisible to the vectors; the term list brings it back, B and D ahead of nothing.
        let bm25 = Bm25Index::from_texts([("A", "needle"), ("B", "haystack"), ("C", "haystack"), ("D", "haystack")]);
        let r = hybrid_search(&v, &bm25, &AlongX, "needle", 10).unwrap();
        assert!(r.hybrid);
        let a = r.papers.iter().find(|p| p.key == "A").expect("A found by its text");
        assert_eq!((a.card_similarity, a.passages.len()), (None, 0));
        // a paper in all three lists beats one in two: C is top of the passage list and
        // third of the cards; make C also the only BM25 hit
        let bm25 = Bm25Index::from_texts([("A", "x"), ("B", "x"), ("C", "needle"), ("D", "x")]);
        let r = hybrid_search(&v, &bm25, &AlongX, "needle", 10).unwrap();
        assert_eq!(r.papers[0].key, "C");
        let plain = semantic_search(&v, &AlongX, "needle", 10).unwrap();
        assert!(r.papers[0].score > plain.papers[0].score);
    }

    // scenario: search/Hybrid brings back a word match
    #[test]
    fn hybrid_on_real_texts_puts_the_word_match_first() {
        let (src, e, v) = loaded();
        let bm25 = Bm25Index::build(&src);
        let r = hybrid_search(&v, &bm25, &e, "microsecond", 3).unwrap();
        assert_eq!(r.papers[0].key, "B_2");
    }

    // scenario: search/Nearest cards are listed without the paper
    // scenario: search/Unknown key is an error
    #[test]
    fn related_lists_nearest_cards_and_excludes_the_paper() {
        let v = handmade();
        let r = related(&v, "B", 10).unwrap();
        assert_eq!(r.key, "B");
        // angles from B (30): D 11.8, C 30, A 60
        assert_eq!(r.papers.iter().map(|p| p.key.as_str()).collect::<Vec<_>>(), ["D", "C", "A"]);
        assert!(r.papers.iter().all(|p| p.key != "B"));
        assert!((r.papers[1].similarity - 30f32.to_radians().cos()).abs() < 1e-5);
        assert_eq!(related(&v, "B", 1).unwrap().papers.len(), 1);
        assert!(matches!(related(&v, "Z", 3), Err(Error::UnknownKey(k)) if k == "Z"));
    }

    // scenario: search/Nearest cards are listed without the paper
    #[test]
    fn related_on_real_cards_finds_the_overlapping_paper() {
        let (_, _, v) = loaded();
        let r = related(&v, "A_1", 5).unwrap();
        assert_eq!(r.papers.len(), 2);
        assert_eq!(r.papers[0].key, "C_3", "C shares oxygen and depletion with A");
    }

    #[test]
    fn a_vector_of_another_size_is_an_error() {
        let (_, _, v) = loaded();
        assert!(matches!(semantic_search(&v, &AlongX, "q", 5), Err(Error::Dimension(_))));
    }

    #[test]
    fn dtos_serialise_with_lowercase_sources() {
        let hit = PassageHit { source: Source::Si, page: 4, similarity: 0.5, rerank_score: None, text: "t".into() };
        assert_eq!(serde_json::to_string(&hit).unwrap(), r#"{"source":"si","page":4,"similarity":0.5,"text":"t"}"#);
        let paper = PaperHit {
            key: "K".into(),
            folder: "f".into(),
            title: "T".into(),
            score: 0.25,
            rerank_score: None,
            card_similarity: None,
            passages: vec![],
        };
        let json = serde_json::to_string(&paper).unwrap();
        assert!(json.contains(r#""card_similarity":null"#) && json.contains(r#""passages":[]"#));
        assert!(!json.contains("rerank_score"), "absent unless reranked: {json}");
        let reranked = PassageHit { rerank_score: Some(1.5), ..hit };
        assert!(serde_json::to_string(&reranked).unwrap().contains(r#""rerank_score":1.5"#));
        assert_eq!(Source::parse("main"), Some(Source::Main));
    }

    /// A reranker that scores a text by a number found in it ("score 7" -> 7.0, none -> -1.0).
    struct ByNumber;
    impl Reranker for ByNumber {
        fn score(&self, _: &str, texts: &[&str]) -> Result<Vec<f32>> {
            Ok(texts
                .iter()
                .map(|t| {
                    t.split_whitespace()
                        .skip_while(|w| *w != "score")
                        .nth(1)
                        .and_then(|n| n.parse().ok())
                        .unwrap_or(-1.0)
                })
                .collect())
        }
        fn model_id(&self) -> &str {
            "by-number"
        }
        fn revision(&self) -> &str {
            "1"
        }
    }

    /// Four papers along the query, passages that say what the reranker should think of them.
    fn scored_corpus() -> Vectors {
        let c = |key: &str, deg: f32, text: &str| CardVector {
            key: key.into(),
            folder: key.to_lowercase(),
            title: key.into(),
            vectors: vec![angle(deg)],
            texts: vec![text.into()],
        };
        let p = |paper: usize, page: u32, deg: f32, text: &str| PassageVector {
            paper,
            source: Source::Main,
            page,
            text: text.into(),
            vector: angle(deg),
        };
        Vectors {
            // by similarity A > B > C > D; the reranker prefers D (score 9), then B (score 4)
            cards: vec![
                c("A", 5.0, "card of a"),
                c("B", 10.0, "card of b score 1"),
                c("C", 20.0, "card of c"),
                c("D", 30.0, "card of d"),
            ],
            passages: vec![
                p(0, 1, 0.0, "a first"),
                p(1, 1, 8.0, "b first score 4"),
                p(1, 2, 12.0, "b second"),
                p(1, 3, 14.0, "b third score 2"),
                p(2, 1, 25.0, "c first"),
                p(3, 1, 35.0, "d first score 9"),
            ],
        }
    }

    // scenario: search/Reranker reorders the top candidates
    #[test]
    fn the_blend_is_the_rrf_of_the_earlier_rank_and_the_rank_by_reranker_score() {
        let (ce, rrf_of) = (
            |v: &[(usize, f32)]| v.iter().copied().collect::<BTreeMap<_, _>>(),
            |i: usize| 1.0 / (RRF_K + i as f64 + 1.0),
        );
        let before = |ids: &[usize]| ids.iter().map(|&i| (i, 1.0 - i as f64 / 10.0)).collect::<Vec<_>>();
        let order = |v: Vec<(usize, f64)>| v.into_iter().map(|x| x.0).collect::<Vec<_>>();
        // the cross-encoder loves paper 3 (earlier rank 4) and dislikes paper 0 (earlier rank 1):
        // each is pulled back towards its earlier rank, and they tie (1/61 + 1/64 each), the earlier
        // order winning the tie
        let scores = ce(&[(0, 0.0), (1, 5.0), (2, 4.0), (3, 9.0)]);
        assert_eq!(order(blend(before(&[0, 1, 2, 3]), &scores)), [1, 0, 3, 2]);
        assert!((rrf_of(0) + rrf_of(3) - (1.0 / 61.0 + 1.0 / 64.0)).abs() < 1e-12);
        // the cross-encoder alone would put 3, 1, 2, 0
        let mut alone: Vec<usize> = vec![0, 1, 2, 3];
        alone.sort_by(|a, b| scores[b].total_cmp(&scores[a]));
        assert_eq!(alone, [3, 1, 2, 0]);
        // both agree: nothing moves; one paper: itself; none: none
        assert_eq!(order(blend(before(&[2, 0, 1]), &ce(&[(2, 3.0), (0, 2.0), (1, 1.0)]))), [2, 0, 1]);
        assert_eq!(order(blend(before(&[7]), &ce(&[(7, -3.0)]))), [7]);
        assert!(blend(vec![], &BTreeMap::new()).is_empty());
        // the earlier score is kept as it was
        assert_eq!(blend(before(&[0, 1]), &ce(&[(0, 1.0), (1, 2.0)]))[0].1, 1.0);
    }

    // scenario: search/Reranker reorders the top candidates
    #[test]
    fn a_reranker_reorders_papers_by_the_blend_of_their_earlier_rank_and_best_candidate_score() {
        let v = scored_corpus();
        let plain = semantic_search(&v, &AlongX, "q", 10).unwrap();
        assert!(!plain.reranked && plain.papers.iter().all(|p| p.rerank_score.is_none()));
        assert_eq!(plain.papers.iter().map(|p| p.key.as_str()).collect::<Vec<_>>(), ["A", "B", "C", "D"]);

        let r = semantic_search_with(&v, &AlongX, Some(&ByNumber), "q", 10).unwrap();
        assert!(r.reranked && !r.hybrid);
        // earlier order A B C D; by score D 9, B 4, then A and C (scored -1 each, A first): ranks
        // A (1, 3), B (2, 2), C (3, 4), D (4, 1); the blend gives A 1/61+1/63, B 2/62, D 1/64+1/61,
        // C 1/63+1/64: A just above B, then D, then C. The reranker alone would put D first.
        assert_eq!(r.papers.iter().map(|p| p.key.as_str()).collect::<Vec<_>>(), ["A", "B", "D", "C"]);
        assert_eq!(
            r.papers.iter().map(|p| p.rerank_score).collect::<Vec<_>>(),
            [Some(-1.0), Some(4.0), Some(9.0), Some(-1.0)]
        );
        // the RRF score is still the pre-rerank one
        let rrf_of = |key: &str| plain.papers.iter().find(|p| p.key == key).unwrap().score;
        assert!(r.papers.iter().all(|p| p.score == rrf_of(&p.key)));
        // limit applies after reranking
        let top = semantic_search_with(&v, &AlongX, Some(&ByNumber), "q", 3).unwrap();
        assert_eq!(top.papers.iter().map(|p| p.key.as_str()).collect::<Vec<_>>(), ["A", "B", "D"]);
        // None is the plain search
        assert_eq!(semantic_search_with(&v, &AlongX, None, "q", 10).unwrap(), plain);
    }

    #[test]
    fn reranked_passages_come_first_with_their_scores_and_the_others_keep_their_order() {
        let v = scored_corpus();
        let r = semantic_search_with(&v, &AlongX, Some(&ByNumber), "q", 10).unwrap();
        let b = r.papers.iter().find(|p| p.key == "B").unwrap();
        // B's passages by similarity: page 1 (0.99), 2 (0.98), 3 (0.97); only the best
        // RERANK_PASSAGES_PER_PAPER = 2 were offered: page 1 (4.0) and page 2 (-1.0, no number)
        assert_eq!(
            b.passages.iter().map(|p| (p.page, p.rerank_score)).collect::<Vec<_>>(),
            [(1, Some(4.0)), (2, Some(-1.0)), (3, None)]
        );
    }

    #[test]
    fn only_the_top_candidates_are_scored_and_the_rest_follow() {
        // 40 papers, each with a card text and a Passage: 2 candidate texts each, 15 papers fit in 30
        let c = |i: usize| CardVector {
            key: format!("K{i:02}"),
            folder: format!("k{i}"),
            title: format!("K{i:02}"),
            vectors: vec![angle(1.0 + i as f32)],
            texts: vec![format!("card score {i}")],
        };
        let p = |i: usize| PassageVector {
            paper: i,
            source: Source::Main,
            page: 1,
            text: format!("passage score {i}"),
            vector: angle(1.0 + i as f32),
        };
        let v = Vectors { cards: (0..40).map(c).collect(), passages: (0..40).map(p).collect() };
        let fake = FakeReranker::new();
        let r = semantic_search_with(&v, &AlongX, Some(&fake), "q", 100).unwrap();
        assert_eq!(fake.texts_scored(), RERANK_CANDIDATES);
        assert_eq!(r.papers.len(), 40);
        let scored = r.papers.iter().filter(|p| p.rerank_score.is_some()).count();
        assert_eq!(scored, RERANK_CANDIDATES / (1 + RERANK_PASSAGES_PER_PAPER.min(1)));
        // the scored papers are the head of the list; the unscored follow in their RRF order
        assert!(r.papers[..scored].iter().all(|p| p.rerank_score.is_some()));
        assert!(r.papers[scored..].iter().all(|p| p.rerank_score.is_none()));
        assert!(r.papers[scored..].windows(2).all(|w| w[0].score >= w[1].score));
    }

    #[test]
    fn hybrid_reranks_and_a_text_only_paper_offers_its_card_text() {
        let mut v = scored_corpus();
        // A is far from the query in every vector but its text matches the BM25 query
        v.cards[0].vectors = vec![angle(90.0)];
        v.cards[0].texts = vec!["card of a score 100".into()];
        v.passages[0].vector = angle(90.0);
        let bm25 = Bm25Index::from_texts([("A", "needle"), ("B", "x"), ("C", "x"), ("D", "x")]);
        let r = hybrid_search_with(&v, &bm25, &AlongX, Some(&ByNumber), "needle", 10).unwrap();
        assert!(r.hybrid && r.reranked);
        let a = r.papers.iter().position(|p| p.key == "A").unwrap();
        // found by its text, scored through its card text; the reranker's love for it (rank 1 of 4
        // by score) pulls it from the foot of the vector rankings into the top two
        assert!(a <= 1, "A is at {a}");
        assert_eq!(r.papers[a].rerank_score, Some(100.0));
        assert_eq!((r.papers[a].card_similarity, r.papers[a].passages.len()), (None, 0));
    }

    #[test]
    fn a_reranker_answering_the_wrong_number_of_scores_is_an_error() {
        struct Short;
        impl Reranker for Short {
            fn score(&self, _: &str, _: &[&str]) -> Result<Vec<f32>> {
                Ok(vec![])
            }
            fn model_id(&self) -> &str {
                "short"
            }
            fn revision(&self) -> &str {
                "1"
            }
        }
        let v = scored_corpus();
        assert!(matches!(semantic_search_with(&v, &AlongX, Some(&Short), "q", 5), Err(Error::Dimension(_))));
    }

    #[test]
    fn the_fake_reranker_works_on_real_texts() {
        let (_, e, v) = loaded();
        let fake = FakeReranker::new();
        let r = semantic_search_with(&v, &e, Some(&fake), "pulse length of the electron beam", 3).unwrap();
        assert_eq!(r.papers[0].key, "B_2");
        assert!(r.papers[0].rerank_score.unwrap() > 0.5);
        assert!(r.papers.iter().all(|p| p.rerank_score.is_some()));
    }
}
