//! The Listed references, server side: `references.bib` of the Data root (ADR 0024), read and changed
//! through `merlit_cli::references`, which holds the OS file lock, the version check and the atomic
//! write, and the core's model (`merlit_core::references`: the types and the details each needs, the
//! keys, the match with the papers).
//!
//! A change carries the `version` of the list the view read. When the file changed since, it is refused
//! with 409 and the answer holds the current list, so the view shows it and keeps the user's input. A
//! work that a paper or another Listed reference has (the same DOI) is not added: 422 and the answer
//! says which; the same title and year is refused too until the caller sends `accept_likely`. A BibTeX or
//! RIS file is read and shown first ([`import_preview`]), then the entries the user confirmed are added in
//! one write ([`import`]), all or none. Crossref
//! is only asked to look up a work; whatever it answers, nothing is saved before an explicit add.
//! Agents cannot change Listed references in this version (the agent gate, link.rs).
//!
//! Field values are BibTeX text as `references.bib` holds them, without the outer braces.

use std::collections::HashSet;

use axum::{
    body::Bytes,
    extract::{rejection::BytesRejection, Path as UrlPath, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use merlit_cli::references::{self as disk, Doc, LookupError, Refused};
use merlit_core::references::{self as model, import as files, Found, Known, Reference};
use serde::Deserialize;

use crate::dto::{
    self, ReferenceCandidate, ReferenceCandidates, ReferenceDuplicate, ReferenceField, ReferenceImport,
    ReferenceImportEntry, ReferenceList, ReferenceLookup, ReferenceMatch, ReferenceSaved, ReferenceStale,
    ReferenceTwin, ReferenceUnreadable, ReferenceView, ReferencesImported,
};
use crate::{error, link, locked, AppState};

/// Most candidates one title search gives.
const ROWS_MAX: u32 = 10;
const ROWS_DEFAULT: u32 = 5;
/// Largest file to import: some thousand entries with their abstracts.
pub const IMPORT_FILE_MAX: usize = 5 * 1024 * 1024;
/// Largest body of the confirmed entries: the JSON of a file of short entries is longer than the file.
pub const IMPORT_BODY_MAX: usize = 4 * IMPORT_FILE_MAX;

/// The folder of the paper that has the DOI of this reference: it took the reference over.
fn taken_by(cards: &[merlit_core::index::Card], r: &Reference) -> Option<String> {
    let doi = r.doi()?;
    let k = model::known_papers(cards).into_iter().find(|k| k.doi.as_deref() == Some(doi.as_str()))?;
    cards.iter().find(|c| c.key() == k.key).map(|c| c.folder.clone())
}

fn view(r: &Reference, paper: Option<String>) -> ReferenceView {
    ReferenceView {
        paper,
        key: r.key.clone(),
        kind: r.kind.clone(),
        fields: r
            .fields
            .iter()
            .map(|(n, v)| ReferenceField { name: n.clone(), value: merlit_core::bib::strip_delimiters(v).to_string() })
            .collect(),
        missing: r.missing().into_iter().map(str::to_string).collect(),
    }
}

fn list_of(doc: &Doc, cards: &[merlit_core::index::Card]) -> ReferenceList {
    ReferenceList {
        version: doc.version.clone(),
        references: doc.refs.list().iter().map(|r| view(r, taken_by(cards, r))).collect(),
    }
}

fn unusable_why(why: Vec<String>) -> String {
    format!("{} cannot be used ({}); fix the file by hand", model::FILE, why.join("; "))
}

fn unusable(why: Vec<String>) -> Response {
    error(StatusCode::UNPROCESSABLE_ENTITY, unusable_why(why))
}

/// Why a change was not made, apart from the file: the status and the answer.
enum No {
    Plain(StatusCode, String),
    Duplicate(ReferenceMatch, String),
}

impl No {
    fn refused(why: impl Into<String>) -> No {
        No::Plain(StatusCode::UNPROCESSABLE_ENTITY, why.into())
    }
}

fn refusal(r: Refused<No>, cards: &[merlit_core::index::Card]) -> Response {
    match r {
        Refused::Stale(now) => dto::status(
            StatusCode::CONFLICT,
            &ReferenceStale {
                error: format!(
                    "{} changed since it was read: its current content is given, nothing was saved",
                    model::FILE
                ),
                current: list_of(&now, cards),
            },
        ),
        Refused::Unreadable(why) => unusable(why),
        Refused::Failed(why) => error(StatusCode::INTERNAL_SERVER_ERROR, why),
        Refused::Change(No::Plain(status, why)) => error(status, why),
        Refused::Change(No::Duplicate(duplicate, why)) => {
            dto::status(StatusCode::UNPROCESSABLE_ENTITY, &ReferenceDuplicate { error: why, duplicate })
        }
    }
}

/// `GET /api/references`: the Listed references and the version of the list.
pub async fn list(State(st): State<AppState>) -> Response {
    match tokio::task::spawn_blocking(move || disk::read(&st.root).map(|doc| (doc, disk::cards(&st.root)))).await {
        Ok(Ok((doc, cards))) => dto::sorted(&list_of(&doc, &cards)).into_response(),
        Ok(Err(why)) => unusable(why),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

impl From<disk::Duplicate> for ReferenceMatch {
    fn from(d: disk::Duplicate) -> ReferenceMatch {
        ReferenceMatch { key: d.key, paper: d.paper, same_doi: d.same_doi }
    }
}

#[derive(Deserialize)]
pub struct DoiParams {
    doi: String,
}

/// `GET /api/references/lookup?doi=`: the details Crossref has of a DOI, as a reference with the key it
/// would get, and the work of the base that it already is. Saves nothing. 404: not on Crossref; 502:
/// Crossref cannot be reached.
pub async fn lookup(State(st): State<AppState>, Query(p): Query<DoiParams>) -> Response {
    let res = tokio::task::spawn_blocking(move || {
        let ctx = crate::crossref_context(&st);
        let mut found = disk::lookup(&ctx, &p.doi)?;
        let cards = disk::cards(&st.root);
        let refs = disk::read(&st.root).map(|d| d.refs).unwrap_or_default();
        found.key = found.suggest_key(|k| disk::used_by_card(&cards, k) || refs.get(k).is_some()).unwrap_or_default();
        let duplicate = disk::duplicate_of(&cards, &refs, &found).map(Into::into);
        Ok(ReferenceLookup { reference: view(&found, None), duplicate })
    })
    .await;
    match res {
        Ok(Ok(found)) => dto::sorted(&found).into_response(),
        Ok(Err(e)) => lookup_failed(e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

fn lookup_failed(e: LookupError) -> Response {
    match e {
        LookupError::NotFound(why) => error(StatusCode::NOT_FOUND, why),
        LookupError::Unreachable(why) => error(StatusCode::BAD_GATEWAY, why),
    }
}

#[derive(Deserialize)]
pub struct SearchParams {
    q: String,
    rows: Option<u32>,
}

/// `GET /api/references/search?q=&rows=`: the works Crossref finds for a title or an author. Saves
/// nothing. 502: Crossref cannot be reached.
pub async fn search(State(st): State<AppState>, Query(p): Query<SearchParams>) -> Response {
    if p.q.trim().is_empty() {
        return error(StatusCode::BAD_REQUEST, "give a title or an author to search for");
    }
    let rows = p.rows.unwrap_or(ROWS_DEFAULT).clamp(1, ROWS_MAX);
    let res = tokio::task::spawn_blocking(move || disk::search(&crate::crossref_context(&st), p.q.trim(), rows)).await;
    match res {
        Ok(Ok(found)) => {
            let candidates = found
                .into_iter()
                .map(|c| ReferenceCandidate {
                    doi: c.doi,
                    title: c.title,
                    year: c.year,
                    first_author: c.first_author,
                    container: c.container,
                })
                .collect();
            dto::sorted(&ReferenceCandidates { candidates }).into_response()
        }
        Ok(Err(e)) => lookup_failed(e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldBody {
    name: String,
    value: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveBody {
    /// The version of the list the caller read.
    version: String,
    /// The BibTeX type, one of those of a type of the form.
    kind: String,
    fields: Vec<FieldBody>,
    /// Add only: the key, else the one the first author and the year give.
    key: Option<String>,
    /// Add only: save also a work with the title and year of one already listed.
    #[serde(default)]
    accept_likely: bool,
}

fn fields_of(body: &[FieldBody]) -> Result<Vec<(String, String)>, No> {
    disk::fields_of(body.iter().map(|f| (f.name.as_str(), f.value.as_str()))).map_err(No::refused)
}

fn reference_of(key: &str, body: &SaveBody) -> Result<Reference, No> {
    Ok(Reference { key: key.to_string(), kind: body.kind.trim().to_lowercase(), fields: fields_of(&body.fields)? })
}

fn shown(r: &Reference) -> String {
    format!("{} ({})", r.key, r.field("title").unwrap_or_default())
}

/// `POST /api/references`: add a Listed reference. 201 with its key and the new list.
pub async fn add(State(st): State<AppState>, Json(body): Json<SaveBody>) -> Response {
    locked(st, move |st| {
        let cards = disk::cards(&st.root);
        let added = disk::update(&st.root, Some(&body.version), |refs| {
            let mut r = reference_of(body.key.as_deref().unwrap_or_default().trim(), &body)?;
            if model::type_of(&r.kind).is_none() {
                return Err(No::refused(format!(
                    "'{}' is none of the types of a reference: {}",
                    r.kind,
                    model::TYPES.map(|t| t.name).join(", ")
                )));
            }
            let missing = r.missing();
            if !missing.is_empty() {
                return Err(No::refused(format!(
                    "details missing for the type {}: {}",
                    model::type_of(&r.kind).map_or("", |t| t.name),
                    missing.join(", ")
                )));
            }
            if let Some((found, why)) = disk::refused_duplicate(&cards, refs, &r, body.accept_likely) {
                return Err(No::Duplicate(found.into(), why));
            }
            if r.key.is_empty() {
                r.key = r
                    .suggest_key(|k| disk::used_by_card(&cards, k) || refs.get(k).is_some())
                    .ok_or_else(|| No::refused("no free key: give one"))?;
            } else if !disk::valid_key(&r.key) {
                return Err(No::refused(format!("'{}' is no key: use letters, digits and _ - : . +", r.key)));
            } else if disk::used_by_card(&cards, &r.key) {
                return Err(No::refused(format!("the key '{}' is the key of a paper", r.key)));
            }
            refs.add(r.clone()).map_err(No::refused)?;
            Ok(r)
        });
        match added {
            Ok((r, doc)) => link::noted(
                (
                    StatusCode::CREATED,
                    dto::sorted(&ReferenceSaved { key: r.key.clone(), list: list_of(&doc, &disk::cards(&st.root)) }),
                )
                    .into_response(),
                shown(&r),
            ),
            Err(r) => refusal(r, &disk::cards(&st.root)),
        }
    })
    .await
}

/// `PUT /api/references/{key}`: replace the type and the fields of a Listed reference; its key stays.
/// The details of its type are not demanded: the notice of what is missing says it.
pub async fn edit(State(st): State<AppState>, UrlPath(key): UrlPath<String>, Json(body): Json<SaveBody>) -> Response {
    if body.key.as_deref().is_some_and(|k| k != key) {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "the key of a reference does not change");
    }
    locked(st, move |st| {
        let changed = disk::update(&st.root, Some(&body.version), |refs| {
            let old = refs
                .get(&key)
                .ok_or_else(|| No::Plain(StatusCode::NOT_FOUND, format!("no Listed reference has the key '{key}'")))?
                .kind
                .clone();
            let new = reference_of(&key, &body)?;
            if new.kind != old && model::type_of(&new.kind).is_none() {
                return Err(No::refused(format!(
                    "'{}' is none of the types of a reference: {}",
                    new.kind,
                    model::TYPES.map(|t| t.name).join(", ")
                )));
            }
            refs.replace(new.clone()).map_err(No::refused)?;
            Ok(new)
        });
        match changed {
            Ok((r, doc)) => link::noted(
                (
                    StatusCode::OK,
                    dto::sorted(&ReferenceSaved { key: r.key.clone(), list: list_of(&doc, &disk::cards(&st.root)) }),
                )
                    .into_response(),
                shown(&r),
            ),
            Err(r) => refusal(r, &disk::cards(&st.root)),
        }
    })
    .await
}

/// `POST /api/references/import/preview`, the body is a BibTeX or RIS file: its entries, each with the work
/// of the base or the earlier entry of the file that it already is, and those that cannot be read. Saves
/// nothing. 422: the file as a whole cannot be used; 413: it is too large.
pub async fn import_preview(State(st): State<AppState>, body: Result<Bytes, BytesRejection>) -> Response {
    let body = match body {
        Ok(b) => b,
        Err(e) if e.status() == StatusCode::PAYLOAD_TOO_LARGE => {
            return error(
                e.status(),
                format!("the file is larger than {} MB: export it in parts", IMPORT_FILE_MAX / (1024 * 1024)),
            );
        }
        Err(e) => return error(e.status(), e.body_text()),
    };
    let res = tokio::task::spawn_blocking(move || {
        let file = files::read(&body)?;
        let refs = disk::read(&st.root).map_err(unusable_why)?.refs;
        let cards = disk::cards(&st.root);
        let known = disk::known_works(&cards, &refs);
        // the works of the file so far, the line of each as its key
        let mut earlier: Vec<Known> = Vec::new();
        let mut entries = Vec::new();
        for (line, r) in file.entries {
            let twin = |found: Found| {
                let (same_doi, k) = match found {
                    Found::Doi(k) => (true, k),
                    Found::Likely(k) => (false, k),
                };
                ReferenceTwin { line: k.key.parse().unwrap_or_default(), same_doi }
            };
            // the same DOI, in the base or in the file, says more than a title
            let (duplicate, twin) = match (disk::find(&known, &r), disk::find(&earlier, &r)) {
                (Some(Found::Likely(_)) | None, Some(same @ Found::Doi(_))) => (None, Some(twin(same))),
                (Some(found), _) => (Some(disk::Duplicate::of(&cards, found).into()), None),
                (None, found) => (None, found.map(twin)),
            };
            earlier.push(Known { key: line.to_string(), ..model::known_of(&r) });
            entries.push(ReferenceImportEntry { duplicate, line, reference: view(&r, None), twin });
        }
        let unreadable = file.unreadable.into_iter().map(|(line, error)| ReferenceUnreadable { error, line }).collect();
        Ok::<_, String>(ReferenceImport {
            entries,
            format: file.format.into(),
            unreadable,
            windows_1252: file.windows_1252,
        })
    })
    .await;
    match res {
        Ok(Ok(found)) => dto::sorted(&found).into_response(),
        Ok(Err(why)) => error(StatusCode::UNPROCESSABLE_ENTITY, why),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportEntry {
    kind: String,
    fields: Vec<FieldBody>,
    /// Save also a work with the title and year of one already listed: the user saw it and ticked it.
    #[serde(default)]
    accept_likely: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportBody {
    /// The version of the list the caller read.
    version: String,
    /// The entries of the preview the user confirmed.
    entries: Vec<ImportEntry>,
}

/// `POST /api/references/import`: add the confirmed entries of a preview, each with the key of its first
/// author and year, in one write: when one is refused, none is added. The details of a type are not
/// demanded, as for an edit: the list says what is missing. 201 with the keys and the new list.
pub async fn import(State(st): State<AppState>, Json(body): Json<ImportBody>) -> Response {
    if body.entries.is_empty() {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "no entry to import was given");
    }
    locked(st, move |st| {
        let cards = disk::cards(&st.root);
        let mut used: HashSet<String> = cards.iter().map(|c| c.key()).collect();
        let added = disk::update(&st.root, Some(&body.version), |refs| {
            let mut known = disk::known_works(&cards, refs);
            used.extend(refs.list().iter().map(|r| r.key.clone()));
            let mut keys = Vec::new();
            for e in &body.entries {
                let mut r = Reference { key: String::new(), kind: e.kind.clone(), fields: fields_of(&e.fields)? };
                let title = r.field("title").unwrap_or_default().to_string();
                if title.is_empty() || model::type_of(&r.kind).is_none() {
                    return Err(No::refused(format!(
                        "nothing was imported: an entry has no title or an unknown type ('{}')",
                        r.kind
                    )));
                }
                if let Some(found) = disk::find(&known, &r).map(|f| disk::Duplicate::of(&cards, f)) {
                    if found.same_doi || !e.accept_likely {
                        let what = if found.same_doi { "DOI" } else { "title and year" };
                        let why = format!(
                            "nothing was imported: '{title}' has the {what} of {}",
                            found.paper.as_ref().unwrap_or(&found.key)
                        );
                        return Err(No::Duplicate(found.into(), why));
                    }
                }
                r.key = r.free_key(|k| used.contains(k));
                used.insert(r.key.clone());
                keys.push(r.key.clone());
                known.push(model::known_of(&r));
                refs.add(r).map_err(No::refused)?;
            }
            Ok(keys)
        });
        match added {
            Ok((keys, doc)) => {
                let note =
                    format!("{} added: {}", keys.len(), keys.iter().take(10).cloned().collect::<Vec<_>>().join(", "));
                link::noted(
                    (StatusCode::CREATED, dto::sorted(&ReferencesImported { keys, list: list_of(&doc, &cards) }))
                        .into_response(),
                    note,
                )
            }
            Err(r) => refusal(r, &cards),
        }
    })
    .await
}

#[derive(Deserialize)]
pub struct VersionParams {
    version: String,
}

/// `DELETE /api/references/{key}?version=`: remove a Listed reference (the view asked first; documents
/// that cite it keep their own copy).
pub async fn remove(
    State(st): State<AppState>,
    UrlPath(key): UrlPath<String>,
    Query(p): Query<VersionParams>,
) -> Response {
    locked(st, move |st| {
        let removed = disk::update(&st.root, Some(&p.version), |refs| {
            refs.remove(&key).map_err(|why| No::Plain(StatusCode::NOT_FOUND, why))
        });
        match removed {
            Ok((r, doc)) => link::noted(
                (
                    StatusCode::OK,
                    dto::sorted(&ReferenceSaved { key: r.key.clone(), list: list_of(&doc, &disk::cards(&st.root)) }),
                )
                    .into_response(),
                shown(&r),
            ),
            Err(r) => refusal(r, &disk::cards(&st.root)),
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::tests::{base, get_, json_, send, snapshot};
    use axum::Router;
    use serde_json::{json, Value};
    use std::fs;
    use std::path::Path;

    fn bed(name: &str) -> (std::path::PathBuf, Router) {
        let root = base(&format!("references-{name}"));
        (root.clone(), crate::app(root))
    }

    async fn ask(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        send(app, json_(method, uri, body, false)).await
    }

    async fn version(app: &Router) -> String {
        let (st, v) = send(app, get_("/api/references")).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        v["version"].as_str().unwrap().to_string()
    }

    fn fields(pairs: &[(&str, &str)]) -> Value {
        Value::Array(pairs.iter().map(|(name, value)| json!({ "name": name, "value": value })).collect())
    }

    async fn add(app: &Router, version: &str, kind: &str, pairs: &[(&str, &str)]) -> (StatusCode, Value) {
        ask(app, "POST", "/api/references", Some(json!({ "version": version, "kind": kind, "fields": fields(pairs) })))
            .await
    }

    fn text(root: &Path) -> String {
        fs::read_to_string(root.join("references.bib")).unwrap_or_default()
    }

    async fn log_of(app: &Router) -> Vec<Value> {
        send(app, get_("/api/log")).await.1["entries"].as_array().unwrap().clone()
    }

    // scenario: reference-list/Added by DOI
    #[tokio::test]
    async fn a_doi_is_looked_up_shown_and_saved_on_confirmation() {
        let (root, app) = bed("doi");
        let (st, found) =
            send(&app, get_("/api/references/lookup?doi=https%3A%2F%2Fdoi.org%2F10.1234%2Flisted.2020")).await;
        assert_eq!(st, StatusCode::OK, "{found}");
        // the lookup shows and saves nothing; the given names are kept in full
        assert!(!root.join("references.bib").exists());
        let r = &found["reference"];
        assert_eq!((r["key"].as_str(), r["kind"].as_str()), (Some("Listed_2020"), Some("article")));
        assert_eq!(r["missing"], json!([]));
        assert!(
            r["fields"].as_array().unwrap().contains(&json!({ "name": "author", "value": "Listed, Jane Quinn" })),
            "{r}"
        );
        assert_eq!(found["duplicate"], Value::Null);
        // confirmed: the fields as shown are saved
        let shown: Vec<(String, String)> = r["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| (f["name"].as_str().unwrap().into(), f["value"].as_str().unwrap().into()))
            .collect();
        let pairs: Vec<(&str, &str)> = shown.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect();
        let (st, saved) = add(&app, &version(&app).await, "article", &pairs).await;
        assert_eq!(st, StatusCode::CREATED, "{saved}");
        assert_eq!(saved["key"], "Listed_2020");
        assert_eq!(saved["list"]["references"][0]["key"], "Listed_2020");
        assert_eq!(saved["list"]["version"], version(&app).await);
        assert!(
            text(&root).contains("@article{Listed_2020,") && text(&root).contains("author = {Listed, Jane Quinn}"),
            "{}",
            text(&root)
        );
        assert!(!root.join(".references.bib.tmp").exists());
        // it is a Listed reference now: the same DOI is shown as such and is not added again
        let (_, again) = send(&app, get_("/api/references/lookup?doi=10.1234/listed.2020")).await;
        assert_eq!(again["duplicate"]["key"], "Listed_2020");
        let (st, no) = add(&app, &version(&app).await, "article", &pairs).await;
        assert_eq!(
            (st, no["duplicate"]["same_doi"].as_bool(), no["duplicate"]["paper"].clone()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(true), Value::Null),
            "{no}"
        );
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: reference-list/Found by title
    #[tokio::test]
    async fn a_search_lists_candidates_and_the_chosen_one_is_saved() {
        let (root, app) = bed("title");
        let (st, found) = send(&app, get_("/api/references/search?q=a+listed+work&rows=3")).await;
        assert_eq!(st, StatusCode::OK, "{found}");
        // the work without a DOI cannot be listed from here
        assert_eq!(
            found["candidates"],
            json!([{ "container": "J. Listed", "doi": "10.1234/listed.2020", "first_author": "Listed", "title": "A listed work", "year": "2020" }])
        );
        assert_eq!(send(&app, get_("/api/references/search?q=%20")).await.0, StatusCode::BAD_REQUEST);
        let (_, one) = send(&app, get_("/api/references/lookup?doi=10.1234/listed.2020")).await;
        assert_eq!(one["reference"]["fields"][0], json!({ "name": "title", "value": "A listed work" }));
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: reference-list/Typed by hand
    #[tokio::test]
    async fn a_work_typed_by_hand_is_saved_once_its_details_are_given() {
        let (root, app) = bed("hand");
        let v = version(&app).await;
        let (st, no) = add(&app, &v, "book", &[("title", "A book"), ("author", "Doe, Jane"), ("year", "1999")]).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(no["error"], "details missing for the type book: publisher");
        assert!(!root.join("references.bib").exists());
        let all = [
            ("title", "A  book"),
            ("author", "Doe, Jane and Roe, R."),
            ("year", "1999"),
            ("publisher", "P"),
            ("note", ""),
        ];
        let (st, saved) = add(&app, &v, "BOOK", &all).await;
        assert_eq!(st, StatusCode::CREATED, "{saved}");
        assert_eq!(saved["key"], "Doe_1999");
        // the type and the fields are saved as given, white space collapsed, the empty field left out
        let r = &saved["list"]["references"][0];
        assert_eq!(
            (r["kind"].as_str(), r["fields"][0].clone()),
            (Some("book"), json!({ "name": "title", "value": "A book" }))
        );
        assert_eq!(r["fields"].as_array().unwrap().len(), 4);
        // a key a paper has is not given, and a text that would break the file is refused
        let v = version(&app).await;
        let (st, no) = ask(&app, "POST", "/api/references", Some(json!({ "version": v, "kind": "misc", "key": "T_2099", "fields": fields(&[("title", "T"), ("url", "u"), ("year", "2000")]) }))).await;
        assert_eq!(
            (st, no["error"].as_str().unwrap().contains("key of a paper")),
            (StatusCode::UNPROCESSABLE_ENTITY, true),
            "{no}"
        );
        let (st, _) = add(&app, &v, "misc", &[("title", "T {x"), ("url", "u"), ("year", "2000")]).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        let (st, _) = add(&app, &v, "misc", &[("title", "T"), ("url", "u")]).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        // the key of a paper is passed over for the suggested one
        let (st, saved) =
            add(&app, &v, "misc", &[("title", "Web"), ("author", "T"), ("url", "u"), ("year", "2099")]).await;
        assert_eq!((st, saved["key"].as_str()), (StatusCode::CREATED, Some("T_2099a")), "{saved}");
        assert_eq!(text(&root).matches('@').count(), 2);
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: reference-list/Crossref cannot be reached
    #[tokio::test]
    async fn when_crossref_cannot_be_reached_nothing_is_saved_and_typing_by_hand_works() {
        let (root, app) = bed("down");
        let before = snapshot(&root);
        let (st, no) = send(&app, get_("/api/references/lookup?doi=10.9999/down")).await;
        assert_eq!(st, StatusCode::BAD_GATEWAY);
        assert!(no["error"].as_str().unwrap().contains("unreachable"), "{no}");
        let (st, no) = send(&app, get_("/api/references/lookup?doi=10.9999/unknown")).await;
        assert_eq!(
            (st, no["error"].as_str().unwrap().contains("not on Crossref")),
            (StatusCode::NOT_FOUND, true),
            "{no}"
        );
        assert_eq!(snapshot(&root), before);
        let (st, _) = add(
            &app,
            &version(&app).await,
            "article",
            &[("title", "T"), ("author", "Doe, J."), ("journal", "J"), ("year", "2001")],
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        // the failure is in the Log as an error, with its reason
        assert!(log_of(&app)
            .await
            .iter()
            .any(|e| e["kind"] == "error" && e["reason"].as_str().is_some_and(|r| r.contains("502"))));
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: reference-list/Paper already in the base
    #[tokio::test]
    async fn a_work_of_the_base_is_not_listed_and_the_paper_is_named() {
        let (root, app) = bed("paper");
        let v = version(&app).await;
        let (st, no) = add(
            &app,
            &v,
            "article",
            &[
                ("title", "Other"),
                ("author", "Doe, J."),
                ("journal", "J"),
                ("year", "2001"),
                ("doi", "https://doi.org/10.0000/T_2099"),
            ],
        )
        .await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{no}");
        assert_eq!(no["duplicate"], json!({ "key": "T_2099", "paper": "2099_T_p", "same_doi": true }));
        // the same title and year only warns: it is added when the user insists
        let same = [("title", "A paper"), ("author", "Doe, J."), ("journal", "J"), ("year", "2099")];
        let (st, no) = add(&app, &v, "article", &same).await;
        assert_eq!((st, no["duplicate"]["same_doi"].clone()), (StatusCode::UNPROCESSABLE_ENTITY, json!(false)), "{no}");
        assert!(!root.join("references.bib").exists());
        let body = json!({ "version": v, "kind": "article", "fields": fields(&same), "accept_likely": true });
        assert_eq!(ask(&app, "POST", "/api/references", Some(body)).await.0, StatusCode::CREATED);
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: reference-list/Ingested paper takes over
    #[tokio::test]
    async fn a_listed_reference_whose_doi_a_paper_has_names_the_paper() {
        let (root, app) = bed("takeover");
        let entry = "@article{Doe_2001,\n  author = {Doe, J.},\n  title = {One},\n  journal = {J},\n  year = {2001},\n  doi = {10.0000/T_2099},\n}\n@article{Roe_2002,\n  author = {Roe, R.},\n  title = {Two},\n  journal = {J},\n  year = {2002},\n}\n";
        fs::write(root.join("references.bib"), entry).unwrap();
        let (st, list) = ask(&app, "GET", "/api/references", None).await;
        assert_eq!(st, StatusCode::OK, "{list}");
        assert_eq!(
            (list["references"][0]["paper"].clone(), list["references"][1]["paper"].clone()),
            (json!("2099_T_p"), Value::Null),
            "{list}"
        );
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: reference-list/Change made elsewhere is not overwritten
    #[tokio::test]
    async fn a_save_from_an_older_version_is_refused_and_the_new_content_returned() {
        let (root, app) = bed("stale");
        let first = [("title", "One"), ("author", "Doe, J."), ("journal", "J"), ("year", "2001")];
        let (_, saved) = add(&app, &version(&app).await, "article", &first).await;
        let read = version(&app).await;
        // the user types a comment, with an e-mail address, in the file
        let by_hand = format!("% mail me@example.org\n{}", text(&root));
        fs::write(root.join("references.bib"), &by_hand).unwrap();
        let (st, no) =
            add(&app, &read, "article", &[("title", "Two"), ("author", "Roe, R."), ("journal", "J"), ("year", "2002")])
                .await;
        assert_eq!(st, StatusCode::CONFLICT, "{no}");
        assert_eq!(text(&root), by_hand, "nothing was saved");
        assert_ne!(no["current"]["version"], read.as_str());
        assert_eq!(no["current"]["references"][0]["key"], saved["key"]);
        // the edit and the removal are refused the same way
        let edit = json!({ "version": read, "kind": "article", "fields": fields(&first) });
        assert_eq!(
            ask(&app, "PUT", &format!("/api/references/{}", saved["key"].as_str().unwrap()), Some(edit)).await.0,
            StatusCode::CONFLICT
        );
        assert_eq!(
            ask(&app, "DELETE", &format!("/api/references/Doe_2001?version={read}"), None).await.0,
            StatusCode::CONFLICT
        );
        // from the version it returned the save goes through, and the user's comment is still there
        let current = no["current"]["version"].as_str().unwrap();
        let (st, _) = add(
            &app,
            current,
            "article",
            &[("title", "Two"), ("author", "Roe, R."), ("journal", "J"), ("year", "2002")],
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        assert!(
            text(&root).starts_with("% mail me@example.org\n") && text(&root).contains("Roe_2002"),
            "{}",
            text(&root)
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn an_edit_and_a_removal_touch_only_their_entry() {
        let (root, app) = bed("edit");
        let hand = "% mine, a@b.org\n@misc{x_1, title = {X}, note = {kept as typed}}\n\n% about y\n@misc{y_2, title={Y}, url={u}, year={2000}}\n";
        fs::write(root.join("references.bib"), hand).unwrap();
        let v = version(&app).await;
        let edit = json!({ "version": v, "kind": "misc", "fields": fields(&[("title", "Y2"), ("url", "u"), ("year", "2000")]) });
        let (st, saved) = ask(&app, "PUT", "/api/references/y_2", Some(edit.clone())).await;
        assert_eq!(st, StatusCode::OK, "{saved}");
        let now = text(&root);
        assert!(now.starts_with("% mine, a@b.org\n@misc{x_1, title = {X}, note = {kept as typed}}\n\n% about y\n@misc{y_2,\n  title = {Y2}"), "{now}");
        // no such reference; a key that changes
        assert_eq!(
            ask(
                &app,
                "PUT",
                "/api/references/none",
                Some(json!({ "version": saved["list"]["version"], "kind": "misc", "fields": [] }))
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );
        let (st, _) = ask(
            &app,
            "PUT",
            "/api/references/y_2",
            Some(json!({ "version": saved["list"]["version"], "kind": "misc", "key": "z", "fields": [] })),
        )
        .await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        let v = saved["list"]["version"].as_str().unwrap();
        let (st, gone) = ask(&app, "DELETE", &format!("/api/references/x_1?version={v}"), None).await;
        assert_eq!(st, StatusCode::OK, "{gone}");
        let now = text(&root);
        assert!(now.contains("% mine, a@b.org") && now.contains("% about y") && !now.contains("x_1"), "{now}");
        assert_eq!(gone["list"]["references"].as_array().unwrap().len(), 1);
        assert_eq!(
            ask(
                &app,
                "DELETE",
                &format!("/api/references/x_1?version={}", gone["list"]["version"].as_str().unwrap()),
                None
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );
        // a file that cannot be read is neither shown nor written
        fs::write(root.join("references.bib"), "@misc{k, title={x}").unwrap();
        assert_eq!(send(&app, get_("/api/references")).await.0, StatusCode::UNPROCESSABLE_ENTITY);
        let (st, _) = add(&app, "", "misc", &[("title", "T"), ("url", "u"), ("year", "2000")]).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(text(&root), "@misc{k, title={x}");
        let _ = fs::remove_dir_all(&root);
    }

    async fn preview(app: &Router, file: impl Into<axum::body::Body>) -> (StatusCode, Value) {
        send(app, axum::http::Request::post("/api/references/import/preview").body(file.into()).unwrap()).await
    }

    /// The entry of a preview as the view sends it back.
    fn confirmed(entry: &Value, accept_likely: bool) -> Value {
        json!({ "kind": entry["reference"]["kind"], "fields": entry["reference"]["fields"], "accept_likely": accept_likely })
    }

    // scenario: reference-list/Imported from a file
    #[tokio::test]
    async fn a_file_is_shown_first_and_only_the_confirmed_entries_are_saved() {
        let (root, app) = bed("import");
        let listed = [
            ("title", "Listed work"),
            ("author", "Doe, J."),
            ("journal", "J"),
            ("year", "2001"),
            ("doi", "10.1/listed"),
        ];
        add(&app, &version(&app).await, "article", &listed).await;
        let before = snapshot(&root);
        let file = "@article{a, title={New {DNA} one}, author={M{\\\"u}ller, J. and Roe, R.}, year=2001, pages={1--9}, doi={10.1/new}, file={C:/private.pdf}}
@article{b, title={Other}, doi={https://doi.org/10.1/LISTED}, year=2001}
@article{c, title={A paper}, author={Doe, J.}, year=2099}
@article{d, title={Any}, doi={10.0000/T_2099}}
@article{e, title={New one again}, doi={10.1/NEW}}
@article{f, title={Open, year=2001}
@misc{g, title={New DNA one}, author={Müller, K.}, year=2001}
";
        let (st, seen) = preview(&app, file).await;
        assert_eq!(st, StatusCode::OK, "{seen}");
        assert_eq!((seen["format"].as_str(), seen["windows_1252"].as_bool()), (Some("BibTeX"), Some(false)));
        let e = seen["entries"].as_array().unwrap();
        let state: Vec<Value> = e.iter().map(|e| json!([e["line"], e["duplicate"], e["twin"]])).collect();
        assert_eq!(
            state,
            [
                json!([1, null, null]),
                json!([2, { "key": "Doe_2001", "paper": null, "same_doi": true }, null]),
                json!([3, { "key": "T_2099", "paper": "2099_T_p", "same_doi": false }, null]),
                json!([4, { "key": "T_2099", "paper": "2099_T_p", "same_doi": true }, null]),
                json!([5, null, { "line": 1, "same_doi": true }]),
                json!([7, null, { "line": 1, "same_doi": false }]),
            ]
        );
        assert_eq!(
            seen["unreadable"],
            json!([{ "error": "entry 'f': it is not closed: a brace is missing", "line": 6 }])
        );
        assert_eq!(snapshot(&root), before, "the preview saves nothing");
        // a refused entry: none is added
        let send_all = |v: String, entries: Value| json!({ "version": v, "entries": entries });
        for (one, why) in [
            (confirmed(&e[1], true), "DOI"),
            (confirmed(&e[4], true), "DOI"),
            (confirmed(&e[5], false), "title and year"),
        ] {
            let body = send_all(version(&app).await, json!([confirmed(&e[0], false), one]));
            let (st, no) = ask(&app, "POST", "/api/references/import", Some(body)).await;
            assert_eq!(
                (st, no["error"].as_str().unwrap().contains(why)),
                (StatusCode::UNPROCESSABLE_ENTITY, true),
                "{no}"
            );
        }
        let (st, _) = ask(&app, "POST", "/api/references/import", Some(send_all(version(&app).await, json!([])))).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        let (st, _) =
            ask(&app, "POST", "/api/references/import", Some(send_all("old".into(), json!([confirmed(&e[0], false)]))))
                .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(snapshot(&root), before);
        // the new one, and the one the user ticked although it looks like it
        let body = send_all(version(&app).await, json!([confirmed(&e[0], false), confirmed(&e[5], true)]));
        let (st, saved) = ask(&app, "POST", "/api/references/import", Some(body)).await;
        assert_eq!(st, StatusCode::CREATED, "{saved}");
        assert_eq!(
            (saved["keys"].clone(), saved["list"]["references"].as_array().unwrap().len()),
            (json!(["Muller_2001", "Muller_2001a"]), 3)
        );
        assert_eq!(saved["list"]["version"], version(&app).await);
        let now = text(&root);
        assert!(
            now.contains("  title = {New {DNA} one},\n  author = {Müller, J. and Roe, R.},")
                && now.contains("pages = {1-9}")
                && !now.contains("private"),
            "{now}"
        );
        let log = log_of(&app).await;
        assert_eq!(
            (log[0]["name"].as_str(), log[0]["outcome"].as_str()),
            (Some("Import Listed references"), Some("done"))
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn a_file_that_cannot_be_imported_is_refused_with_the_reason() {
        let (root, app) = bed("import-no");
        let (st, no) = preview(&app, "just text").await;
        assert_eq!(
            (st, no["error"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some("no BibTeX or RIS entry was found in the file"))
        );
        let (st, no) = preview(&app, vec![b' '; IMPORT_FILE_MAX + 1]).await;
        assert_eq!(
            (st, no["error"].as_str()),
            (StatusCode::PAYLOAD_TOO_LARGE, Some("the file is larger than 5 MB: export it in parts"))
        );
        let (st, v) = preview(&app, b"TY  - JOUR\nAU  - Lef\xe8vre, Z.\nTI  - T\nER  - \n".to_vec()).await;
        assert_eq!(
            (st, v["windows_1252"].as_bool(), v["format"].as_str()),
            (StatusCode::OK, Some(true), Some("RIS")),
            "{v}"
        );
        assert_eq!(v["entries"][0]["reference"]["fields"][1]["value"], "Lefèvre, Z.");
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: agent-link/Closed action is refused and listed
    #[tokio::test]
    async fn an_agent_cannot_look_up_or_change_listed_references() {
        let (root, app) = bed("agent");
        let before = snapshot(&root);
        let body = json!({ "version": version(&app).await, "kind": "misc", "fields": fields(&[("title", "T"), ("url", "u"), ("year", "2000")]) });
        for (method, uri, body) in [
            ("POST", "/api/references", Some(body.clone())),
            ("PUT", "/api/references/x", Some(body)),
            ("DELETE", "/api/references/x?version=", None),
            ("GET", "/api/references/lookup?doi=10.1234/listed.2020", None),
        ] {
            let (st, v) = send(&app, json_(method, uri, body, true)).await;
            assert_eq!(
                (st, v["error"].as_str()),
                (StatusCode::FORBIDDEN, Some(link::REFERENCES_REASON)),
                "{method} {uri}"
            );
        }
        assert_eq!(snapshot(&root), before);
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Action is logged with its result
    #[tokio::test]
    async fn each_write_is_in_the_log() {
        let (root, app) = bed("log");
        let pairs = [("title", "One"), ("author", "Doe, J."), ("journal", "J"), ("year", "2001")];
        let (_, saved) = add(&app, &version(&app).await, "article", &pairs).await;
        let v = saved["list"]["version"].as_str().unwrap().to_string();
        let edit = json!({ "version": v, "kind": "article", "fields": fields(&[("title", "Uno"), ("author", "Doe, J."), ("journal", "J"), ("year", "2001")]) });
        let (_, edited) = ask(&app, "PUT", "/api/references/Doe_2001", Some(edit)).await;
        let v = edited["list"]["version"].as_str().unwrap();
        ask(&app, "DELETE", &format!("/api/references/Doe_2001?version={v}"), None).await;
        // a refused one is listed too
        add(&app, "old", "article", &pairs).await;
        let all = log_of(&app).await;
        let seen: Vec<(&str, &str)> =
            all.iter().map(|e| (e["name"].as_str().unwrap(), e["outcome"].as_str().unwrap())).collect();
        assert_eq!(
            seen,
            [
                ("Add Listed reference", "refused"),
                ("Remove Listed reference Doe_2001", "done"),
                ("Edit Listed reference Doe_2001", "done"),
                ("Add Listed reference", "done")
            ]
        );
        assert!(all[3]["reason"].as_str().unwrap().contains("Doe_2001") && all[3]["source"] == "user", "{}", all[3]);
        let _ = fs::remove_dir_all(&root);
    }
}
