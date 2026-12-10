//! `literarthur embed|semantic|related`: the command-line side of the semantic search (ADR 0011).
//! The engine (`literarthur-semantic`) holds the model, the Vector cache and the rankings; this
//! module opens the cache under the repository root, refreshes it and prints a ranking.
//!
//! The environment variable `LITERARTHUR_SEMANTIC_FAKE=1` (a test hook, not in `--help`) swaps the
//! model for the deterministic fake embedder, so the integration tests need no model download.

use std::io::Write;
use std::path::Path;

use literarthur_semantic::fake::FakeEmbedder;
use literarthur_semantic::rank::{self, PassageHit, SemanticResult};
use literarthur_semantic::{Bm25Index, Cache, DiskSource, Embedder, MiniLm, RefreshStats};

/// The test hook: when set to `1`, the fake embedder replaces the model.
pub const FAKE_ENV: &str = "LITERARTHUR_SEMANTIC_FAKE";

/// Characters of a Passage's text printed after its citation.
const EXCERPT_CHARS: usize = 160;

/// The embedder a command uses: the model, or the fake one under the test hook. `Send`, so that the
/// MCP server can keep it between calls (`mcp/semantic.rs`).
pub fn embedder() -> Result<Box<dyn Embedder + Send>, String> {
    if std::env::var(FAKE_ENV).is_ok_and(|v| v == "1") {
        return Ok(Box::new(FakeEmbedder::new()));
    }
    let model = MiniLm::load().map_err(|e| e.to_string())?;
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
        if stats.papers_removed > 0 { format!("; {} removed papers dropped", stats.papers_removed) } else { String::new() }
    );
}

/// `literarthur embed [--full]`.
pub fn embed(root: &Path, full: bool, _out: &mut dyn Write, err: &mut dyn Write) -> Result<(), String> {
    // The first build of the whole base takes minutes on CPU (about 10 texts per second).
    let _ = writeln!(err, "updating the vector cache (a first build of the whole base takes several minutes)...");
    refreshed(root, full, err).map(|_| ())
}

/// Open the cache, refresh (or rebuild) it, report on `err`; the embedder and the cache come back.
fn refreshed(root: &Path, full: bool, err: &mut dyn Write) -> Result<(Cache, Box<dyn Embedder>), String> {
    let embedder = embedder()?;
    let mut cache = Cache::open_in_root(root).map_err(|e| e.to_string())?;
    let src = DiskSource::new(root);
    let stats = if full { cache.rebuild(&src, embedder.as_ref()) } else { cache.refresh(&src, embedder.as_ref()) }.map_err(|e| e.to_string())?;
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
        literarthur_semantic::Source::Main => "PDF",
        literarthur_semantic::Source::Si => "SI",
    };
    format!("[@{key}, {which} p. {}]", p.page)
}

fn print_papers(result: &SemanticResult, out: &mut dyn Write) -> std::io::Result<()> {
    if result.papers.is_empty() {
        return writeln!(out, "no paper matches");
    }
    for p in &result.papers {
        writeln!(out, "{}  {:.4}  {}", p.key, p.score, p.title)?;
        for h in &p.passages {
            writeln!(out, "    {} {:.3}  {}", citation(&p.key, h), h.similarity, excerpt(&h.text))?;
        }
    }
    Ok(())
}

fn json_of<T: serde::Serialize>(v: &T) -> Result<String, String> {
    serde_json::to_string_pretty(v).map_err(|e| e.to_string())
}

/// `literarthur semantic <query> [--hybrid] [--limit N] [--json]`.
pub fn search(root: &Path, query: &str, hybrid: bool, limit: usize, json: bool, out: &mut dyn Write, err: &mut dyn Write) -> Result<(), String> {
    let (cache, embedder) = refreshed(root, false, err)?;
    let vectors = cache.load(embedder.model_id(), embedder.revision()).map_err(|e| e.to_string())?;
    let result = if hybrid {
        let bm25 = Bm25Index::build(&DiskSource::new(root));
        rank::hybrid_search(&vectors, &bm25, embedder.as_ref(), query, limit)
    } else {
        rank::semantic_search(&vectors, embedder.as_ref(), query, limit)
    }
    .map_err(|e| e.to_string())?;
    if json {
        writeln!(out, "{}", json_of(&result)?).map_err(|e| e.to_string())
    } else {
        print_papers(&result, out).map_err(|e| e.to_string())
    }
}

/// `literarthur related <Key> [--limit N] [--json]`.
pub fn related(root: &Path, key: &str, limit: usize, json: bool, out: &mut dyn Write, err: &mut dyn Write) -> Result<(), String> {
    let (cache, embedder) = refreshed(root, false, err)?;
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

/// `literarthur semantic-eval [--file PATH] [--hybrid] [--json]`: recall@5, recall@10 and MRR of the
/// question set, with each question's rank. Fails when an expected Key is not in the base.
pub fn eval(root: &Path, file: &Path, hybrid: bool, json: bool, out: &mut dyn Write, err: &mut dyn Write) -> Result<(), String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let questions = literarthur_semantic::eval::parse_questions(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    let (cache, embedder) = refreshed(root, false, err)?;
    let vectors = cache.load(embedder.model_id(), embedder.revision()).map_err(|e| e.to_string())?;
    let bm25 = hybrid.then(|| Bm25Index::build(&DiskSource::new(root)));
    let report = literarthur_semantic::eval::evaluate(&vectors, &questions, hybrid, &|q, n| match &bm25 {
        Some(b) => rank::hybrid_search(&vectors, b, embedder.as_ref(), q, n),
        None => rank::semantic_search(&vectors, embedder.as_ref(), q, n),
    })
    .map_err(|e| e.to_string())?;
    if json {
        return writeln!(out, "{}", json_of(&report)?).map_err(|e| e.to_string());
    }
    print_eval(&report, out).map_err(|e| e.to_string())
}

fn print_eval(r: &literarthur_semantic::eval::EvalReport, out: &mut dyn Write) -> std::io::Result<()> {
    writeln!(out, "{} search, {} questions", if r.hybrid { "hybrid" } else { "semantic" }, r.questions)?;
    writeln!(out, "recall@5  {:.3}", r.recall_at_5)?;
    writeln!(out, "recall@10 {:.3}", r.recall_at_10)?;
    writeln!(out, "MRR       {:.3}", r.mrr)?;
    for (i, q) in r.results.iter().enumerate() {
        let rank = q.rank.map_or("-".to_string(), |x| x.to_string());
        writeln!(out, "{:>2}  rank {:>3}  [{}]  {}", i + 1, rank, q.expected.join(", "), q.question)?;
    }
    Ok(())
}
