//! The DTOs of the server's own answers, and the one entry point that writes the TypeScript the
//! views read: `web/src/generated/api.d.ts`.
//!
//! The Core crate (`crates/core`) holds the DTOs of the read side (papers, issues, tags, authors,
//! search, and the composites in `api.rs`); the structs of the write side (`authors::AuthorsWritten`,
//! `tasks::Task`, `settings::Settings`, ...) stay in their modules. What is here is every answer
//! the handlers used to assemble with `json!`: they build one of these structs instead, so the
//! generated type and the bytes sent come from the same declaration.
//!
//! Each struct derives `tsify::Tsify` in the test build only (`cfg_attr(test, ...)`): the
//! shipped binary carries none of the TypeScript machinery. [`declarations`] lists every exported
//! type; `GENERATE_API_TYPES=1 cargo test -p merlit-dashboard generated_api_types` rewrites
//! the file, and the same test fails when the committed file differs from a fresh generation.

use std::collections::BTreeMap;

use axum::Json;
use serde::Serialize;
use serde_json::Value;

use crate::authors::MergePreview;
use crate::settings::Settings;
use crate::tasks::{Generated, LockHolder, LogTail, Task, TaskError};
use merlit_core::collections::Filters;
use merlit_core::issues::Issue;

/// An answer as the Dashboard has always written it: through a `serde_json::Value`, whose maps sort
/// their keys. The handlers that built their answer with `json!` sorted every nested object too, so
/// the wire bytes stay identical when the answer becomes a typed struct.
pub fn sorted<T: Serialize>(answer: &T) -> Json<Value> {
    Json(serde_json::to_value(answer).expect("a DTO serialises to JSON"))
}

// ---- Confirm previews: what the panel shows of a request, one struct per action ----
// `confirm.rs` builds each through `to_value`, so a preview stays the sorted `Value` that
// `json!` made (the request's `differences` compare it, and the answer carries it).

/// The issue a Ruling or Mark done request shows.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct IssuePreview {
    pub body: String,
    pub decision: Option<String>,
    pub id: String,
    pub paper: String,
    pub severity: String,
    pub status: String,
    pub title: String,
}

/// A PDF of an Ingest preview.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct IngestPdf {
    pub bytes: u64,
    /// `paper` or `si`.
    pub kind: String,
    pub pdf: String,
    /// The paper folder of a supplement.
    pub target: Option<String>,
}

/// Preview of `ingest`.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct IngestPreview {
    pub budget: f64,
    pub budget_total: f64,
    pub pdfs: Vec<IngestPdf>,
}

/// Preview of `batch`.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct BatchPreview {
    pub date: String,
    pub ocr_cap: u32,
    pub ocr_pages: u64,
    pub ocr_pages_total: u64,
    pub tasks: Vec<crate::tasks::BatchTask>,
}

/// Preview of `ruling`.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct RulingPreview {
    pub draft: String,
    pub issue: IssuePreview,
}

/// Preview of `done`.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct DonePreview {
    pub issue: IssuePreview,
}

/// Preview of `tag_rename`.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct TagRenamePreview {
    pub cards: Vec<merlit_core::tags::CardRef>,
    pub name: String,
    pub tag: String,
}

/// Preview of `tag_remove`.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct TagRemovePreview {
    pub cards: Vec<merlit_core::tags::CardRef>,
    pub tag: String,
}

/// Preview of `author_rename`; `merge` is set when the new name exists.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct AuthorRenamePreview {
    pub author: String,
    pub cards: Vec<merlit_core::tags::CardRef>,
    pub merge: Option<MergePreview>,
    pub name: String,
}

/// A Collection that a `collection_remove` request deletes.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct CollectionGone {
    pub name: String,
    /// How many papers were added to it by hand; null for a Smart collection.
    pub papers: Option<usize>,
    /// The name of the Collection it is in; null at the top level.
    pub parent: Option<String>,
}

/// Preview of `collection_remove`.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct CollectionRemovePreview {
    /// The one asked for, then everything inside it, each one before what it contains.
    pub collections: Vec<CollectionGone>,
}

/// An answer with a status of its own, sorted as [`sorted`].
pub fn status<T: Serialize>(status: axum::http::StatusCode, answer: &T) -> axum::response::Response {
    use axum::response::IntoResponse;
    (status, sorted(answer)).into_response()
}

/// The `Value` of a preview, as `json!` made it (keys sorted).
pub fn to_value<T: Serialize>(preview: &T) -> Value {
    serde_json::to_value(preview).expect("a DTO serialises to JSON")
}

/// `GET /api/health`.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct Health {
    pub root: String,
    pub status: String,
}

/// What a Collection holds: papers added by hand, or saved filters.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
#[serde(rename_all = "lowercase")]
pub enum CollectionKind {
    Picked,
    Smart,
}

/// A Collection; papers are given by their folder.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct CollectionView {
    /// The saved filters of a Smart collection.
    pub filters: Option<Filters>,
    pub id: String,
    pub kind: CollectionKind,
    pub name: String,
    /// The papers the user added to it, also one that left the base; none for a Smart collection.
    pub own: Vec<String>,
    /// The papers it shows: its own and those of the Collections inside it, or those that match.
    pub papers: Vec<String>,
    /// The id of the Collection it is in; null at the top level.
    pub parent: Option<String>,
    /// Its filters name a tag that is no longer in the tag list.
    pub tag_missing: bool,
}

/// `GET /api/collections`: the Collections, those with the same parent in the user's order, and the
/// paper folders of the fixed entries of the Side bar.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct CollectionList {
    /// All papers.
    pub all: Vec<String>,
    pub collections: Vec<CollectionView>,
    /// Recently added, newest first.
    pub recent: Vec<String>,
    /// Not in a collection.
    pub uncollected: Vec<String>,
}

/// The answer to an edit of a Collection: the one it was about.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct CollectionSaved {
    pub id: String,
}

/// One field of a Listed reference: its name (lower case) and its BibTeX text without the outer braces.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct ReferenceField {
    pub name: String,
    pub value: String,
}

/// A Listed reference (`references.bib`).
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct ReferenceView {
    /// Its fields in file order.
    pub fields: Vec<ReferenceField>,
    pub key: String,
    /// The BibTeX type, lower case.
    pub kind: String,
    /// The details its type needs and it lacks.
    pub missing: Vec<String>,
    /// The folder of the paper that has its DOI (it took the reference over); null when none.
    pub paper: Option<String>,
}

/// `GET /api/references`: the Listed references in file order, and the version of the file that a
/// change must send back.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct ReferenceList {
    pub references: Vec<ReferenceView>,
    pub version: String,
}

/// The work of the base that a reference is: a paper (its folder) or a Listed reference.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct ReferenceMatch {
    pub key: String,
    /// The folder of the paper; null for a Listed reference.
    pub paper: Option<String>,
    /// The same DOI; else the same title and year.
    pub same_doi: bool,
}

/// `GET /api/references/lookup`: what Crossref has of a DOI, with the key it would get.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct ReferenceLookup {
    /// The work of the base it already is, if any.
    pub duplicate: Option<ReferenceMatch>,
    pub reference: ReferenceView,
}

/// A work Crossref found for a search.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct ReferenceCandidate {
    pub container: Option<String>,
    pub doi: String,
    pub first_author: Option<String>,
    pub title: Option<String>,
    pub year: Option<String>,
}

/// `GET /api/references/search`.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct ReferenceCandidates {
    pub candidates: Vec<ReferenceCandidate>,
}

/// The answer to an add, an edit or a removal: the reference it was about, and the list now.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct ReferenceSaved {
    pub key: String,
    pub list: ReferenceList,
}

/// 409: the file changed since the version sent; nothing was saved.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct ReferenceStale {
    /// The list as it is now.
    pub current: ReferenceList,
    pub error: String,
}

/// 422: the work is already in the base.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct ReferenceDuplicate {
    pub duplicate: ReferenceMatch,
    pub error: String,
}

/// An entry of a file to import that an earlier entry of the same file already is.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct ReferenceTwin {
    /// The line of the earlier entry.
    pub line: usize,
    /// The same DOI; else the same title and year.
    pub same_doi: bool,
}

/// An entry of a BibTeX or RIS file that can be read. It is new when it has neither `duplicate` nor `twin`.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct ReferenceImportEntry {
    /// The work of the base it already is, if any.
    pub duplicate: Option<ReferenceMatch>,
    pub line: usize,
    /// Its key is empty: the import gives one.
    pub reference: ReferenceView,
    pub twin: Option<ReferenceTwin>,
}

/// An entry that cannot be read.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct ReferenceUnreadable {
    pub error: String,
    pub line: usize,
}

/// `POST /api/references/import/preview`: what a BibTeX or RIS file holds, in file order.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct ReferenceImport {
    pub entries: Vec<ReferenceImportEntry>,
    /// `BibTeX` or `RIS`.
    pub format: String,
    pub unreadable: Vec<ReferenceUnreadable>,
    /// The file was not UTF-8 and was read as Windows-1252.
    pub windows_1252: bool,
}

/// The answer to an import: the keys of the references it added, and the list now.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct ReferencesImported {
    pub keys: Vec<String>,
    pub list: ReferenceList,
}

/// A PDF of an upload that was refused, or saved but not recorded.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct UploadError {
    pub error: String,
    pub name: String,
}

/// `POST /api/ingest/upload`: each file is saved or refused on its own.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct UploadAnswer {
    pub errors: Vec<UploadError>,
    /// The saved files, relative to the repository root.
    pub saved: Vec<String>,
}

/// `POST /api/ingest/remove`: the Loose PDF sent to the Recycle Bin.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct PdfRemoved {
    pub removed: String,
}

/// `POST /api/papers/<folder>/open`: the PDF handed to a viewer.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct PdfOpened {
    pub label: String,
    /// The PDF's file name.
    pub opened: Option<String>,
    pub viewer: String,
}

/// How far a Figure (or one panel of it) has come: tagged, ready to import (its Figure in the
/// Working project has a Calibration and points), digitised (a block is stored), verified.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
#[serde(rename_all = "lowercase")]
pub enum FigureStatus {
    Tagged,
    Ready,
    Digitised,
    Verified,
}

/// A Digitisation of a Figure's panel, as the Figures tab shows it.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct DigitisationView {
    pub by: String,
    pub date: String,
    /// The WPD export, under `digitised/`.
    pub export: String,
    pub method: String,
    pub note: Option<String>,
    /// The Overlay image, under `digitised/`.
    pub overlay: String,
    pub records: Vec<String>,
    pub tool: String,
    /// The day a human verified it.
    pub verified: Option<String>,
    /// `quantity (unit)` of the x axis.
    pub x: String,
    pub y: String,
}

/// One panel of a Figure (the whole Figure when it has no panels).
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct FigurePart {
    pub digitisation: Option<DigitisationView>,
    pub panel: Option<String>,
    /// The Working project has a Calibration and points for it: Import is possible.
    pub ready: bool,
    pub status: FigureStatus,
}

/// A tagged OCR image of a paper.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct FigureView {
    /// The image file under `assets/`.
    pub id: String,
    pub hint: String,
    pub kind: String,
    pub name: String,
    pub page: i64,
    pub parts: Vec<FigurePart>,
    /// `main` or `si`: the text `page` belongs to.
    pub source: String,
}

/// `GET /api/papers/<folder>/figures`: the Figure list of a paper. Not screened when `screened`
/// is None (a list with figures but no date is shown all the same).
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct FiguresView {
    pub figures: Vec<FigureView>,
    pub screened: Option<String>,
}

/// The answer of the Figures tab's buttons: what was done, as the command says it.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct FigureDone {
    pub message: String,
}

/// `POST /api/papers/<folder>/reveal`: the paper folder shown in the file manager.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct FolderOpened {
    pub opened: String,
}

/// An entry of the "Open with" menu.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct ViewerChoice {
    pub available: bool,
    pub id: String,
    pub label: String,
}

/// `GET /api/viewers`.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct ViewerList {
    pub last: String,
    pub viewers: Vec<ViewerChoice>,
}

/// `GET /api/tasks`.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct TaskListing {
    pub errors: Vec<TaskError>,
    /// Who holds the Data root lock, null when it is free.
    pub lock: Option<LockHolder>,
    pub selection: Vec<String>,
    pub tasks: Vec<Task>,
}

/// `PUT /api/tasks/selection`: the Selection as saved.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct SelectionSaved {
    pub selection: Vec<String>,
}

/// `POST /api/issues/<id>/task` and `POST /api/tasks/from-issues`.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct GeneratedTasks {
    pub results: Vec<Generated>,
}

/// `GET /api/tasks/log`: the newest batch log, or `null` when no batch was started from here.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct BatchLog {
    pub log: Option<LogTail>,
}

/// `POST /api/tasks/review/accept` and `/reject`: what `merlit tasks accept|reject` prints.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct ReviewSettled {
    pub message: String,
}

/// `POST /api/issues/<id>/ruling` and `/done`: the issue as written.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct IssueWritten {
    pub issue: Issue,
}

/// `GET /api/settings` and `PUT /api/settings`; a refused save (422) adds `error`.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct SettingsView {
    /// The User config file (`merlit settings set-data` writes it).
    pub config_file: String,
    /// `data_root` of the User config; None when it names none.
    pub config_data_root: Option<String>,
    /// The Data root this server runs on (`--data` or `MERLIT_DATA` may override the config).
    pub data_root: String,
    pub default_pdfcraft: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub file: String,
    pub machine: String,
    /// Field name -> why its value is unusable.
    pub problems: BTreeMap<String, String>,
    pub settings: Settings,
}

/// `GET` and `PUT /api/settings/word`: the Word pane on this account (`merlit word status`).
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct WordPaneView {
    /// False on another system than Windows: there is nothing to turn on.
    pub available: bool,
    /// It is being turned on or off; the rest is then not looked at.
    pub busy: bool,
    /// The user turned it on, be every part in place or not.
    pub turned_on: bool,
    /// Every part is in place.
    pub complete: bool,
    /// The certificate is trusted and not close to its end.
    pub certificate: bool,
    pub registered: bool,
    pub sign_in: bool,
    pub running: bool,
    /// The certificate is close to its end, or past it: turning on again renews it.
    pub ends_soon: bool,
    /// The last day of the certificate (YYYY-MM-DD).
    pub expires: Option<String>,
    pub notes: Vec<String>,
}

/// A refused card or author write (400 or 422): one problem per field.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct FieldProblems {
    pub error: String,
    /// Field name -> what is wrong with it.
    pub problems: BTreeMap<String, String>,
}

/// The 409 of a rename onto an existing author: the merge it would be.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct MergeRefused {
    pub error: String,
    pub merge: MergePreview,
}

#[cfg(test)]
mod typegen {
    use std::path::PathBuf;

    use tsify::Tsify;

    /// The generated file, relative to the crate (`dashboard/`).
    const FILE: &str = "web/src/generated/api.d.ts";

    const HEADER: &str = "// Generated by `cargo test -p merlit-dashboard generated_api_types` (dashboard/src/dto.rs).
// Do not edit: regenerate with `GENERATE_API_TYPES=1 cargo test -p merlit-dashboard generated_api_types`.
// The only Rust/TypeScript boundary of the Dashboard: the DTOs of `/api` (crates/core and src/dto.rs).
";

    /// Every exported type, in the order of the file: the Core crate's, then the server's.
    fn declarations() -> Vec<&'static str> {
        use merlit_core::{api, authors, citations, collections, document_citation, issues, papers, search, tags};
        vec![
            // read side (crates/core)
            <papers::Paper as Tsify>::DECL,
            <papers::CardError as Tsify>::DECL,
            <papers::Library as Tsify>::DECL,
            <papers::Detail as Tsify>::DECL,
            <citations::Cite as Tsify>::DECL,
            <citations::CitedBy as Tsify>::DECL,
            <citations::Citations as Tsify>::DECL,
            <search::Kind as Tsify>::DECL,
            <search::Hit as Tsify>::DECL,
            <search::SearchResult as Tsify>::DECL,
            <issues::Issue as Tsify>::DECL,
            <issues::IssueTask as Tsify>::DECL,
            <issues::IssueError as Tsify>::DECL,
            <issues::IssueList as Tsify>::DECL,
            <issues::Context as Tsify>::DECL,
            <tags::CardRef as Tsify>::DECL,
            <tags::TagInfo as Tsify>::DECL,
            <collections::Filters as Tsify>::DECL,
            <authors::PaperRef as Tsify>::DECL,
            <authors::AuthorInfo as Tsify>::DECL,
            <api::TagList as Tsify>::DECL,
            <api::AuthorList as Tsify>::DECL,
            <api::IssueDetail as Tsify>::DECL,
            <api::PageText as Tsify>::DECL,
            <api::FullText as Tsify>::DECL,
            <api::ApiError as Tsify>::DECL,
            // what the Word pane keeps in a document
            <document_citation::DocumentField as Tsify>::DECL,
            <document_citation::DocumentCitation as Tsify>::DECL,
            <document_citation::Look as Tsify>::DECL,
            <document_citation::DocumentWork as Tsify>::DECL,
            <document_citation::WorkDetails as Tsify>::DECL,
            // semantic search (crates/semantic)
            <merlit_semantic::Source as Tsify>::DECL,
            <merlit_semantic::PassageHit as Tsify>::DECL,
            <merlit_semantic::PaperHit as Tsify>::DECL,
            <merlit_semantic::SemanticResult as Tsify>::DECL,
            <merlit_semantic::RelatedHit as Tsify>::DECL,
            <merlit_semantic::RelatedResult as Tsify>::DECL,
            // write side and the rest (this crate)
            <crate::authors::MergeField as Tsify>::DECL,
            <crate::authors::MergePreview as Tsify>::DECL,
            <crate::authors::AuthorsWritten as Tsify>::DECL,
            <crate::tags::TagsWritten as Tsify>::DECL,
            <crate::cardmeta::CardMeta as Tsify>::DECL,
            <crate::cardmeta::CardSaved as Tsify>::DECL,
            <crate::tasks::Task as Tsify>::DECL,
            <crate::tasks::TaskError as Tsify>::DECL,
            <crate::tasks::Generated as Tsify>::DECL,
            <crate::tasks::BatchStarted as Tsify>::DECL,
            <crate::tasks::LogTail as Tsify>::DECL,
            <crate::tasks::ReviewFile as Tsify>::DECL,
            <crate::tasks::ReviewTask as Tsify>::DECL,
            <crate::tasks::ReviewBatch as Tsify>::DECL,
            <crate::tasks::BatchReview as Tsify>::DECL,
            <crate::tasks::ReviewDiff as Tsify>::DECL,
            <crate::ingest::IngestStarted as Tsify>::DECL,
            <crate::settings::Viewer as Tsify>::DECL,
            <crate::settings::Settings as Tsify>::DECL,
            <super::IssuePreview as Tsify>::DECL,
            <super::IngestPdf as Tsify>::DECL,
            <super::IngestPreview as Tsify>::DECL,
            <crate::tasks::BatchTask as Tsify>::DECL,
            <super::BatchPreview as Tsify>::DECL,
            <super::RulingPreview as Tsify>::DECL,
            <super::DonePreview as Tsify>::DECL,
            <super::TagRenamePreview as Tsify>::DECL,
            <super::TagRemovePreview as Tsify>::DECL,
            <super::AuthorRenamePreview as Tsify>::DECL,
            <super::CollectionGone as Tsify>::DECL,
            <super::CollectionRemovePreview as Tsify>::DECL,
            <crate::link::Outcome as Tsify>::DECL,
            <crate::link::Activity as Tsify>::DECL,
            <crate::link::Change as Tsify>::DECL,
            <crate::link::ConfirmState as Tsify>::DECL,
            <crate::link::Confirm as Tsify>::DECL,
            <crate::link::ConfirmSummary as Tsify>::DECL,
            <crate::link::TabInfo as Tsify>::DECL,
            <crate::link::Status as Tsify>::DECL,
            <crate::maintenance::RunState as Tsify>::DECL,
            <crate::maintenance::CheckError as Tsify>::DECL,
            <crate::maintenance::BuiltFile as Tsify>::DECL,
            <crate::maintenance::CommandResult as Tsify>::DECL,
            <crate::maintenance::CommandStatus as Tsify>::DECL,
            <crate::maintenance::MaintenanceState as Tsify>::DECL,
            <crate::log::LogKind as Tsify>::DECL,
            <crate::log::LogSource as Tsify>::DECL,
            <crate::log::LogOutcome as Tsify>::DECL,
            <crate::log::LogEntry as Tsify>::DECL,
            <crate::log::LogView as Tsify>::DECL,
            <crate::log::LogPageKind as Tsify>::DECL,
            <crate::log::LogPageEntry as Tsify>::DECL,
            <crate::log::LogPageBody as Tsify>::DECL,
            <super::Health as Tsify>::DECL,
            <super::CollectionKind as Tsify>::DECL,
            <super::CollectionView as Tsify>::DECL,
            <super::CollectionList as Tsify>::DECL,
            <super::CollectionSaved as Tsify>::DECL,
            <super::ReferenceField as Tsify>::DECL,
            <super::ReferenceView as Tsify>::DECL,
            <super::ReferenceList as Tsify>::DECL,
            <super::ReferenceMatch as Tsify>::DECL,
            <super::ReferenceLookup as Tsify>::DECL,
            <super::ReferenceCandidate as Tsify>::DECL,
            <super::ReferenceCandidates as Tsify>::DECL,
            <super::ReferenceSaved as Tsify>::DECL,
            <super::ReferenceStale as Tsify>::DECL,
            <super::ReferenceDuplicate as Tsify>::DECL,
            <super::ReferenceTwin as Tsify>::DECL,
            <super::ReferenceImportEntry as Tsify>::DECL,
            <super::ReferenceUnreadable as Tsify>::DECL,
            <super::ReferenceImport as Tsify>::DECL,
            <super::ReferencesImported as Tsify>::DECL,
            <super::UploadError as Tsify>::DECL,
            <super::UploadAnswer as Tsify>::DECL,
            <super::PdfRemoved as Tsify>::DECL,
            <super::PdfOpened as Tsify>::DECL,
            <super::FolderOpened as Tsify>::DECL,
            <super::FigureStatus as Tsify>::DECL,
            <super::DigitisationView as Tsify>::DECL,
            <super::FigurePart as Tsify>::DECL,
            <super::FigureView as Tsify>::DECL,
            <super::FiguresView as Tsify>::DECL,
            <super::FigureDone as Tsify>::DECL,
            <super::ViewerChoice as Tsify>::DECL,
            <super::ViewerList as Tsify>::DECL,
            <crate::tasks::LockHolder as Tsify>::DECL,
            <super::TaskListing as Tsify>::DECL,
            <super::SelectionSaved as Tsify>::DECL,
            <super::GeneratedTasks as Tsify>::DECL,
            <super::BatchLog as Tsify>::DECL,
            <super::ReviewSettled as Tsify>::DECL,
            <super::IssueWritten as Tsify>::DECL,
            <super::SettingsView as Tsify>::DECL,
            <super::WordPaneView as Tsify>::DECL,
            <super::FieldProblems as Tsify>::DECL,
            <super::MergeRefused as Tsify>::DECL,
        ]
    }

    /// The text of the generated file: LF line ends on every machine (`.gitattributes` says `eol=lf`).
    fn generated() -> String {
        let mut out = String::from(HEADER);
        for decl in declarations() {
            out.push('\n');
            out.push_str(&decl.replace("\r\n", "\n"));
            out.push('\n');
        }
        out
    }

    #[test]
    fn generated_api_types_are_current() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(FILE);
        let fresh = generated();
        if std::env::var("GENERATE_API_TYPES").is_ok_and(|v| !v.is_empty() && v != "0") {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &fresh).unwrap();
            return;
        }
        let committed = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("{}: {e}; run with GENERATE_API_TYPES=1", path.display()))
            .replace("\r\n", "\n");
        assert!(
            committed == fresh,
            "{FILE} is stale: regenerate it with `GENERATE_API_TYPES=1 cargo test -p merlit-dashboard generated_api_types` and commit it"
        );
    }

    /// The pane compares the version of a document's data with this literal type.
    #[test]
    fn the_version_of_a_document_citation_is_the_one_in_rust() {
        let decl = <merlit_core::document_citation::DocumentCitation as Tsify>::DECL;
        assert!(decl.contains(&format!("version: {};", merlit_core::document_citation::VERSION)), "{decl}");
    }

    /// Two types with one name would be one declaration in the file (and a TypeScript error).
    #[test]
    fn every_type_is_declared_once() {
        let mut names = Vec::new();
        for decl in declarations() {
            for line in decl.lines() {
                for kind in ["export interface ", "export type "] {
                    if let Some(rest) = line.strip_prefix(kind) {
                        names.push(
                            rest.split(|c: char| !c.is_alphanumeric())
                                .next()
                                .unwrap_or("")
                                .to_string(),
                        );
                    }
                }
            }
        }
        let all = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), all, "a type name is declared twice: {names:?}");
        assert!(names.iter().all(|n| !n.is_empty()));
    }
}

/// A preview built from its struct is the very `Value` (so the very bytes) the old `json!`
/// made: the request's `differences` and the answer both carry it.
#[cfg(test)]
mod preview_bytes {
    use super::*;
    use crate::authors::{MergeField, MergePreview};
    use merlit_core::tags::CardRef;
    use serde_json::json;

    fn card() -> CardRef {
        CardRef {
            key: "A_2024".into(),
            folder: "2024_A_x".into(),
        }
    }

    fn issue() -> IssuePreview {
        IssuePreview {
            body: "b".into(),
            decision: None,
            id: "0001".into(),
            paper: "A_2024".into(),
            severity: "minor".into(),
            status: "open".into(),
            title: "t".into(),
        }
    }

    fn old_issue() -> Value {
        json!({
            "id": "0001", "title": "t", "status": "open", "paper": "A_2024",
            "severity": "minor", "body": "b", "decision": null,
        })
    }

    #[test]
    fn merge_preview_is_byte_identical_to_json() {
        let merge = MergePreview {
            from: "Doe J.".into(),
            into: "Doe John".into(),
            can_merge: true,
            conflicts: vec![],
            fields: vec![MergeField {
                field: "orcid".into(),
                from: "".into(),
                into: "x".into(),
                result: "x".into(),
            }],
            cards: vec![card()],
        };
        let old = json!({
            "author": "Doe J.",
            "name": "Doe John",
            "merge": {
                "from": "Doe J.", "into": "Doe John", "can_merge": true, "conflicts": [],
                "fields": [{ "field": "orcid", "from": "", "into": "x", "result": "x" }],
                "cards": [{ "key": "A_2024", "folder": "2024_A_x" }],
            },
            "cards": [{ "key": "A_2024", "folder": "2024_A_x" }],
        });
        let new = to_value(&AuthorRenamePreview {
            author: "Doe J.".into(),
            cards: vec![card()],
            merge: Some(merge),
            name: "Doe John".into(),
        });
        assert_eq!(
            serde_json::to_string(&new).unwrap(),
            serde_json::to_string(&old).unwrap()
        );
        let plain = to_value(&AuthorRenamePreview {
            author: "a".into(),
            cards: vec![],
            merge: None,
            name: "b".into(),
        });
        let old = json!({ "author": "a", "name": "b", "merge": null, "cards": [] });
        assert_eq!(
            serde_json::to_string(&plain).unwrap(),
            serde_json::to_string(&old).unwrap()
        );
    }

    #[test]
    fn ruling_and_done_previews_are_byte_identical_to_json() {
        let new = to_value(&RulingPreview {
            draft: "d".into(),
            issue: issue(),
        });
        let old = json!({ "issue": old_issue(), "draft": "d" });
        assert_eq!(
            serde_json::to_string(&new).unwrap(),
            serde_json::to_string(&old).unwrap()
        );
        let new = to_value(&DonePreview { issue: issue() });
        let old = json!({ "issue": old_issue() });
        assert_eq!(
            serde_json::to_string(&new).unwrap(),
            serde_json::to_string(&old).unwrap()
        );
    }

    #[test]
    fn the_other_previews_are_byte_identical_to_json() {
        let same = |new: Value, old: Value| {
            assert_eq!(
                serde_json::to_string(&new).unwrap(),
                serde_json::to_string(&old).unwrap()
            )
        };
        same(
            to_value(&TagRenamePreview {
                cards: vec![card()],
                name: "n".into(),
                tag: "t".into(),
            }),
            json!({ "tag": "t", "name": "n", "cards": [{ "key": "A_2024", "folder": "2024_A_x" }] }),
        );
        same(
            to_value(&TagRemovePreview {
                cards: vec![],
                tag: "t".into(),
            }),
            json!({ "tag": "t", "cards": [] }),
        );
        same(
            to_value(&IngestPreview {
                budget: 0.5,
                budget_total: 1.0,
                pdfs: vec![IngestPdf {
                    bytes: 9,
                    kind: "si".into(),
                    pdf: "a.pdf".into(),
                    target: Some("f".into()),
                }],
            }),
            json!({
                "pdfs": [{ "pdf": "a.pdf", "kind": "si", "target": "f", "bytes": 9 }],
                "budget": 0.5, "budgetTotal": 1.0,
            }),
        );
    }
}
