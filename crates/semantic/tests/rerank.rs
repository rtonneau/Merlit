//! The real cross-encoder against reference scores made by Python sentence-transformers.
//!
//! `fixtures/cross_encoder_reference.json` holds six (query, text) pairs (a relevant text, an
//! irrelevant one, one with accents and symbols, an off-topic pair, one of 412 word-pieces and one
//! of 1072, both past the 256 cut, the first below the model's own 512 limit) and the
//! score Python gives each: the model's raw logit (`num_labels` 1, the checkpoint's `sbert_ce_default_activation_function` is Identity). It was made with a Python that
//! has `sentence-transformers` (endnote-mcp's uv tool environment has it), run with `-I`, and the
//! model at the revision the file records:
//!
//! ```python
//! import json, sys
//! import torch
//! from sentence_transformers import CrossEncoder
//! MODEL = "cross-encoder/ms-marco-MiniLM-L-6-v2"
//! REVISION = "233902d25c440f23af6f7d6e94d2946bac0bee0a"
//! unit = ("Water radiolysis under ultra-high dose rate irradiation changes the radical "
//!     "recombination kinetics and the yield of hydrogen peroxide, because the hydroxyl radicals react "
//!     "within the track before diffusing.")
//! mid_text = " ".join(unit for _ in range(9))    # 412 word-pieces with the query
//! long_text = " ".join(unit for _ in range(24))  # 1072
//! pairs = [...]  # the ("query", "text") of each entry of "pairs" of the file; mid_text, long_text last
//! m = CrossEncoder(MODEL, device="cpu", revision=REVISION, max_length=256)
//! scores = m.predict(pairs, activation_fn=torch.nn.Identity(), batch_size=2)
//! # cross-check: the raw logit of the HF sequence-classification head, truncated at 256
//! tok, hf = m.tokenizer, m.model
//! with torch.no_grad():
//!     raw = [float(hf(**tok([q], [d], truncation=True, max_length=256, return_tensors="pt")).logits[0, 0])
//!            for q, d in pairs]
//! assert all(abs(float(s) - r) < 1e-4 for s, r in zip(scores, raw))
//! lens = [len(tok(q, d, truncation=False)["input_ids"]) for q, d in pairs]
//! json.dump({"model": MODEL, "revision": REVISION, "note": "...",
//!     "pairs": [{"query": q, "text": d, "word_pieces": n, "score": float(s)}
//!               for (q, d), n, s in zip(pairs, lens, scores)]},
//!     open("crates/semantic/tests/fixtures/cross_encoder_reference.json", "w", encoding="utf-8"),
//!     ensure_ascii=False, indent=1)
//! ```
//!
//! The checkpoint holds `bert.pooler.dense` and `classifier` (both loaded: the score is the
//! classifier of the tanh-pooled first token). The test is `#[ignore]`: it needs the model in the HF
//! cache (downloaded on first use, about 90 MB) and is slow in a debug build. Run it with
//! `cargo test -p merlit-semantic --release -- --ignored rerank`.

use merlit_semantic::rerank::{MODEL_ID, REVISION};
use merlit_semantic::{CrossEncoder, Reranker};

#[test]
#[ignore = "needs the model in the Hugging Face cache; run with --release -- --ignored rerank"]
fn the_cross_encoder_matches_the_python_reference_scores() {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/cross_encoder_reference.json")).unwrap();
    assert_eq!(fixture["model"], MODEL_ID);
    assert_eq!(fixture["revision"], REVISION);
    let pairs = fixture["pairs"].as_array().unwrap();
    assert!(pairs.len() >= 4);
    let field = |p: &serde_json::Value, name: &str| p[name].as_str().unwrap().to_string();

    let model = CrossEncoder::load().expect("the model is in the HF cache or downloadable");
    assert_eq!(model.model_id(), MODEL_ID);
    assert_eq!(model.revision(), REVISION);

    // The pairs of one query go together as in a search; the fixture's pairs have different
    // queries, so each is scored alone, and then all of them again with the first query's texts
    // in one batch to see that padding is masked out.
    let mut longest = 0;
    for (i, p) in pairs.iter().enumerate() {
        let (query, text) = (field(p, "query"), field(p, "text"));
        let want = p["score"].as_f64().unwrap() as f32;
        let got = model.score(&query, &[text.as_str()]).unwrap();
        assert_eq!(got.len(), 1);
        println!("pair {i}: rust {:.5} python {want:.5} ({} word-pieces)", got[0], p["word_pieces"]);
        assert!(
            (got[0] - want).abs() <= 1e-3 + 1e-4 * want.abs(),
            "pair {i}: {} against the Python score {want}",
            got[0]
        );
        longest = longest.max(p["word_pieces"].as_u64().unwrap());
    }
    assert!(longest > 256, "the fixture must hold a pair past the 256 cut");

    // One query, all the texts in one call: the same scores as alone, in the caller's order
    // (texts of very different lengths are sorted into batches inside).
    let query = field(&pairs[0], "query");
    let texts: Vec<String> = pairs.iter().map(|p| field(p, "text")).collect();
    let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
    let together = model.score(&query, &refs).unwrap();
    assert_eq!(together.len(), refs.len());
    for (i, text) in refs.iter().enumerate() {
        let alone = model.score(&query, &[text]).unwrap()[0];
        assert!((together[i] - alone).abs() <= 1e-3, "text {i}: {} in a batch, {alone} alone", together[i]);
    }
    // and the relevant text beats the irrelevant one for that query
    assert!(together[0] > together[1] + 5.0);
}
