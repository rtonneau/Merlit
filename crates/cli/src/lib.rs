//! The file-system and network side of the `literarthur` command: machine settings, issue files,
//! the git hook, the base check on disk (`check`, with git and the records database), `records.yaml`
//! validation and parsing (`records`), the WebPlotDigitizer import (`digitise`), the digiplot Working project of a paper's figures (`figures`), the generated files (`build`: INDEX.md, library.bib, the records database and the
//! records.yaml migration; the database is built with a bundled SQLite), authors.toml (`authors`), the disk reader of the core's files
//! (`source`), the converter (`ocr`: PDFs through the Mistral OCR API to paper folders), the Ingest runs and their
//! scan (`ingest`), the PDF text layer (`pdftext`), the task runner and its batches (`tasks`, formerly tasks.py), the Dashboard link's MCP bridge (`mcp`, formerly dashboard_mcp.py), and the outside services (the OS keyring for API keys, Crossref, OpenAlex; HTTP in
//! `net`). The Dashboard server links this library, so the settings are parsed and the services
//! asked in one place. The core (`literarthur-core`) stays pure and never comes here.

pub mod apikeys;
pub mod authors;
pub mod build;
pub mod check;
pub mod crossref;
pub mod dedup;
pub mod digitise;
pub mod figures;
pub mod flatten;
pub mod hooks;
pub mod ingest;
pub mod issue;
pub mod mcp;
pub mod net;
pub mod ocr;
pub mod openalex;
pub mod page;
pub mod pdftext;
pub mod pyjson;
pub mod records;
pub mod review;
pub mod semantic;
pub mod settings;
pub mod source;
pub mod spawn;
pub mod tasks;

use std::path::{Path, PathBuf};

/// The version `literarthur --version` prints after `literarthur `: the package version and the
/// build id of the sources (`build.rs`). The Dashboard links this library and runs the installed
/// `literarthur` for its batches: it refuses one whose `--version` is another build.
pub const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (build ", env!("LITERARTHUR_BUILD_ID"), ")");

/// The repository root: the nearest ancestor of `start` (itself included) that holds `papers/`
/// and `tags.toml`. None outside a LiterArthur checkout.
pub fn find_root(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|d| d.join("papers").is_dir() && d.join("tags.toml").is_file())
        .map(Path::to_path_buf)
}
