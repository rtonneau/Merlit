//! Passage windows against the model's 512 word-piece limit, on the real base.
//!
//! `#[ignore]`: needs the model in the HF cache and the base under the repository root. Run with
//! `cargo test -p literarthur-semantic --release -- --ignored windows --nocapture`.

use std::path::Path;

use literarthur_core::papers;
use literarthur_semantic::passages::paper_passages;
use literarthur_semantic::{Bge, DiskSource};

const MAX_WORD_PIECES: usize = 512;

#[test]
#[ignore = "needs the model in the Hugging Face cache and the base; run with --release -- --ignored windows"]
fn few_passages_of_the_base_exceed_the_model_limit() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let src = DiskSource::new(&root);
    let model = Bge::load().expect("the model is in the HF cache or downloadable");
    let (mut total, mut truncated, mut longest) = (0usize, 0usize, 0usize);
    for paper in papers::scan(&src).papers {
        for p in paper_passages(&src, &paper.folder, &paper.key) {
            let n = model.word_pieces(&p.text).unwrap();
            total += 1;
            longest = longest.max(n);
            if n > MAX_WORD_PIECES {
                truncated += 1;
            }
        }
    }
    println!("passages {total}, over {MAX_WORD_PIECES} word-pieces {truncated}, longest {longest}");
    assert!(total > 0, "no passage found: is the base under {}?", root.display());
    // Tables and equations tokenize to many word-pieces per word, so a few windows always run over:
    // 300-word windows truncated 26 % of the base, 200-word ones under 4 %. Allow 5 %.
    assert!(truncated * 20 <= total, "{truncated} of {total} passages are truncated (longest {longest})");
}
