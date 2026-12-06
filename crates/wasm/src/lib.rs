//! The Mobile Dashboard's read core: the Core crate (`literarthur-core`) over a Snapshot held in
//! memory, compiled to WebAssembly with wasm-bindgen.
//!
//! The service worker fills a [`Core`] with the Snapshot's files (`insertText` / `insertBytes`,
//! one call per file: `web/src/mobile/worker/wasm.ts` `coreFromFiles`), then asks it the read
//! routes of the Dashboard server, one method each. Every answer is the body the server sends for
//! that route, as the Core crate's generated (tsify) type: the same JSON, built by the same code.
//! A method returns `undefined` where the server answers 404.
//!
//! Paths are matched exactly, case included (a [`MemSource`]), as the Snapshot's file map did in the
//! JavaScript core it replaced; the desktop disk on Windows is case-insensitive, which no golden case relies on.
//!
//! The logic lives in [`Base`], plain Rust, so the native tests run it; [`Core`] only converts its
//! answers to JS values.

use std::cell::OnceCell;

use literarthur_core::api::{ApiError, AuthorList, FullText, IssueDetail, PageText, TagList};
use literarthur_core::issues::IssueList;
use literarthur_core::papers::{Detail, Library};
use literarthur_core::search::{SearchIndex, SearchResult};
use literarthur_core::{authors, issues, papers, tags, MemSource};
use serde::Serialize;
use tsify::{Ts, Tsify};
use wasm_bindgen::prelude::*;

/// Default and largest number of hits one search returns: the server's `SEARCH_LIMIT` and
/// `SEARCH_LIMIT_MAX` (dashboard/src/main.rs), checked by the golden cases `search_synthetic_limit_*`.
pub const SEARCH_LIMIT: usize = 50;
pub const SEARCH_LIMIT_MAX: usize = 500;

/// `GET /api/papers/<folder>`: the paper, or `{error}` when its card cannot be read (the server's
/// 422). The two are told apart by the `error` field.
#[derive(Debug, Serialize, Tsify)]
#[serde(untagged)]
pub enum PaperAnswer {
    Paper(Box<Detail>),
    Unreadable(ApiError),
}

/// The base in memory and its search index, built at the first search.
#[derive(Default)]
pub struct Base {
    src: MemSource,
    index: OnceCell<SearchIndex>,
}

impl Base {
    /// Add or replace a file; the search index is rebuilt at the next search.
    pub fn insert(&mut self, path: &str, bytes: impl Into<Vec<u8>>) {
        self.src.insert(path, bytes);
        self.index.take();
    }

    /// `GET /api/papers`
    pub fn papers(&self) -> Library {
        papers::scan(&self.src)
    }

    /// `GET /api/papers/<folder>`; None is a 404.
    pub fn paper(&self, folder: &str) -> Option<PaperAnswer> {
        Some(match papers::detail(&self.src, folder)? {
            Ok(d) => PaperAnswer::Paper(Box::new(d)),
            // the server's message (dashboard/src/main.rs `get_paper`), checked by the golden cases
            Err(e) => PaperAnswer::Unreadable(ApiError { error: format!("cannot read the card: {e}") }),
        })
    }

    /// `GET /api/papers/<folder>/page?page=N[&si=true]`; None is a 404.
    pub fn page(&self, folder: &str, si: bool, page: u32) -> Option<PageText> {
        papers::page(&self.src, folder, si, page).map(|text| PageText { page, si, text })
    }

    /// `GET /api/papers/<folder>/text[?si=true]`; None is a 404.
    pub fn text(&self, folder: &str, si: bool) -> Option<FullText> {
        papers::full_text(&self.src, folder, si).map(|(file, text)| FullText { file, si, text })
    }

    /// `GET /api/search?q=..[&limit=N]`: `limit` defaults to [`SEARCH_LIMIT`] and is capped at
    /// [`SEARCH_LIMIT_MAX`].
    pub fn search(&self, q: &str, limit: Option<usize>) -> SearchResult {
        let limit = limit.unwrap_or(SEARCH_LIMIT).min(SEARCH_LIMIT_MAX);
        self.index.get_or_init(|| SearchIndex::build(&self.src)).search(q, limit)
    }

    /// `GET /api/tags`
    pub fn tags(&self) -> TagList {
        TagList { tags: tags::list(&self.src) }
    }

    /// `GET /api/authors`
    pub fn authors(&self) -> AuthorList {
        AuthorList { authors: authors::list(&self.src) }
    }

    /// `GET /api/issues`
    pub fn issues(&self) -> IssueList {
        issues::list(&self.src)
    }

    /// `GET /api/issues/<id>`; None is a 404.
    pub fn issue(&self, id: &str) -> Option<IssueDetail> {
        let issue = issues::get(&self.src, id)?;
        let context = issues::context(&self.src, &issue);
        Some(IssueDetail { context, issue })
    }
}

/// A value as its generated TypeScript type; a failed conversion is thrown as a JS `Error`.
fn ts<T: Tsify + Serialize>(value: &T) -> Result<Ts<T>, JsError> {
    Ok(Ts::from_rust(value)?)
}

/// The read core over the files of a Snapshot. Free it (`free()`) when the Snapshot changes.
#[wasm_bindgen]
#[derive(Default)]
pub struct Core {
    base: Base,
}

#[wasm_bindgen]
impl Core {
    /// An empty base.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Core {
        Core::default()
    }

    /// Add or replace a text file (`papers/<folder>/card.md`: a path relative to the repository
    /// root, `/` separators). The text is stored as UTF-8.
    #[wasm_bindgen(js_name = insertText)]
    pub fn insert_text(&mut self, path: &str, text: &str) {
        self.base.insert(path, text);
    }

    /// Add or replace a file from its bytes (a figure of a paper's `assets/`).
    #[wasm_bindgen(js_name = insertBytes)]
    pub fn insert_bytes(&mut self, path: &str, bytes: &[u8]) {
        self.base.insert(path, bytes);
    }

    /// `GET /api/papers`
    pub fn papers(&self) -> Result<Ts<Library>, JsError> {
        ts(&self.base.papers())
    }

    /// `GET /api/papers/<folder>`: the paper, `{error}` (a 422), or undefined (a 404).
    pub fn paper(&self, folder: &str) -> Result<Option<Ts<PaperAnswer>>, JsError> {
        self.base.paper(folder).as_ref().map(ts).transpose()
    }

    /// `GET /api/papers/<folder>/page?page=N[&si=true]`; undefined is a 404.
    pub fn page(&self, folder: &str, si: bool, page: u32) -> Result<Option<Ts<PageText>>, JsError> {
        self.base.page(folder, si, page).as_ref().map(ts).transpose()
    }

    /// `GET /api/papers/<folder>/text[?si=true]`; undefined is a 404.
    pub fn text(&self, folder: &str, si: bool) -> Result<Option<Ts<FullText>>, JsError> {
        self.base.text(folder, si).as_ref().map(ts).transpose()
    }

    /// `GET /api/search?q=..[&limit=N]`: `limit` defaults to 50 and is capped at 500. The index
    /// is built at the first search after a file was inserted.
    pub fn search(&self, q: &str, limit: Option<u32>) -> Result<Ts<SearchResult>, JsError> {
        ts(&self.base.search(q, limit.map(|n| n as usize)))
    }

    /// `GET /api/tags`
    pub fn tags(&self) -> Result<Ts<TagList>, JsError> {
        ts(&self.base.tags())
    }

    /// `GET /api/authors`
    pub fn authors(&self) -> Result<Ts<AuthorList>, JsError> {
        ts(&self.base.authors())
    }

    /// `GET /api/issues`
    pub fn issues(&self) -> Result<Ts<IssueList>, JsError> {
        ts(&self.base.issues())
    }

    /// `GET /api/issues/<id>`; undefined is a 404.
    pub fn issue(&self, id: &str) -> Result<Option<Ts<IssueDetail>>, JsError> {
        self.base.issue(id).as_ref().map(ts).transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Base {
        let mut b = Base::default();
        b.insert("papers/2099_A/card.md", "---\nkey: A_2099\ntitle: Alpha\nyear: 2099\ntags: [flash]\n---\nBody\n");
        b.insert("papers/2099_A/2099_A.lite.md", "<!-- page 1 -->\nfirst mylar\n<!-- page 2 -->\nsecond\n");
        b.insert("papers/2098_B/card.md", "no frontmatter");
        b.insert("tags.toml", "[tags]\nflash = \"UHDR\"\n");
        b
    }

    #[test]
    fn answers_the_read_routes() {
        let b = base();
        let lib = b.papers();
        assert_eq!((lib.papers.len(), lib.errors.len()), (1, 1));
        assert!(matches!(b.paper("2099_A"), Some(PaperAnswer::Paper(d)) if d.pages == [1, 2]));
        match b.paper("2098_B") {
            Some(PaperAnswer::Unreadable(e)) => assert!(e.error.starts_with("cannot read the card: "), "{}", e.error),
            _ => panic!("expected the 422 answer"),
        }
        assert!(b.paper("nope").is_none() && b.paper("..").is_none());
        assert_eq!(b.page("2099_A", false, 2).map(|p| p.text), Some("second".to_string()));
        assert!(b.page("2099_A", true, 1).is_none() && b.page("2099_A", false, 9).is_none());
        assert_eq!(b.text("2099_A", false).map(|t| t.file), Some("2099_A.lite.md".to_string()));
        assert_eq!(b.tags().tags.len(), 1);
        assert!(b.issues().issues.is_empty() && b.issue("nope").is_none());
    }

    #[test]
    fn search_limits_and_reindexes_after_an_insert() {
        let mut b = base();
        assert_eq!(b.search("mylar", None).total, 1);
        assert_eq!(b.search("mylar", Some(0)).hits.len(), 0);
        b.insert("notes/n.md", "more mylar here");
        assert_eq!(b.search("mylar", Some(100_000)).total, 2);
    }

    #[test]
    fn paths_match_case_sensitively() {
        let b = base();
        assert!(b.paper("2099_a").is_none());
    }

    #[test]
    fn a_paper_answer_serialises_untagged() {
        let e = PaperAnswer::Unreadable(ApiError { error: "x".into() });
        // tsify's `json` feature hands JS what serde_json writes
        assert_eq!(serde_json::to_string(&e).unwrap(), r#"{"error":"x"}"#);
        assert!(PaperAnswer::DECL.contains("Detail | ApiError"), "{}", PaperAnswer::DECL);
    }
}
