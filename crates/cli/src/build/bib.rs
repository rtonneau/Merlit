//! `merlit build bib [--card-wins KEY FIELDS]`: `library.bib` from the cards, keeping the
//! fields of the current file the cards lack, as `build.py bib` wrote it (the merge rule and the
//! text are the core's, `merlit_core::bib`). Prints `wrote library.bib`.

use std::io::Write;
use std::path::Path;

use merlit_core::bib;

/// `FIELDS` of `--card-wins KEY FIELDS`: comma-separated, each stripped, empty ones dropped.
pub fn split_fields(fields: &str) -> Vec<String> {
    fields.split(',').map(merlit_core::pytext::strip).filter(|f| !f.is_empty()).map(str::to_string).collect()
}

/// Write `root/library.bib`; prints `wrote library.bib` (exit 0). A bad `card_wins`, or a card or
/// library.bib that is not UTF-8 text, prints its message on `err` and writes nothing (exit 2, as
/// build.py, whose decoding error was a ValueError too); a failed write exits 1.
pub fn run(root: &Path, card_wins: Option<(&str, &[String])>, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let path = root.join(bib::NAME);
    let current = if path.is_file() {
        match std::fs::read(&path)
            .map_err(|e| e.to_string())
            .and_then(|b| String::from_utf8(b).map_err(|_| "not UTF-8 text".to_string()))
        {
            Ok(t) => Some(t),
            Err(e) => {
                let _ = writeln!(err, "error: {}: {e}", path.display());
                return 2;
            }
        }
    } else {
        None
    };
    let cards = match super::load_cards(root) {
        Ok(c) => c,
        Err(e) => {
            let _ = writeln!(err, "error: {e}");
            return 2;
        }
    };
    let text = match bib::bib_text(&cards, current.as_deref(), card_wins) {
        Ok(t) => t,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            return 2;
        }
    };
    if let Err(e) = std::fs::write(&path, text) {
        let _ = writeln!(err, "error: cannot write {}: {e}", path.display());
        return 1;
    }
    let _ = writeln!(out, "wrote {}", bib::NAME);
    0
}
