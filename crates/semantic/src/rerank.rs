//! The reranker: a cross-encoder that reads a query and one candidate text together and gives a
//! relevance score, slower and sharper than the bi-encoder vectors that found the candidates.
//!
//! [`Reranker`] is the trait (a search takes an `Option<&dyn Reranker>`); [`CrossEncoder`] is the
//! real one, `cross-encoder/ms-marco-MiniLM-L-6-v2` run by candle's BERT on the CPU, like
//! [`crate::Bge`] (same HF cache, same pinned-revision rule, pure Rust); [`fake::FakeReranker`]
//! (feature `fake`, or this crate's own tests) is a deterministic stand-in.
//!
//! The recipe is the model's own (`BertForSequenceClassification`, sentence-transformers
//! `CrossEncoder`): the pair is tokenized as `[CLS] query [SEP] text [SEP]` (token types 0 then 1),
//! cut at 256 word-pieces (the longer of the two is cut first), the BERT encoder runs, the vector
//! of the first token goes through the pooler (`bert.pooler.dense`, tanh) and the one-output
//! classifier (`classifier`, `num_labels` 1). The score is that **raw logit**: not a probability,
//! only meaningful to order the candidates of one query (higher is more relevant).

use std::fs;
use std::path::Path;

use candle_core::{DType, Device, Tensor};
use candle_nn::{Linear, Module, VarBuilder};
use candle_transformers::models::bert::{BertModel, Config};
use hf_hub::Cache;
use tokenizers::{EncodeInput, PaddingParams, PaddingStrategy, Tokenizer, TruncationParams};

use crate::bge::locate;
use crate::{Error, Result};

/// The model's name on the Hugging Face Hub.
pub const MODEL_ID: &str = "cross-encoder/ms-marco-MiniLM-L-6-v2";

/// The pinned revision (a commit of the model's repository). Bumping it is a deliberate act.
pub const REVISION: &str = "233902d25c440f23af6f7d6e94d2946bac0bee0a";

/// Pairs are cut at this many word-pieces, `[CLS]` and the two `[SEP]` included. The model reads up
/// to 512; 256 about halves the time of a search with the same metrics on `semantic-eval`
/// (ticket 05, correction pass 1).
pub const MAX_WORD_PIECES: usize = 256;

/// Pairs scored per forward pass: bounds the memory of the longest pairs.
const BATCH: usize = 16;

const FILES: [&str; 3] = ["config.json", "tokenizer.json", "model.safetensors"];

/// A model that scores how well each text answers a query.
pub trait Reranker {
    /// The raw relevance score of each text for `query`, one per text in order (higher is more
    /// relevant). Scores are comparable only within one call's query.
    fn score(&self, query: &str, texts: &[&str]) -> Result<Vec<f32>>;

    /// The model's name.
    fn model_id(&self) -> &str;

    /// The model's pinned revision.
    fn revision(&self) -> &str;
}

/// The `cross-encoder/ms-marco-MiniLM-L-6-v2` reranker.
pub struct CrossEncoder {
    model: BertModel,
    pooler: Linear,
    classifier: Linear,
    tokenizer: Tokenizer,
    device: Device,
}

impl CrossEncoder {
    /// Load the model from the shared HF cache (`$HF_HOME/hub` or `~/.cache/huggingface/hub`),
    /// downloading it first when the pinned revision is not there.
    pub fn load() -> Result<CrossEncoder> {
        CrossEncoder::load_with(Cache::from_env(), None)
    }

    /// [`CrossEncoder::load`] with an explicit HF cache and, for tests, a Hub endpoint.
    pub fn load_with(cache: Cache, endpoint: Option<&str>) -> Result<CrossEncoder> {
        let paths = locate(&cache, endpoint, MODEL_ID, REVISION, &FILES)?;
        CrossEncoder::from_files(&paths[0], &paths[1], &paths[2])
    }

    /// Build the reranker from the three files of a snapshot.
    pub fn from_files(config: &Path, tokenizer: &Path, weights: &Path) -> Result<CrossEncoder> {
        let fail = |what: &str, e: &dyn std::fmt::Display| Error::embed(format!("{MODEL_ID}: {what}: {e}"));
        let config: Config = serde_json::from_slice(&read(config)?).map_err(|e| fail("config.json", &e))?;
        let mut tokenizer = Tokenizer::from_file(tokenizer).map_err(|e| fail("tokenizer.json", &e))?;
        // The default strategy is `LongestFirst`: the longer of query and text is cut first.
        tokenizer
            .with_truncation(Some(TruncationParams { max_length: MAX_WORD_PIECES, ..Default::default() }))
            .map_err(|e| fail("truncation", &e))?;
        tokenizer.with_padding(Some(PaddingParams {
            strategy: PaddingStrategy::BatchLongest,
            pad_id: config.pad_token_id as u32,
            ..Default::default()
        }));
        let device = Device::Cpu;
        let vb = VarBuilder::from_buffered_safetensors(read(weights)?, DType::F32, &device)
            .map_err(|e| fail("model.safetensors", &e))?;
        let model = BertModel::load(vb.clone(), &config).map_err(|e| fail("loading the weights", &e))?;
        let pooler = candle_nn::linear(config.hidden_size, config.hidden_size, vb.pp("bert.pooler.dense"))
            .map_err(|e| fail("bert.pooler.dense", &e))?;
        let classifier =
            candle_nn::linear(config.hidden_size, 1, vb.pp("classifier")).map_err(|e| fail("classifier", &e))?;
        Ok(CrossEncoder { model, pooler, classifier, tokenizer, device })
    }

    fn score_batch(&self, query: &str, texts: &[&str]) -> candle_core::Result<Vec<f32>> {
        let pairs: Vec<EncodeInput> = texts.iter().map(|t| EncodeInput::Dual(query.into(), (*t).into())).collect();
        let encodings = self.tokenizer.encode_batch(pairs, true).map_err(|e| candle_core::Error::Msg(e.to_string()))?;
        let rows = encodings.len();
        let width = encodings.iter().map(|e| e.get_ids().len()).max().unwrap_or(0);
        let (mut ids, mut types, mut mask) = (Vec::new(), Vec::new(), Vec::new());
        for e in &encodings {
            ids.extend_from_slice(e.get_ids());
            types.extend_from_slice(e.get_type_ids());
            mask.extend_from_slice(e.get_attention_mask());
        }
        let ids = Tensor::from_vec(ids, (rows, width), &self.device)?;
        let types = Tensor::from_vec(types, (rows, width), &self.device)?;
        let mask = Tensor::from_vec(mask, (rows, width), &self.device)?;
        let hidden = self.model.forward(&ids, &types, Some(&mask))?;
        let cls = hidden.narrow(1, 0, 1)?.squeeze(1)?;
        let pooled = self.pooler.forward(&cls)?.tanh()?;
        self.classifier.forward(&pooled)?.squeeze(1)?.to_vec1::<f32>()
    }
}

impl Reranker for CrossEncoder {
    fn score(&self, query: &str, texts: &[&str]) -> Result<Vec<f32>> {
        // Pairs of similar length go in one batch (less padding to compute); the scores are put
        // back in the caller's order.
        let mut order: Vec<usize> = (0..texts.len()).collect();
        order.sort_by_key(|&i| texts[i].len());
        let mut out = vec![0f32; texts.len()];
        for chunk in order.chunks(BATCH) {
            let batch: Vec<&str> = chunk.iter().map(|&i| texts[i]).collect();
            let scores = self.score_batch(query, &batch).map_err(|e| Error::embed(format!("{MODEL_ID}: {e}")))?;
            for (&i, s) in chunk.iter().zip(scores) {
                out[i] = s;
            }
        }
        Ok(out)
    }

    fn model_id(&self) -> &str {
        MODEL_ID
    }

    fn revision(&self) -> &str {
        REVISION
    }
}

fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).map_err(|e| Error::embed(format!("{MODEL_ID}: reading {}: {e}", path.display())))
}

#[cfg(any(test, feature = "fake"))]
pub mod fake {
    //! A deterministic reranker for tests: the share of the query's words found in the text.

    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::Reranker;
    use crate::Result;

    /// The fake model's name and revision.
    pub const MODEL_ID: &str = "fake/word-overlap";
    pub const REVISION: &str = "1";

    /// Counts the pairs it scored, so a test can say "this search scored 30 texts".
    #[derive(Debug, Default)]
    pub struct FakeReranker {
        scored: AtomicUsize,
    }

    impl FakeReranker {
        pub fn new() -> FakeReranker {
            FakeReranker::default()
        }

        /// How many texts [`Reranker::score`] has scored so far.
        pub fn texts_scored(&self) -> usize {
            self.scored.load(Ordering::Relaxed)
        }
    }

    fn words(text: &str) -> Vec<String> {
        text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
    }

    /// The fake score of one pair: the fraction of the query's distinct words the text contains
    /// (0 to 1; 0 for a query with no word).
    pub fn overlap(query: &str, text: &str) -> f32 {
        let mut q = words(query);
        q.sort();
        q.dedup();
        if q.is_empty() {
            return 0.0;
        }
        let t = words(text);
        q.iter().filter(|w| t.contains(w)).count() as f32 / q.len() as f32
    }

    impl Reranker for FakeReranker {
        fn score(&self, query: &str, texts: &[&str]) -> Result<Vec<f32>> {
            self.scored.fetch_add(texts.len(), Ordering::Relaxed);
            Ok(texts.iter().map(|t| overlap(query, t)).collect())
        }

        fn model_id(&self) -> &str {
            MODEL_ID
        }

        fn revision(&self) -> &str {
            REVISION
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::FakeReranker;
    use super::*;

    #[test]
    fn the_fake_scores_the_share_of_query_words_in_each_text() {
        let r = FakeReranker::new();
        let s = r
            .score(
                "oxygen depletion in water",
                &["oxygen depletion", "pulse length", "Water, oxygen and depletion in it"],
            )
            .unwrap();
        assert_eq!(s, [0.5, 0.0, 1.0]);
        assert_eq!(r.texts_scored(), 3);
        assert_eq!(r.score("", &["x"]).unwrap(), [0.0]);
    }

    #[test]
    fn absent_model_and_no_network_names_the_model_and_the_cache() {
        let dir = std::env::temp_dir().join(format!("merlit-rerank-empty-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let result = CrossEncoder::load_with(Cache::new(dir.clone()), Some("http://127.0.0.1:1"));
        let _ = fs::remove_dir_all(&dir);
        let message = match result {
            Ok(_) => panic!("loading an absent model cannot succeed"),
            Err(e) => e.to_string(),
        };
        assert!(message.contains(MODEL_ID), "{message}");
        assert!(message.contains("Hugging Face cache"), "{message}");
    }
}
