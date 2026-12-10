//! [`Bge`]: `BAAI/bge-small-en-v1.5` run by candle's BERT on the CPU (ADR 0011).
//!
//! The recipe is the model's own (sentence-transformers, `1_Pooling/config.json`): the
//! `tokenizer.json` of the model, truncation at 512 word-pieces (special tokens included), the BERT
//! encoder, the vector of the first token (`[CLS]` pooling, not a mean), then L2 normalisation. A
//! query is embedded with the model's instruction in front ([`QUERY_PREFIX`]); a document (a card or
//! a Passage) is embedded as it is. Everything is pure Rust: candle
//! (no MKL, no onnxruntime), `tokenizers` with `fancy-regex` (no onig) and `hf-hub`'s blocking
//! client over rustls.
//!
//! The files come from the Hugging Face cache shared with the Python tools (`~/.cache/huggingface/hub`,
//! or `$HF_HOME/hub`): the pinned snapshot is used as it stands, and downloaded on first use only
//! when it is missing.

use std::fs;
use std::path::{Path, PathBuf};

use candle_core::{DType, Device, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::bert::{BertModel, Config};
use hf_hub::api::sync::ApiBuilder;
use hf_hub::{Cache, Repo, RepoType};
use tokenizers::{PaddingParams, PaddingStrategy, Tokenizer, TruncationParams};

use crate::{Embedder, Error, Result};

/// The model's name on the Hugging Face Hub: part of the Vector cache key.
pub const MODEL_ID: &str = "BAAI/bge-small-en-v1.5";

/// The pinned revision (a commit of the model's repository): part of the Vector cache key, so a
/// change of revision re-embeds everything. Bumping it is a deliberate act.
pub const REVISION: &str = "5c38ec7c405ec4b44b94cc5a9bb96e735b38267a";

/// The model's `max_seq_length`: texts are cut at this many word-pieces, `[CLS]` and `[SEP]` included.
pub const MAX_WORD_PIECES: usize = 512;

/// The instruction the model's authors put in front of a search query (and of nothing else).
pub const QUERY_PREFIX: &str = "Represent this sentence for searching relevant passages: ";

/// The size of a vector.
pub const DIMENSIONS: usize = 384;

/// Texts embedded per forward pass: bounds the memory of long Passages.
const BATCH: usize = 16;

const FILES: [&str; 3] = ["config.json", "tokenizer.json", "model.safetensors"];

/// The bge-small-en-v1.5 embedder.
pub struct Bge {
    model: BertModel,
    tokenizer: Tokenizer,
    device: Device,
}

impl Bge {
    /// Load the model from the shared HF cache (`$HF_HOME/hub` or `~/.cache/huggingface/hub`),
    /// downloading it first when the pinned revision is not there.
    pub fn load() -> Result<Bge> {
        Bge::load_with(Cache::from_env(), None)
    }

    /// [`Bge::load`] with an explicit HF cache and, for tests, a Hub endpoint (default
    /// `https://huggingface.co`).
    pub fn load_with(cache: Cache, endpoint: Option<&str>) -> Result<Bge> {
        let paths = locate(&cache, endpoint, MODEL_ID, REVISION, &FILES)?;
        Bge::from_files(&paths[0], &paths[1], &paths[2])
    }

    /// Build the embedder from the three files of a snapshot.
    pub fn from_files(config: &Path, tokenizer: &Path, weights: &Path) -> Result<Bge> {
        let config: Config = serde_json::from_slice(&read(config)?)
            .map_err(|e| Error::embed(format!("{MODEL_ID}: config.json: {e}")))?;
        let mut tokenizer = Tokenizer::from_file(tokenizer)
            .map_err(|e| Error::embed(format!("{MODEL_ID}: tokenizer.json: {e}")))?;
        tokenizer
            .with_truncation(Some(TruncationParams {
                max_length: MAX_WORD_PIECES,
                ..Default::default()
            }))
            .map_err(|e| Error::embed(format!("{MODEL_ID}: truncation: {e}")))?;
        tokenizer.with_padding(Some(PaddingParams {
            strategy: PaddingStrategy::BatchLongest,
            pad_id: config.pad_token_id as u32,
            ..Default::default()
        }));
        let device = Device::Cpu;
        let vb = VarBuilder::from_buffered_safetensors(read(weights)?, DType::F32, &device)
            .map_err(|e| Error::embed(format!("{MODEL_ID}: model.safetensors: {e}")))?;
        let model = BertModel::load(vb, &config)
            .map_err(|e| Error::embed(format!("{MODEL_ID}: loading the weights: {e}")))?;
        Ok(Bge { model, tokenizer, device })
    }

    /// The number of word-pieces of `text` before the model's 512 cut (special tokens included).
    pub fn word_pieces(&self, text: &str) -> Result<usize> {
        let e = self
            .tokenizer
            .encode(text, true)
            .map_err(|e| Error::embed(format!("{MODEL_ID}: tokenizing: {e}")))?;
        Ok(e.get_ids().len() + e.get_overflowing().iter().map(|o| o.get_ids().len()).sum::<usize>())
    }

    fn embed_batch(&self, texts: &[&str]) -> candle_core::Result<Vec<Vec<f32>>> {
        let encodings = self
            .tokenizer
            .encode_batch(texts.to_vec(), true)
            .map_err(|e| candle_core::Error::Msg(e.to_string()))?;
        let rows = encodings.len();
        let width = encodings.iter().map(|e| e.get_ids().len()).max().unwrap_or(0);
        let mut ids = Vec::with_capacity(rows * width);
        let mut mask = Vec::with_capacity(rows * width);
        for e in &encodings {
            ids.extend_from_slice(e.get_ids());
            mask.extend_from_slice(e.get_attention_mask());
        }
        let ids = Tensor::from_vec(ids, (rows, width), &self.device)?;
        let mask = Tensor::from_vec(mask, (rows, width), &self.device)?;
        let token_types = ids.zeros_like()?;
        let hidden = self.model.forward(&ids, &token_types, Some(&mask))?;
        // [CLS] pooling: the vector of the first token (padding is on the right, so it is never
        // a pad), then L2 normalisation.
        let cls = hidden.narrow(1, 0, 1)?.squeeze(1)?;
        let norm = cls.sqr()?.sum_keepdim(1)?.sqrt()?.clamp(1e-12, f64::INFINITY)?;
        cls.broadcast_div(&norm)?.to_vec2::<f32>()
    }
}

impl Embedder for Bge {
    fn embed_documents(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>> {
        self.embed_texts(texts)
    }

    fn embed_query(&self, query: &str) -> Result<Vec<f32>> {
        let mut v = self.embed_texts(&[&format!("{QUERY_PREFIX}{query}")])?;
        Ok(v.remove(0))
    }

    fn model_id(&self) -> &str {
        MODEL_ID
    }

    fn revision(&self) -> &str {
        REVISION
    }
}

impl Bge {
    /// Embed texts as they are, in batches of [`BATCH`].
    fn embed_texts(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>> {
        let mut out = Vec::with_capacity(texts.len());
        for batch in texts.chunks(BATCH) {
            out.extend(
                self.embed_batch(batch)
                    .map_err(|e| Error::embed(format!("{MODEL_ID}: {e}")))?,
            );
        }
        Ok(out)
    }
}

fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).map_err(|e| Error::embed(format!("{MODEL_ID}: reading {}: {e}", path.display())))
}

/// The folder of a pinned snapshot in an HF cache.
fn snapshot_dir(cache: &Cache, model_id: &str, revision: &str) -> PathBuf {
    cache
        .path()
        .join(Repo::new(model_id.to_string(), RepoType::Model).folder_name())
        .join("snapshots")
        .join(revision)
}

/// The paths of `files` in the pinned snapshot of `model_id`, downloading what the cache lacks.
/// Shared with the cross-encoder ([`crate::rerank`]).
pub(crate) fn locate(cache: &Cache, endpoint: Option<&str>, model_id: &str, revision: &str, files: &[&str]) -> Result<Vec<PathBuf>> {
    let dir = snapshot_dir(cache, model_id, revision);
    if files.iter().all(|f| dir.join(f).is_file()) {
        return Ok(files.iter().map(|f| dir.join(f)).collect());
    }
    let mut builder = ApiBuilder::from_cache(cache.clone()).with_progress(false);
    if let Some(endpoint) = endpoint {
        builder = builder.with_endpoint(endpoint.to_string());
    }
    let download = |e: &dyn std::fmt::Display| {
        Error::embed(format!(
            "the model {model_id} (revision {revision}) is not in the Hugging Face cache {} and              could not be downloaded ({e}); connect to the network once, or copy the model folder              from another machine's cache",
            cache.path().display()
        ))
    };
    let api = builder.build().map_err(|e| download(&e))?;
    let repo = api.repo(Repo::with_revision(model_id.to_string(), RepoType::Model, revision.to_string()));
    files.iter().map(|f| repo.get(f).map_err(|e| download(&e))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_model_and_no_network_names_the_model_and_the_cache() {
        let dir = std::env::temp_dir().join(format!("literarthur-bge-empty-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // Port 1 of the loopback: nothing listens, the connection is refused at once.
        let result = Bge::load_with(Cache::new(dir.clone()), Some("http://127.0.0.1:1"));
        let _ = fs::remove_dir_all(&dir);
        let message = match result {
            Ok(_) => panic!("loading an absent model cannot succeed"),
            Err(e) => e.to_string(),
        };
        assert!(message.contains(MODEL_ID), "{message}");
        assert!(message.contains("Hugging Face cache"), "{message}");
        assert!(message.contains(&dir.display().to_string()), "{message}");
    }
}
