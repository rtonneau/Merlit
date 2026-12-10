//! The real model against reference vectors made by Python sentence-transformers.
//!
//! `fixtures/bge_small_reference.json` holds four documents (short, accented, with symbols, and one
//! of 1058 word-pieces, so past the 512 cut) and three queries, each with the vector Python gives it.
//! A query is encoded with the model's instruction in front of it (`query_prefix` of the file);
//! a document is encoded as it is. It was made with a Python that has `sentence-transformers`
//! (endnote-mcp's uv tool environment has it), run with `-I`, and the model at the revision the file
//! records:
//!
//! ```python
//! import json
//! from sentence_transformers import SentenceTransformer
//! MODEL = "BAAI/bge-small-en-v1.5"
//! REVISION = "5c38ec7c405ec4b44b94cc5a9bb96e735b38267a"
//! PREFIX = "Represent this sentence for searching relevant passages: "
//! long_text = " ".join("Water radiolysis under ultra-high dose rate irradiation changes the radical "
//!     "recombination kinetics and the yield of hydrogen peroxide, because the hydroxyl radicals react "
//!     "within the track before diffusing." for _ in range(24))
//! documents = [...]  # the "text" of each entry of "documents" of the file, long_text last
//! queries = [...]    # the "text" of each entry of "queries"
//! m = SentenceTransformer(MODEL, device="cpu", revision=REVISION)
//! assert m.max_seq_length == 512
//! doc_vecs = m.encode(documents, normalize_embeddings=True)
//! query_vecs = m.encode([PREFIX + q for q in queries], normalize_embeddings=True)
//! json.dump({"model": MODEL, "revision": REVISION, "query_prefix": PREFIX,
//!     "note": "...",
//!     "documents": [{"text": t, "vector": [float(x) for x in v]} for t, v in zip(documents, doc_vecs)],
//!     "queries": [{"text": t, "vector": [float(x) for x in v]} for t, v in zip(queries, query_vecs)]},
//!     open("crates/semantic/tests/fixtures/bge_small_reference.json", "w", encoding="utf-8"),
//!     ensure_ascii=False, indent=1)
//! ```
//!
//! The test is `#[ignore]`: it needs the model in the HF cache (downloaded on first use, about 130 MB)
//! and is slow in a debug build. Run it with
//! `cargo test -p literarthur-semantic --release -- --ignored bge`.

use literarthur_semantic::bge::{DIMENSIONS, MODEL_ID, QUERY_PREFIX, REVISION};
use literarthur_semantic::{Bge, Embedder};

fn cosine(a: &[f32], b: &[f32]) -> f64 {
    let dot: f64 = a.iter().zip(b).map(|(x, y)| f64::from(*x) * f64::from(*y)).sum();
    let na: f64 = a.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>().sqrt();
    let nb: f64 = b.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>().sqrt();
    dot / (na * nb)
}

fn entries(fixture: &serde_json::Value, name: &str) -> (Vec<String>, Vec<Vec<f32>>) {
    let cases = fixture[name].as_array().unwrap();
    assert!(cases.len() >= 3, "{name}");
    let texts = cases.iter().map(|c| c["text"].as_str().unwrap().to_string()).collect();
    let vectors = cases
        .iter()
        .map(|c| c["vector"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap() as f32).collect())
        .collect();
    (texts, vectors)
}

fn assert_matches(what: &str, i: usize, text: &str, got: &[f32], want: &[f32]) {
    assert_eq!(got.len(), DIMENSIONS);
    let norm: f64 = got.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>().sqrt();
    assert!((norm - 1.0).abs() < 1e-4, "{what} {i} is not unit length: {norm}");
    let c = cosine(got, want);
    println!("{what} {i}: cosine {c:.6} ({:.40})", text);
    assert!(c >= 0.999, "{what} {i}: cosine {c} with the Python vector");
}

#[test]
#[ignore = "needs the model in the Hugging Face cache; run with --release -- --ignored bge"]
fn bge_matches_the_python_reference_vectors() {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/bge_small_reference.json")).unwrap();
    assert_eq!(fixture["model"], MODEL_ID);
    assert_eq!(fixture["revision"], REVISION);
    assert_eq!(fixture["query_prefix"], QUERY_PREFIX);
    let (documents, doc_reference) = entries(&fixture, "documents");
    let (queries, query_reference) = entries(&fixture, "queries");

    let model = Bge::load().expect("the model is in the HF cache or downloadable");
    assert_eq!(model.model_id(), MODEL_ID);
    assert_eq!(model.revision(), REVISION);

    let doc_refs: Vec<&str> = documents.iter().map(String::as_str).collect();
    let vectors = model.embed_documents(&doc_refs).unwrap();
    assert_eq!(vectors.len(), documents.len());
    for (i, (got, want)) in vectors.iter().zip(&doc_reference).enumerate() {
        assert_matches("document", i, &documents[i], got, want);
    }

    for (i, (query, want)) in queries.iter().zip(&query_reference).enumerate() {
        let got = model.embed_query(query).unwrap();
        assert_matches("query", i, query, &got, want);
    }

    // The query instruction matters: a query embedded as a document is a different vector.
    let as_document = model.embed_documents(&[queries[0].as_str()]).unwrap();
    assert!(cosine(&as_document[0], &query_reference[0]) < 0.999);

    // One text alone gives the same vector as inside a batch (padding is masked out).
    let alone = model.embed_documents(&doc_refs[1..2]).unwrap();
    assert!(cosine(&alone[0], &vectors[1]) >= 0.9999);
}
