//! The real model against reference vectors made by Python sentence-transformers.
//!
//! `fixtures/minilm_reference.json` holds five texts (short, accented, and one of 530 word-pieces,
//! so past the 256 cut) with the vector Python gives each. It was made with a Python that has
//! `sentence-transformers` (endnote-mcp's uv tool environment has it), run with `-I` from the
//! repository root, and the model at the revision the file records:
//!
//! ```python
//! import json
//! from sentence_transformers import SentenceTransformer
//! long_text = " ".join("Water radiolysis under ultra-high dose rate irradiation changes the radical "
//!     "recombination kinetics and the yield of hydrogen peroxide, because the hydroxyl radicals react "
//!     "within the track before diffusing." for _ in range(12))
//! texts = [...]  # the "text" of each case of the file, long_text last
//! m = SentenceTransformer("sentence-transformers/all-MiniLM-L6-v2", device="cpu")
//! vecs = m.encode(texts, normalize_embeddings=True)
//! json.dump({"model": ..., "revision": ..., "cases": [{"text": t, "vector": [float(x) for x in v]}
//!     for t, v in zip(texts, vecs)]}, open("crates/semantic/tests/fixtures/minilm_reference.json", "w"))
//! ```
//!
//! The test is `#[ignore]`: it needs the model in the HF cache (downloaded on first use, about 90 MB)
//! and is slow in a debug build. Run it with
//! `cargo test -p literarthur-semantic --release -- --ignored minilm`.

use literarthur_semantic::minilm::{DIMENSIONS, MODEL_ID, REVISION};
use literarthur_semantic::{Embedder, MiniLm};

fn cosine(a: &[f32], b: &[f32]) -> f64 {
    let dot: f64 = a.iter().zip(b).map(|(x, y)| f64::from(*x) * f64::from(*y)).sum();
    let na: f64 = a.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>().sqrt();
    let nb: f64 = b.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>().sqrt();
    dot / (na * nb)
}

#[test]
#[ignore = "needs the model in the Hugging Face cache; run with --release -- --ignored minilm"]
fn minilm_matches_the_python_reference_vectors() {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/minilm_reference.json")).unwrap();
    assert_eq!(fixture["model"], MODEL_ID);
    assert_eq!(fixture["revision"], REVISION);
    let cases = fixture["cases"].as_array().unwrap();
    assert!(cases.len() >= 3);
    let texts: Vec<&str> = cases.iter().map(|c| c["text"].as_str().unwrap()).collect();
    let reference: Vec<Vec<f32>> = cases
        .iter()
        .map(|c| c["vector"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap() as f32).collect())
        .collect();

    let model = MiniLm::load().expect("the model is in the HF cache or downloadable");
    assert_eq!(model.model_id(), MODEL_ID);
    assert_eq!(model.revision(), REVISION);
    let vectors = model.embed(&texts).unwrap();
    assert_eq!(vectors.len(), texts.len());

    for (i, (got, want)) in vectors.iter().zip(&reference).enumerate() {
        assert_eq!(got.len(), DIMENSIONS);
        let norm: f64 = got.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>().sqrt();
        assert!((norm - 1.0).abs() < 1e-4, "case {i} is not unit length: {norm}");
        let c = cosine(got, want);
        println!("case {i}: cosine {c:.6} ({:.40})", texts[i]);
        assert!(c >= 0.999, "case {i}: cosine {c} with the Python vector");
    }

    // One text alone gives the same vector as inside a batch (padding is masked out).
    let alone = model.embed(&texts[1..2]).unwrap();
    assert!(cosine(&alone[0], &vectors[1]) >= 0.9999);
}
