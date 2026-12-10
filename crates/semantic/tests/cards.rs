//! Card vector texts against the model's 512 word-piece limit, on the real base.
//!
//! `#[ignore]`: needs the model in the HF cache and the base under the repository root. Run with
//! `cargo test -p literarthur-semantic --release -- --ignored cards --nocapture`.

use std::path::Path;

use literarthur_core::papers;
use literarthur_semantic::passages::card_texts;
use literarthur_semantic::{Bge, DiskSource};

const MAX_WORD_PIECES: usize = 512;

#[test]
#[ignore = "needs the model in the Hugging Face cache and the base; run with --release -- --ignored cards"]
fn no_card_text_of_the_base_exceeds_the_model_limit() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let src = DiskSource::new(&root);
    let model = Bge::load().expect("the model is in the HF cache or downloadable");
    let (mut cards, mut total, mut longest) = (0usize, 0usize, 0usize);
    let mut over: Vec<String> = Vec::new();
    for paper in papers::scan(&src).papers {
        let Ok(doc) = std::fs::read_to_string(root.join("papers").join(&paper.folder).join("card.md")) else {
            continue;
        };
        let (_, texts) = card_texts(&paper.folder, &doc).unwrap();
        cards += 1;
        for (i, t) in texts.iter().enumerate() {
            let n = model.word_pieces(t).unwrap();
            total += 1;
            longest = longest.max(n);
            if n > MAX_WORD_PIECES {
                over.push(format!("{} text {i}: {n} word-pieces", paper.key));
            }
        }
    }
    println!("cards {cards}, texts {total}, longest {longest} word-pieces, over {MAX_WORD_PIECES}: {}", over.len());
    assert!(cards > 0, "no card found: is the base under {}?", root.display());
    assert!(over.is_empty(), "card texts over {MAX_WORD_PIECES} word-pieces: {over:?}");
}
