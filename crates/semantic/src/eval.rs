//! The evaluation set of the semantic search (`eval/semantic-questions.yaml`) and its metrics:
//! recall@5, recall@10 and MRR at paper level, the rank of a question being the position of the
//! first expected paper in the ranking. `merlit semantic-eval` is the command-line side.
//!
//! The question file is a strict YAML subset (a list of `- question:` items with `expected: [Key, ...]`
//! and an optional `note:`), parsed here by hand: the crate has no YAML dependency.

use std::time::{Duration, Instant};

use serde::Serialize;

use crate::cache::Vectors;
use crate::rank::SemanticResult;
use crate::{Error, Result};

/// Papers asked of the ranking for each question: deep enough to report a rank beyond 10.
pub const EVAL_LIMIT: usize = 100;

/// One evaluation question: a query and the papers that answer it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Question {
    pub question: String,
    /// Keys of the papers that answer it (any of them counts).
    pub expected: Vec<String>,
    pub note: Option<String>,
}

/// The outcome of one question.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QuestionResult {
    pub question: String,
    pub expected: Vec<String>,
    /// 1-based rank of the first expected paper; null when it is not in the ranking.
    pub rank: Option<usize>,
    /// The expected Key found at `rank`.
    pub found: Option<String>,
}

/// Metrics over all questions.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EvalReport {
    pub hybrid: bool,
    /// True when the search under test reranked its candidates.
    pub reranked: bool,
    pub questions: usize,
    pub recall_at_5: f64,
    pub recall_at_10: f64,
    pub mrr: f64,
    /// Mean wall-clock time of one search, in milliseconds (the query embedding included, and
    /// the reranking when `reranked`).
    pub mean_query_ms: f64,
    pub results: Vec<QuestionResult>,
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2 && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\''))) {
        let inner = &s[1..s.len() - 1];
        if s.starts_with('"') {
            return inner.replace("\\\"", "\"").replace("\\\\", "\\");
        }
        return inner.replace("''", "'");
    }
    s.to_string()
}

/// Parse the question file: `- question: "..."`, `  expected: [A_2020, B_2021]`, optional `  note: "..."`.
/// Blank lines and `#` comment lines are ignored. Every question needs a non-empty `expected`.
pub fn parse_questions(text: &str) -> std::result::Result<Vec<Question>, String> {
    let mut out: Vec<Question> = Vec::new();
    /// The item being read: its `question`, `expected` and `note`, each once seen.
    type Item = (Option<String>, Option<Vec<String>>, Option<String>);
    let mut cur: Option<Item> = None;
    fn finish(cur: &mut Option<Item>, out: &mut Vec<Question>) -> std::result::Result<(), String> {
        if let Some((q, e, n)) = cur.take() {
            let q = q.ok_or("a question item has no `question`")?;
            let e = e.filter(|e| !e.is_empty()).ok_or_else(|| format!("question `{q}` has no `expected` Keys"))?;
            out.push(Question { question: q, expected: e, note: n });
        }
        Ok(())
    }
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim_end();
        let t = line.trim_start();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let body = if let Some(rest) = t.strip_prefix("- ") {
            finish(&mut cur, &mut out)?;
            cur = Some((None, None, None));
            rest.trim_start()
        } else {
            t
        };
        let slot = cur.as_mut().ok_or_else(|| format!("line {}: text outside a `- question:` item", i + 1))?;
        let (name, value) = body.split_once(':').ok_or_else(|| format!("line {}: expected `name: value`", i + 1))?;
        let value = value.trim();
        match name.trim() {
            "question" => slot.0 = Some(unquote(value)),
            "note" => slot.2 = Some(unquote(value)),
            "expected" => {
                let inner = value
                    .strip_prefix('[')
                    .and_then(|v| v.strip_suffix(']'))
                    .ok_or_else(|| format!("line {}: `expected` must be a flow list [Key, ...]", i + 1))?;
                slot.1 = Some(inner.split(',').map(unquote).filter(|k| !k.is_empty()).collect());
            }
            other => return Err(format!("line {}: unknown field `{other}`", i + 1)),
        }
    }
    finish(&mut cur, &mut out)?;
    if out.is_empty() {
        return Err("no question in the file".to_string());
    }
    Ok(out)
}

/// Every expected Key must be a paper of the base: the first unknown one is an error.
pub fn validate_keys(vectors: &Vectors, questions: &[Question]) -> Result<()> {
    for q in questions {
        for k in &q.expected {
            if vectors.paper_index(k).is_none() {
                return Err(Error::UnknownKey(k.clone()));
            }
        }
    }
    Ok(())
}

/// 1-based rank of the first of `expected` in `ranking` (Keys best first), with that Key.
pub fn first_hit(ranking: &[&str], expected: &[String]) -> Option<(usize, String)> {
    ranking.iter().enumerate().find(|(_, k)| expected.iter().any(|e| e == **k)).map(|(i, k)| (i + 1, (*k).to_string()))
}

/// Metrics from per-question ranks: recall@k is the share of questions with a rank <= k, MRR the
/// mean of 1/rank (0 for a question with no rank).
pub fn report_of(results: Vec<QuestionResult>, hybrid: bool) -> EvalReport {
    let n = results.len().max(1) as f64;
    let at = |k: usize| results.iter().filter(|r| r.rank.is_some_and(|x| x <= k)).count() as f64 / n;
    let mrr = results.iter().map(|r| r.rank.map_or(0.0, |x| 1.0 / x as f64)).sum::<f64>() / n;
    EvalReport {
        hybrid,
        reranked: false,
        questions: results.len(),
        recall_at_5: at(5),
        recall_at_10: at(10),
        mrr,
        mean_query_ms: 0.0,
        results,
    }
}

/// Run every question through `search` (which returns the ranking for a query and a limit) and
/// score it, timing each search. The Keys are validated against `vectors` first. `reranked` is
/// taken from the rankings: true when they were reranked.
pub fn evaluate(
    vectors: &Vectors,
    questions: &[Question],
    hybrid: bool,
    search: &dyn Fn(&str, usize) -> Result<SemanticResult>,
) -> Result<EvalReport> {
    validate_keys(vectors, questions)?;
    let mut results = Vec::with_capacity(questions.len());
    let (mut elapsed, mut reranked) = (Duration::ZERO, false);
    for q in questions {
        let started = Instant::now();
        let r = search(&q.question, EVAL_LIMIT)?;
        elapsed += started.elapsed();
        reranked |= r.reranked;
        let keys: Vec<&str> = r.papers.iter().map(|p| p.key.as_str()).collect();
        let hit = first_hit(&keys, &q.expected);
        results.push(QuestionResult {
            question: q.question.clone(),
            expected: q.expected.clone(),
            rank: hit.as_ref().map(|h| h.0),
            found: hit.map(|h| h.1),
        });
    }
    let mut report = report_of(results, hybrid);
    report.reranked = reranked;
    report.mean_query_ms = elapsed.as_secs_f64() * 1000.0 / questions.len().max(1) as f64;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::Cache;
    use crate::fake::{FakeEmbedder, MODEL_ID, REVISION};
    use crate::rank;
    use crate::rerank::fake::FakeReranker;
    use merlit_core::MemSource;

    const FILE: &str = "# header\n\n- question: \"how does oxygen vanish in water\"\n  expected: [A_1, C_3]\n  note: 'a note'\n- question: pulse length of the beam\n  expected: [B_2]\n";

    fn card(key: &str, summary: &str) -> String {
        format!("---\nkey: {key}\ntitle: \"{key}\"\ntags: [flash]\n---\n\n## One-line summary\n{summary}\n\n## Key findings\n- {summary}\n")
    }

    fn vectors() -> (FakeEmbedder, Vectors) {
        let mut m = MemSource::new();
        m.insert("papers/a/card.md", card("A_1", "oxygen depletion in irradiated water"));
        m.insert("papers/a/a.lite.md", "<!-- page 1 -->\noxygen depletion in water\n");
        m.insert("papers/b/card.md", card("B_2", "pulse length of the electron beam"));
        m.insert("papers/b/b.lite.md", "<!-- page 1 -->\nthe pulse length was one microsecond\n");
        let e = FakeEmbedder::new();
        let mut cache = Cache::open_in_memory().unwrap();
        cache.refresh(&m, &e).unwrap();
        let v = cache.load(MODEL_ID, REVISION).unwrap();
        (e, v)
    }

    #[test]
    fn parses_the_question_file() {
        let qs = parse_questions(FILE).unwrap();
        assert_eq!(qs.len(), 2);
        assert_eq!(qs[0].question, "how does oxygen vanish in water");
        assert_eq!(qs[0].expected, ["A_1", "C_3"]);
        assert_eq!(qs[0].note.as_deref(), Some("a note"));
        assert_eq!(qs[1].note, None);
        assert!(parse_questions("- question: q\n").is_err());
        assert!(parse_questions("- question: q\n  expected: A_1\n").is_err());
        assert!(parse_questions("# nothing\n").is_err());
    }

    // scenario: search/Evaluation reports recall and rank
    #[test]
    fn metrics_follow_the_ranks() {
        let mk = |rank| QuestionResult { question: String::new(), expected: vec![], rank, found: None };
        let r = report_of(vec![mk(Some(1)), mk(Some(7)), mk(Some(20)), mk(None)], false);
        assert_eq!(r.questions, 4);
        assert!((r.recall_at_5 - 0.25).abs() < 1e-12);
        assert!((r.recall_at_10 - 0.5).abs() < 1e-12);
        assert!((r.mrr - (1.0 + 1.0 / 7.0 + 1.0 / 20.0) / 4.0).abs() < 1e-12);
        assert_eq!(first_hit(&["x", "y", "z"], &["z".into(), "y".into()]), Some((2, "y".to_string())));
        assert_eq!(first_hit(&["x"], &["z".into()]), None);
    }

    // scenario: search/Evaluation reports recall and rank
    #[test]
    fn evaluates_on_the_fake_embedder() {
        let (e, v) = vectors();
        let qs = vec![
            Question { question: "oxygen depletion in water".into(), expected: vec!["A_1".into()], note: None },
            Question { question: "pulse length of the beam".into(), expected: vec!["B_2".into()], note: None },
        ];
        let rep = evaluate(&v, &qs, false, &|q, n| rank::semantic_search(&v, &e, q, n)).unwrap();
        assert_eq!(rep.results.iter().map(|r| r.rank).collect::<Vec<_>>(), [Some(1), Some(1)]);
        assert_eq!((rep.recall_at_5, rep.recall_at_10, rep.mrr), (1.0, 1.0, 1.0));
        assert!(!rep.reranked && rep.mean_query_ms >= 0.0);
    }

    #[test]
    fn a_reranked_search_is_reported_as_reranked() {
        let (e, v) = vectors();
        let r = FakeReranker::new();
        let qs =
            vec![Question { question: "pulse length of the beam".into(), expected: vec!["B_2".into()], note: None }];
        let rep = evaluate(&v, &qs, false, &|q, n| rank::semantic_search_with(&v, &e, Some(&r), q, n)).unwrap();
        assert!(rep.reranked && !rep.hybrid);
        assert_eq!(rep.results[0].rank, Some(1));
        assert_eq!(r.texts_scored(), 2, "the card text and the Passage of B_2, the only paper the query reaches");
    }

    #[test]
    fn an_unknown_key_is_an_error() {
        let (e, v) = vectors();
        let qs = vec![Question { question: "oxygen".into(), expected: vec!["Nope_1".into()], note: None }];
        let err = evaluate(&v, &qs, false, &|q, n| rank::semantic_search(&v, &e, q, n)).unwrap_err();
        assert!(matches!(err, Error::UnknownKey(k) if k == "Nope_1"));
    }
}
