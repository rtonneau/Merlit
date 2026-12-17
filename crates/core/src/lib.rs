//! The Core crate of Merlit: the base's domain logic (cards, frontmatter, authors, tags,
//! citations, issues, search), with no file-system or network access of its own. It reads the
//! base through a [`FileSource`]: the Dashboard server gives it the disk, the tests (and the
//! WebAssembly build) a [`MemSource`]. Nothing here writes: the server's write sides (tag and
//! author edits, card metadata, rulings) call these parsers and do their own I/O.
//!
//! Each module has a small `pub` entry point:
//!
//! - [`frontmatter::parse`]: the `---` block of a card, issue or task;
//! - [`strip::strip`]: Markdown and LaTeX markup to plain text, with a map back to the original;
//! - [`papers`]: `scan` (the Library), `detail`, `page` and `full_text` (the paper view);
//! - [`citation_ref`]: the `[@...]` citation grammar (`extract`, `parse`, `classify`, `cited_records`, page markers);
//! - [`records`]: the `records.yaml` spec: `parse`, `validate`, the canonical writer `dump` and
//!   the schema migrations (`migrate`);
//! - [`records_db`]: the rows, schema and SQL text of `records.sql` / `records.sqlite` (`rows`);
//! - [`digitise`]: WebPlotDigitizer exports as digitised records (`read_points`, `append_points`) and
//!   the check of a digitised record against its file (`digitised_errors`);
//! - [`figures`]: the `figures.yaml` spec, a paper's Figure list: `parse`, `validate`, the canonical writer
//!   `dump`, the checks against the paper's files (`file_errors`) and the update of a re-import
//!   (`set_digitisation`, `retire_blockers`);
//! - [`dedup`]: is a PDF already in the base? (`match_text`, `match_identity`, `card_record`);
//! - [`pytext`]: Python-compatible `strip` / `splitlines` / `repr` and regex classes for code ported from Python;
//! - [`lite`]: a paper's `.lite.md` text from its OCR response (`lite_text`, the converter's pipeline with
//!   [`mdtrim`]'s `trim`) and the rebuild decision (`rebuild`); [`corrections`]: `corrections.yaml`
//!   (`parse`, `apply`, the check heuristic `unchecked_errors`); [`difflib`]: Python's `unified_diff`;
//! - [`citations`]: `base_papers` and `for_paper` (citations inside the base);
//! - [`check`]: the base check (`check`: every rule of the base, as `Failure`s with a paper and a kind);
//! - [`tags`]: `load` and `list` (`tags.toml` and the cards using each tag);
//! - [`references`]: `references.bib`, the Listed references (`load`, `parse`, `dump`, `find`, `new_key`),
//!   and the works read from a BibTeX or RIS file (`references::import::read`, with [`ris`]);
//! - [`document_citation`]: the citations Merlit keeps in a Word document, with the details of their works;
//! - [`collections`]: `collections.toml` (`load`, `parse`, `dump`), the edits of the Collections, and the papers
//!   each of them and each fixed entry of the Side bar shows;
//! - [`authors`]: `list` and `load` (the Author entries and `authors.toml`), `validate` and `dump`;
//! - [`index`] and [`bib`]: the generated `INDEX.md` and `library.bib` (`load_cards`, `index_text`,
//!   `bib_text`);
//! - [`issues`]: `list`, `get` and `context` (the issue queue and the passage an issue cites);
//! - [`tasks`]: the task file (`Task::parse`, `task_errors`), the agent's command and allowed rules
//!   (`agent_command`, `allowed_tools`) and the texts `merlit tasks` writes;
//! - [`search::SearchIndex`]: the full-text index (`build`, `update_path`, `search`).

pub mod api;
pub mod authors;
pub mod bib;
pub mod check;
pub mod citation_ref;
pub mod citations;
pub mod collections;
pub mod corrections;
pub mod dedup;
pub mod difflib;
pub mod digitise;
pub mod document_citation;
pub mod figures;
pub mod frontmatter;
pub mod index;
pub mod issues;
pub mod lite;
pub mod mdtrim;
pub mod papers;
pub mod pytext;
pub mod records;
pub mod records_db;
pub mod references;
pub mod ris;
pub mod search;
pub mod source;
pub mod strip;
pub mod tags;
pub mod tasks;

pub use source::{FileSource, MemSource};
