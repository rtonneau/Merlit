//! `literarthur build index`: `INDEX.md` from the cards, as `build.py index` wrote it (the text is
//! the core's, `literarthur_core::index`). Prints `wrote INDEX.md`.

use std::io::Write;
use std::path::Path;

use literarthur_core::index;

/// Write `root/INDEX.md`; prints `wrote INDEX.md` (exit 0), or the error on `err` (exit 1).
pub fn run(root: &Path, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let written = super::load_cards(root).and_then(|cards| {
        let path = root.join(index::NAME);
        std::fs::write(&path, index::index_text(&cards)).map_err(|e| format!("cannot write {}: {e}", path.display()))
    });
    match written {
        Ok(()) => {
            let _ = writeln!(out, "wrote {}", index::NAME);
            0
        }
        Err(e) => {
            let _ = writeln!(err, "error: {e}");
            1
        }
    }
}
