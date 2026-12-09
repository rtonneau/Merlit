//! The term-ranking leg of **Hybrid search**: an in-memory BM25 index with one document per paper,
//! made of its card and its main and supplement texts. Built from the files on each use (a few
//! megabytes of text), never stored.
//!
//! Terms are lower-cased runs of letters and digits; a short list of English stop words and
//! one-character terms are dropped. There is no stemming.

use std::collections::{BTreeMap, HashMap};

use literarthur_core::papers;
use literarthur_core::FileSource;

const K1: f64 = 1.2;
const B: f64 = 0.75;

const STOP_WORDS: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "by", "for", "from", "has", "in", "is", "it", "its", "of", "on", "or",
    "that", "the", "to", "was", "were", "with",
];

/// The terms of a text, in order, repeats kept.
pub fn terms(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.chars().count() > 1 && !STOP_WORDS.contains(t))
        .map(str::to_string)
        .collect()
}

struct Doc {
    key: String,
    len: usize,
    tf: HashMap<String, u32>,
}

/// BM25 (k1 = 1.2, b = 0.75) over one document per paper.
pub struct Bm25Index {
    docs: Vec<Doc>,
    /// Number of documents holding each term.
    df: HashMap<String, usize>,
    avg_len: f64,
}

impl Bm25Index {
    /// An index over `(paper Key, document text)` pairs.
    pub fn from_texts<K: Into<String>, T: AsRef<str>>(docs: impl IntoIterator<Item = (K, T)>) -> Bm25Index {
        let mut out = Vec::new();
        let mut df: HashMap<String, usize> = HashMap::new();
        for (key, text) in docs {
            let words = terms(text.as_ref());
            let mut tf: HashMap<String, u32> = HashMap::new();
            for w in &words {
                *tf.entry(w.clone()).or_default() += 1;
            }
            for t in tf.keys() {
                *df.entry(t.clone()).or_default() += 1;
            }
            out.push(Doc { key: key.into(), len: words.len(), tf });
        }
        let avg_len = if out.is_empty() { 0.0 } else { out.iter().map(|d| d.len).sum::<usize>() as f64 / out.len() as f64 };
        Bm25Index { docs: out, df, avg_len }
    }

    /// An index over every paper of the base: the whole card (`card.md`), the main text and the
    /// supplement, page markers removed. A paper whose card does not parse is left out.
    pub fn build(src: &dyn FileSource) -> Bm25Index {
        let mut docs: BTreeMap<String, String> = BTreeMap::new();
        for paper in papers::scan(src).papers {
            let mut text = src.read_text(&format!("papers/{}/card.md", paper.folder)).unwrap_or_default();
            for si in [false, true] {
                if let Some((_, body)) = papers::full_text(src, &paper.folder, si) {
                    text.push('\n');
                    text.push_str(&without_markers(&body));
                }
            }
            docs.entry(paper.key).or_insert(text);
        }
        Bm25Index::from_texts(docs)
    }

    pub fn len(&self) -> usize {
        self.docs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.docs.is_empty()
    }

    /// Papers with a positive score for the query, best first (ties by Key), as `(Key, score)`.
    pub fn rank(&self, query: &str) -> Vec<(String, f64)> {
        let mut q = terms(query);
        q.sort();
        q.dedup();
        let n = self.docs.len() as f64;
        let mut scored: Vec<(String, f64)> = Vec::new();
        for doc in &self.docs {
            let mut score = 0.0;
            for t in &q {
                let Some(&tf) = doc.tf.get(t) else { continue };
                let df = self.df.get(t).copied().unwrap_or(0) as f64;
                let idf = ((n - df + 0.5) / (df + 0.5) + 1.0).ln();
                let tf = f64::from(tf);
                let norm = 1.0 - B + B * (doc.len as f64 / self.avg_len.max(1.0));
                score += idf * tf * (K1 + 1.0) / (tf + K1 * norm);
            }
            if score > 0.0 {
                scored.push((doc.key.clone(), score));
            }
        }
        scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        scored
    }
}

fn without_markers(text: &str) -> String {
    text.lines()
        .filter(|l| {
            let l = l.trim();
            !(l.starts_with("<!-- page ") && l.ends_with("-->"))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use literarthur_core::MemSource;

    #[test]
    fn terms_are_lower_case_alphanumeric_without_stop_words() {
        assert_eq!(terms("The O2 level, in FLASH-RT: 40 Gy/s!"), ["o2", "level", "flash", "rt", "40", "gy"]);
    }

    #[test]
    fn a_rarer_matching_term_and_more_occurrences_rank_higher() {
        let idx = Bm25Index::from_texts([
            ("A", "oxygen oxygen oxygen depletion in tissue"),
            ("B", "oxygen tissue sparing sparing"),
            ("C", "pulse frequency and length of the beam"),
        ]);
        let r = idx.rank("oxygen");
        assert_eq!(r.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["A", "B"]);
        assert!(r[0].1 > r[1].1);
        // "depletion" occurs only in A, so it adds more to A than the common "tissue" does.
        let r = idx.rank("depletion tissue");
        assert_eq!(r[0].0, "A");
        // a term nowhere gives no hit; a stop word alone gives no hit
        assert!(idx.rank("zzz").is_empty());
        assert!(idx.rank("the of").is_empty());
        // a query word repeated counts once
        assert_eq!(idx.rank("oxygen oxygen"), idx.rank("oxygen"));
    }

    #[test]
    fn length_normalisation_prefers_the_shorter_document() {
        let long = format!("target {}", "filler ".repeat(200));
        let idx = Bm25Index::from_texts([("long", long.as_str()), ("short", "target filler")]);
        assert_eq!(idx.rank("target")[0].0, "short");
    }

    #[test]
    fn build_reads_card_main_and_si_without_markers() {
        let src: MemSource = [
            ("papers/a/card.md", "---\nkey: A_1\ntitle: Alpha\n---\n\n## Key findings\n- zebrafish embryos\n"),
            ("papers/a/a.lite.md", "<!-- page 1 -->\nmain text about ketchup\n"),
            ("papers/a/a.si.lite.md", "<!-- page 3 -->\nsupplement about mustard\n"),
            ("papers/b/card.md", "---\nkey: B_2\ntitle: Beta\n---\nnothing\n"),
        ]
        .into_iter()
        .collect();
        let idx = Bm25Index::build(&src);
        assert_eq!(idx.len(), 2);
        for q in ["zebrafish", "ketchup", "mustard"] {
            assert_eq!(idx.rank(q)[0].0, "A_1", "{q}");
        }
        assert!(idx.rank("page").is_empty(), "page markers are not text");
    }
}
