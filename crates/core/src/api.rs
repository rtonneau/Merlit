//! The composite answers of the read routes: a JSON object wrapping the DTOs of the other modules.
//! The server builds each one with the struct below instead of `json!`, so the generated
//! TypeScript type (feature `ts`) and the bytes sent come from the same declaration.
//!
//! Field order is part of the contract: the Dashboard answered these with `serde_json::json!`,
//! whose maps sort their keys, so the fields are declared in alphabetical order and the golden
//! JSON stays byte-identical.

use serde::Serialize;

use crate::authors::AuthorInfo;
use crate::issues::{Context, Issue};
use crate::tags::TagInfo;

/// `GET /api/tags`.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
pub struct TagList {
    pub tags: Vec<TagInfo>,
}

/// `GET /api/authors`.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
pub struct AuthorList {
    pub authors: Vec<AuthorInfo>,
}

/// `GET /api/issues/<id>`: the issue and the passage of its paper that it cites.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
pub struct IssueDetail {
    pub context: Context,
    pub issue: Issue,
}

/// `GET /api/papers/<folder>/page`: the text of one page.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
pub struct PageText {
    pub page: u32,
    pub si: bool,
    pub text: String,
}

/// `GET /api/papers/<folder>/text`: a whole `.lite.md` (or `.si.lite.md`).
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
pub struct FullText {
    pub file: String,
    pub si: bool,
    pub text: String,
}

/// The body of every refused or failed request: `{error}`.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
pub struct ApiError {
    pub error: String,
}
