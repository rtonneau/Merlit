//! `merlit embed|semantic|related`: the command-line side of the semantic search (ADR 0011).
//! The engine (`merlit-semantic`) holds the model, the Vector cache and the rankings; this
//! module opens the cache under the repository root, refreshes it and prints a ranking.
//!
//! The environment variable `MERLIT_SEMANTIC_FAKE=1` (a test hook, not in `--help`) swaps the
//! models (the embedder and the reranker) for the deterministic fakes, so the integration tests
//! need no model download.

use std::io::Write;
use std::path::Path;

use merlit_semantic::eval::EvalReport;
use merlit_semantic::fake::FakeEmbedder;
use merlit_semantic::rank::{self, PassageHit, SemanticResult};
use merlit_semantic::rerank::fake::FakeReranker;
use merlit_semantic::{Bge, Bm25Index, Cache, CrossEncoder, DiskSource, Embedder, RefreshStats, Reranker};

/// The test hook: when set to `1`, the fake embedder replaces the model.
pub const FAKE_ENV: &str = "MERLIT_SEMANTIC_FAKE";

/// Characters of a Passage's text printed after its citation.
const EXCERPT_CHARS: usize = 160;

/// The embedder a command uses: the model, or the fake one under the test hook. `Send`, so that the
/// MCP server can keep it between calls (`mcp/semantic.rs`).
pub fn embedder() -> Result<Box<dyn Embedder + Send>, String> {
    if std::env::var(FAKE_ENV).is_ok_and(|v| v == "1") {
        return Ok(Box::new(FakeEmbedder::new()));
    }
    let model = Bge::load().map_err(|e| e.to_string())?;
    Ok(Box::new(model))
}

/// The reranker a command uses: the cross-encoder, or the fake one under the test hook.
pub fn reranker() -> Result<Box<dyn Reranker + Send>, String> {
    if std::env::var(FAKE_ENV).is_ok_and(|v| v == "1") {
        return Ok(Box::new(FakeReranker::new()));
    }
    let model = CrossEncoder::load().map_err(|e| e.to_string())?;
    Ok(Box::new(model))
}

fn report(stats: &RefreshStats, err: &mut dyn Write) {
    let _ = writeln!(
        err,
        "embedded {} texts ({} cards, {} passages); {} up to date ({} cards, {} passages){}",
        stats.embedded(),
        stats.cards_embedded,
        stats.passages_embedded,
        stats.cards_unchanged + stats.passages_unchanged,
        stats.cards_unchanged,
        stats.passages_unchanged,
        if stats.papers_removed > 0 {
            format!("; {} removed papers dropped", stats.papers_removed)
        } else {
            String::new()
        }
    );
}

/// The Vector cache file: `cache/semantic/vectors.sqlite` in the state folder of the Data root.
pub fn cache_path(root: &Path) -> std::path::PathBuf {
    crate::dataroot::state_path(root, "cache/semantic/vectors.sqlite")
}

/// `merlit embed [--full]`.
pub fn embed(root: &Path, full: bool, out: &mut dyn Write, err: &mut dyn Write) -> Result<(), String> {
    embed_with(root, full, out, err, None)
}

/// `embed`, calling `progress(embedded, total)` as the cache fills (the Dashboard's vectors update).
pub fn embed_with(
    root: &Path,
    full: bool,
    _out: &mut dyn Write,
    err: &mut dyn Write,
    progress: Option<&mut dyn FnMut(usize, usize)>,
) -> Result<(), String> {
    // The first build of the whole base takes minutes on CPU (about 10 texts per second).
    let _ = writeln!(err, "updating the vector cache (a first build of the whole base takes several minutes)...");
    refreshed(root, full, err, progress).map(|_| ())
}

/// Open the cache, refresh (or rebuild) it, report on `err`; the embedder and the cache come back.
fn refreshed(
    root: &Path,
    full: bool,
    err: &mut dyn Write,
    progress: Option<&mut dyn FnMut(usize, usize)>,
) -> Result<(Cache, Box<dyn Embedder>), String> {
    let embedder = embedder()?;
    let mut cache = Cache::open(&cache_path(root)).map_err(|e| e.to_string())?;
    let src = DiskSource::new(root);
    let stats = match (full, progress) {
        (true, None) => cache.rebuild(&src, embedder.as_ref()),
        (true, Some(p)) => cache.rebuild_with(&src, embedder.as_ref(), p),
        (false, None) => cache.refresh(&src, embedder.as_ref()),
        (false, Some(p)) => cache.refresh_with(&src, embedder.as_ref(), p),
    }
    .map_err(|e| e.to_string())?;
    report(&stats, err);
    Ok((cache, embedder))
}

fn excerpt(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= EXCERPT_CHARS {
        return flat;
    }
    let cut: String = flat.chars().take(EXCERPT_CHARS).collect();
    format!("{cut}...")
}

/// `[@Key, PDF p. N]` (`SI p. N` for a supplement page).
pub fn citation(key: &str, p: &PassageHit) -> String {
    let which = match p.source {
        merlit_semantic::Source::Main => "PDF",
        merlit_semantic::Source::Si => "SI",
    };
    format!("[@{key}, {which} p. {}]", p.page)
}

fn print_papers(result: &SemanticResult, out: &mut dyn Write) -> std::io::Result<()> {
    if result.papers.is_empty() {
        return writeln!(out, "no paper matches");
    }
    for p in &result.papers {
        // a reranked search is ordered by the blend of the earlier rank and the rank by rerank
        // score; a paper none of whose texts was a candidate has no score ("-") and follows
        match (result.reranked, p.rerank_score) {
            (false, _) => writeln!(out, "{}  {:.4}  {}", p.key, p.score, p.title)?,
            (true, Some(r)) => writeln!(out, "{}  {:.4}  rerank {:+.2}  {}", p.key, p.score, r, p.title)?,
            (true, None) => writeln!(out, "{}  {:.4}  rerank -  {}", p.key, p.score, p.title)?,
        }
        for h in &p.passages {
            writeln!(out, "    {} {:.3}  {}", citation(&p.key, h), h.similarity, excerpt(&h.text))?;
        }
    }
    Ok(())
}

fn json_of<T: serde::Serialize>(v: &T) -> Result<String, String> {
    serde_json::to_string_pretty(v).map_err(|e| e.to_string())
}

/// `merlit semantic <query> [--hybrid] [--limit N] [--no-rerank] [--json]`: the top candidates
/// are reranked by the cross-encoder (on by default) unless `rerank` is false.
#[allow(clippy::too_many_arguments)]
pub fn search(
    root: &Path,
    query: &str,
    hybrid: bool,
    limit: usize,
    rerank: bool,
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), String> {
    let (cache, embedder) = refreshed(root, false, err, None)?;
    let vectors = cache.load(embedder.model_id(), embedder.revision()).map_err(|e| e.to_string())?;
    let reranker = if rerank { Some(reranker()?) } else { None };
    let reranker = reranker.as_deref().map(|r| r as &dyn Reranker);
    let result = if hybrid {
        let bm25 = Bm25Index::build(&DiskSource::new(root));
        rank::hybrid_search_with(&vectors, &bm25, embedder.as_ref(), reranker, query, limit)
    } else {
        rank::semantic_search_with(&vectors, embedder.as_ref(), reranker, query, limit)
    }
    .map_err(|e| e.to_string())?;
    if json {
        writeln!(out, "{}", json_of(&result)?).map_err(|e| e.to_string())
    } else {
        print_papers(&result, out).map_err(|e| e.to_string())
    }
}

/// `merlit related <Key> [--limit N] [--json]`.
pub fn related(
    root: &Path,
    key: &str,
    limit: usize,
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), String> {
    let (cache, embedder) = refreshed(root, false, err, None)?;
    let vectors = cache.load(embedder.model_id(), embedder.revision()).map_err(|e| e.to_string())?;
    let result = rank::related(&vectors, key, limit).map_err(|e| e.to_string())?;
    if json {
        return writeln!(out, "{}", json_of(&result)?).map_err(|e| e.to_string());
    }
    if result.papers.is_empty() {
        return writeln!(out, "no related paper").map_err(|e| e.to_string());
    }
    for p in &result.papers {
        writeln!(out, "{}  {:.3}  {}", p.key, p.similarity, p.title).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// `merlit semantic-eval [--file PATH] [--hybrid] [--no-rerank] [--json]`: recall@5, recall@10,
/// MRR and the mean time of a search, for the question set, without and then with reranking (just
/// without under `--no-rerank`), with each question's rank. Fails when an expected Key is not in
/// the base.
pub fn eval(
    root: &Path,
    file: &Path,
    hybrid: bool,
    rerank: bool,
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let questions = merlit_semantic::eval::parse_questions(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    let (cache, embedder) = refreshed(root, false, err, None)?;
    let vectors = cache.load(embedder.model_id(), embedder.revision()).map_err(|e| e.to_string())?;
    let bm25 = hybrid.then(|| Bm25Index::build(&DiskSource::new(root)));
    let run = |reranker: Option<&dyn Reranker>| {
        merlit_semantic::eval::evaluate(&vectors, &questions, hybrid, &|q, n| match &bm25 {
            Some(b) => rank::hybrid_search_with(&vectors, b, embedder.as_ref(), reranker, q, n),
            None => rank::semantic_search_with(&vectors, embedder.as_ref(), reranker, q, n),
        })
        .map_err(|e| e.to_string())
    };
    let plain = run(None)?;
    let reranked = if rerank {
        let model = reranker()?;
        Some(run(Some(model.as_ref()))?)
    } else {
        None
    };
    if json {
        let both = serde_json::json!({ "not_reranked": plain, "reranked": reranked });
        return writeln!(out, "{}", json_of(&both)?).map_err(|e| e.to_string());
    }
    print_eval(&plain, reranked.as_ref(), out).map_err(|e| e.to_string())
}

fn print_eval(plain: &EvalReport, reranked: Option<&EvalReport>, out: &mut dyn Write) -> std::io::Result<()> {
    writeln!(out, "{} search, {} questions", if plain.hybrid { "hybrid" } else { "semantic" }, plain.questions)?;
    writeln!(out, "                recall@5  recall@10  MRR    ms/query")?;
    for (name, r) in std::iter::once(("not reranked", plain)).chain(reranked.map(|r| ("reranked", r))) {
        writeln!(
            out,
            "{name:<14}  {:<8.3}  {:<9.3}  {:<5.3}  {:.0}",
            r.recall_at_5, r.recall_at_10, r.mrr, r.mean_query_ms
        )?;
    }
    let rank_of = |q: &merlit_semantic::eval::QuestionResult| q.rank.map_or("-".to_string(), |x| x.to_string());
    for (i, q) in plain.results.iter().enumerate() {
        let after = reranked.map_or(String::new(), |r| format!(" -> {:>3}", rank_of(&r.results[i])));
        writeln!(out, "{:>2}  rank {:>3}{after}  [{}]  {}", i + 1, rank_of(q), q.expected.join(", "), q.question)?;
    }
    Ok(())
}
