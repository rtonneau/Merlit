//! The Listed references, server side: `references.bib` of the Data root (ADR 0024), read and changed
//! through `merlit_cli::references`, which holds the OS file lock, the version check and the atomic
//! write, and the core's model (`merlit_core::references`: the types and the details each needs, the
//! keys, the match with the papers).
//!
//! A change carries the `version` of the list the view read. When the file changed since, it is refused
//! with 409 and the answer holds the current list, so the view shows it and keeps the user's input. A
//! work that a paper or another Listed reference has (the same DOI) is not added: 422 and the answer
//! says which; the same title and year is refused too until the caller sends `accept_likely`. Crossref
//! is only asked to look up a work; whatever it answers, nothing is saved before an explicit add.
//! Agents cannot change Listed references in this version (the agent gate, link.rs).
//!
//! Field values are BibTeX text as `references.bib` holds them, without the outer braces.

use axum::{
    extract::{Path as UrlPath, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use merlit_cli::references::{self as disk, Doc, LookupError, Refused};
use merlit_core::pytext::collapse_space;
use merlit_core::references::{self as model, Found, Known, Reference, References};
use serde::Deserialize;

use crate::dto::{
    self, ReferenceCandidate, ReferenceCandidates, ReferenceDuplicate, ReferenceField, ReferenceList, ReferenceLookup, ReferenceMatch,
    ReferenceSaved, ReferenceStale, ReferenceView,
};
use crate::{error, link, locked, AppState};

/// Most candidates one title search gives.
const ROWS_MAX: u32 = 10;
const ROWS_DEFAULT: u32 = 5;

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
        fields: r.fields.iter().map(|(n, v)| ReferenceField { name: n.clone(), value: merlit_core::bib::strip_delimiters(v).to_string() }).collect(),
        missing: r.missing().into_iter().map(str::to_string).collect(),
    }
}

fn list_of(doc: &Doc, cards: &[merlit_core::index::Card]) -> ReferenceList {
    ReferenceList { version: doc.version.clone(), references: doc.refs.list().iter().map(|r| view(r, taken_by(cards, r))).collect() }
}

fn unusable(why: Vec<String>) -> Response {
    error(StatusCode::UNPROCESSABLE_ENTITY, format!("{} cannot be used ({}); fix the file by hand", model::FILE, why.join("; ")))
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
                error: format!("{} changed since it was read: its current content is given, nothing was saved", model::FILE),
                current: list_of(&now, cards),
            },
        ),
        Refused::Unreadable(why) => unusable(why),
        Refused::Failed(why) => error(StatusCode::INTERNAL_SERVER_ERROR, why),
        Refused::Change(No::Plain(status, why)) => error(status, why),
        Refused::Change(No::Duplicate(duplicate, why)) => dto::status(StatusCode::UNPROCESSABLE_ENTITY, &ReferenceDuplicate { error: why, duplicate }),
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

/// The work of the papers and the Listed references that this one is, if any.
fn duplicate_of(cards: &[merlit_core::index::Card], refs: &References, r: &Reference) -> Option<(ReferenceMatch, bool)> {
    let mut known: Vec<Known> = model::known_papers(cards);
    known.extend(refs.known());
    let found = model::find(&known, r.doi().as_deref(), r.field("title").unwrap_or_default(), r.field("year"))?;
    let (same_doi, k) = match found {
        Found::Doi(k) => (true, k),
        Found::Likely(k) => (false, k),
    };
    let paper = k.paper.then(|| cards.iter().find(|c| c.key() == k.key).map(|c| c.folder.clone())).flatten();
    Some((ReferenceMatch { key: k.key.clone(), paper, same_doi }, same_doi))
}

fn used_by_card(cards: &[merlit_core::index::Card], key: &str) -> bool {
    cards.iter().any(|c| c.key() == key)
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
        found.key = found.suggest_key(|k| used_by_card(&cards, k) || refs.get(k).is_some()).unwrap_or_default();
        let duplicate = duplicate_of(&cards, &refs, &found).map(|(m, _)| m);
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
                .map(|c| ReferenceCandidate { doi: c.doi, title: c.title, year: c.year, first_author: c.first_author, container: c.container })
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

fn balanced(value: &str) -> bool {
    let mut depth = 0i64;
    let mut escaped = false;
    for c in value.chars() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return false;
        }
    }
    depth == 0
}

/// The fields a body gives as they are written in the file: white space collapsed, the empty ones left out.
fn fields_of(body: &[FieldBody]) -> Result<Vec<(String, String)>, No> {
    let mut out: Vec<(String, String)> = Vec::new();
    for f in body {
        let name = f.name.trim().to_lowercase();
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            return Err(No::refused(format!("'{}' is no field name", f.name)));
        }
        let value = collapse_space(f.value.trim());
        if value.is_empty() {
            continue;
        }
        if !balanced(&value) {
            return Err(No::refused(format!("the braces of '{name}' do not match")));
        }
        if out.iter().any(|(n, _)| *n == name) {
            return Err(No::refused(format!("the field '{name}' is given twice")));
        }
        out.push((name, format!("{{{value}}}")));
    }
    Ok(out)
}

fn reference_of(key: &str, body: &SaveBody) -> Result<Reference, No> {
    Ok(Reference { key: key.to_string(), kind: body.kind.trim().to_lowercase(), fields: fields_of(&body.fields)? })
}

fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || "_-:.+".contains(c))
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
                return Err(No::refused(format!("'{}' is none of the types of a reference: {}", r.kind, model::TYPES.map(|t| t.name).join(", "))));
            }
            let missing = r.missing();
            if !missing.is_empty() {
                return Err(No::refused(format!("details missing for the type {}: {}", model::type_of(&r.kind).map_or("", |t| t.name), missing.join(", "))));
            }
            if let Some((found, same_doi)) = duplicate_of(&cards, refs, &r) {
                let (what, owner) = match &found.paper {
                    Some(folder) => ("the paper", folder.clone()),
                    None => ("the Listed reference", found.key.clone()),
                };
                if same_doi {
                    return Err(No::Duplicate(found, format!("nothing was added: it has the DOI of {what} {owner}")));
                }
                if !body.accept_likely {
                    return Err(No::Duplicate(found, format!("it has the title and year of {what} {owner}: add it anyway to keep both")));
                }
            }
            if r.key.is_empty() {
                r.key = r.suggest_key(|k| used_by_card(&cards, k) || refs.get(k).is_some()).ok_or_else(|| No::refused("no free key: give one"))?;
            } else if !valid_key(&r.key) {
                return Err(No::refused(format!("'{}' is no key: use letters, digits and _ - : . +", r.key)));
            } else if used_by_card(&cards, &r.key) {
                return Err(No::refused(format!("the key '{}' is the key of a paper", r.key)));
            }
            refs.add(r.clone()).map_err(No::refused)?;
            Ok(r)
        });
        match added {
            Ok((r, doc)) => link::noted((StatusCode::CREATED, dto::sorted(&ReferenceSaved { key: r.key.clone(), list: list_of(&doc, &disk::cards(&st.root)) })).into_response(), shown(&r)),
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
            let old = refs.get(&key).ok_or_else(|| No::Plain(StatusCode::NOT_FOUND, format!("no Listed reference has the key '{key}'")))?.kind.clone();
            let new = reference_of(&key, &body)?;
            if new.kind != old && model::type_of(&new.kind).is_none() {
                return Err(No::refused(format!("'{}' is none of the types of a reference: {}", new.kind, model::TYPES.map(|t| t.name).join(", "))));
            }
            refs.replace(new.clone()).map_err(No::refused)?;
            Ok(new)
        });
        match changed {
            Ok((r, doc)) => link::noted((StatusCode::OK, dto::sorted(&ReferenceSaved { key: r.key.clone(), list: list_of(&doc, &disk::cards(&st.root)) })).into_response(), shown(&r)),
            Err(r) => refusal(r, &disk::cards(&st.root)),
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
pub async fn remove(State(st): State<AppState>, UrlPath(key): UrlPath<String>, Query(p): Query<VersionParams>) -> Response {
    locked(st, move |st| {
        let removed = disk::update(&st.root, Some(&p.version), |refs| {
            refs.remove(&key).map_err(|why| No::Plain(StatusCode::NOT_FOUND, why))
        });
        match removed {
            Ok((r, doc)) => link::noted((StatusCode::OK, dto::sorted(&ReferenceSaved { key: r.key.clone(), list: list_of(&doc, &disk::cards(&st.root)) })).into_response(), shown(&r)),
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
        ask(app, "POST", "/api/references", Some(json!({ "version": version, "kind": kind, "fields": fields(pairs) }))).await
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
        let (st, found) = send(&app, get_("/api/references/lookup?doi=https%3A%2F%2Fdoi.org%2F10.1234%2Flisted.2020")).await;
        assert_eq!(st, StatusCode::OK, "{found}");
        // the lookup shows and saves nothing; the given names are kept in full
        assert!(!root.join("references.bib").exists());
        let r = &found["reference"];
        assert_eq!((r["key"].as_str(), r["kind"].as_str()), (Some("Listed_2020"), Some("article")));
        assert_eq!(r["missing"], json!([]));
        assert!(r["fields"].as_array().unwrap().contains(&json!({ "name": "author", "value": "Listed, Jane Quinn" })), "{r}");
        assert_eq!(found["duplicate"], Value::Null);
        // confirmed: the fields as shown are saved
        let shown: Vec<(String, String)> = r["fields"].as_array().unwrap().iter().map(|f| (f["name"].as_str().unwrap().into(), f["value"].as_str().unwrap().into())).collect();
        let pairs: Vec<(&str, &str)> = shown.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect();
        let (st, saved) = add(&app, &version(&app).await, "article", &pairs).await;
        assert_eq!(st, StatusCode::CREATED, "{saved}");
        assert_eq!(saved["key"], "Listed_2020");
        assert_eq!(saved["list"]["references"][0]["key"], "Listed_2020");
        assert_eq!(saved["list"]["version"], version(&app).await);
        assert!(text(&root).contains("@article{Listed_2020,") && text(&root).contains("author = {Listed, Jane Quinn}"), "{}", text(&root));
        assert!(!root.join(".references.bib.tmp").exists());
        // it is a Listed reference now: the same DOI is shown as such and is not added again
        let (_, again) = send(&app, get_("/api/references/lookup?doi=10.1234/listed.2020")).await;
        assert_eq!(again["duplicate"]["key"], "Listed_2020");
        let (st, no) = add(&app, &version(&app).await, "article", &pairs).await;
        assert_eq!((st, no["duplicate"]["same_doi"].as_bool(), no["duplicate"]["paper"].clone()), (StatusCode::UNPROCESSABLE_ENTITY, Some(true), Value::Null), "{no}");
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: reference-list/Found by title
    #[tokio::test]
    async fn a_search_lists_candidates_and_the_chosen_one_is_saved() {
        let (root, app) = bed("title");
        let (st, found) = send(&app, get_("/api/references/search?q=a+listed+work&rows=3")).await;
        assert_eq!(st, StatusCode::OK, "{found}");
        // the work without a DOI cannot be listed from here
        assert_eq!(found["candidates"], json!([{ "container": "J. Listed", "doi": "10.1234/listed.2020", "first_author": "Listed", "title": "A listed work", "year": "2020" }]));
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
        let all = [("title", "A  book"), ("author", "Doe, Jane and Roe, R."), ("year", "1999"), ("publisher", "P"), ("note", "")];
        let (st, saved) = add(&app, &v, "BOOK", &all).await;
        assert_eq!(st, StatusCode::CREATED, "{saved}");
        assert_eq!(saved["key"], "Doe_1999");
        // the type and the fields are saved as given, white space collapsed, the empty field left out
        let r = &saved["list"]["references"][0];
        assert_eq!((r["kind"].as_str(), r["fields"][0].clone()), (Some("book"), json!({ "name": "title", "value": "A book" })));
        assert_eq!(r["fields"].as_array().unwrap().len(), 4);
        // a key a paper has is not given, and a text that would break the file is refused
        let v = version(&app).await;
        let (st, no) = ask(&app, "POST", "/api/references", Some(json!({ "version": v, "kind": "misc", "key": "T_2099", "fields": fields(&[("title", "T"), ("url", "u"), ("year", "2000")]) }))).await;
        assert_eq!((st, no["error"].as_str().unwrap().contains("key of a paper")), (StatusCode::UNPROCESSABLE_ENTITY, true), "{no}");
        let (st, _) = add(&app, &v, "misc", &[("title", "T {x"), ("url", "u"), ("year", "2000")]).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        let (st, _) = add(&app, &v, "misc", &[("title", "T"), ("url", "u")]).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        // the key of a paper is passed over for the suggested one
        let (st, saved) = add(&app, &v, "misc", &[("title", "Web"), ("author", "T"), ("url", "u"), ("year", "2099")]).await;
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
        assert_eq!((st, no["error"].as_str().unwrap().contains("not on Crossref")), (StatusCode::NOT_FOUND, true), "{no}");
        assert_eq!(snapshot(&root), before);
        let (st, _) = add(&app, &version(&app).await, "article", &[("title", "T"), ("author", "Doe, J."), ("journal", "J"), ("year", "2001")]).await;
        assert_eq!(st, StatusCode::CREATED);
        // the failure is in the Log as an error, with its reason
        assert!(log_of(&app).await.iter().any(|e| e["kind"] == "error" && e["reason"].as_str().is_some_and(|r| r.contains("502"))));
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: reference-list/Paper already in the base
    #[tokio::test]
    async fn a_work_of_the_base_is_not_listed_and_the_paper_is_named() {
        let (root, app) = bed("paper");
        let v = version(&app).await;
        let (st, no) = add(&app, &v, "article", &[("title", "Other"), ("author", "Doe, J."), ("journal", "J"), ("year", "2001"), ("doi", "https://doi.org/10.0000/T_2099")]).await;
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
        assert_eq!((list["references"][0]["paper"].clone(), list["references"][1]["paper"].clone()), (json!("2099_T_p"), Value::Null), "{list}");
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
        let (st, no) = add(&app, &read, "article", &[("title", "Two"), ("author", "Roe, R."), ("journal", "J"), ("year", "2002")]).await;
        assert_eq!(st, StatusCode::CONFLICT, "{no}");
        assert_eq!(text(&root), by_hand, "nothing was saved");
        assert_ne!(no["current"]["version"], read.as_str());
        assert_eq!(no["current"]["references"][0]["key"], saved["key"]);
        // the edit and the removal are refused the same way
        let edit = json!({ "version": read, "kind": "article", "fields": fields(&first) });
        assert_eq!(ask(&app, "PUT", &format!("/api/references/{}", saved["key"].as_str().unwrap()), Some(edit)).await.0, StatusCode::CONFLICT);
        assert_eq!(ask(&app, "DELETE", &format!("/api/references/Doe_2001?version={read}"), None).await.0, StatusCode::CONFLICT);
        // from the version it returned the save goes through, and the user's comment is still there
        let current = no["current"]["version"].as_str().unwrap();
        let (st, _) = add(&app, current, "article", &[("title", "Two"), ("author", "Roe, R."), ("journal", "J"), ("year", "2002")]).await;
        assert_eq!(st, StatusCode::CREATED);
        assert!(text(&root).starts_with("% mail me@example.org\n") && text(&root).contains("Roe_2002"), "{}", text(&root));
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
        assert_eq!(ask(&app, "PUT", "/api/references/none", Some(json!({ "version": saved["list"]["version"], "kind": "misc", "fields": [] }))).await.0, StatusCode::NOT_FOUND);
        let (st, _) = ask(&app, "PUT", "/api/references/y_2", Some(json!({ "version": saved["list"]["version"], "kind": "misc", "key": "z", "fields": [] }))).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        let v = saved["list"]["version"].as_str().unwrap();
        let (st, gone) = ask(&app, "DELETE", &format!("/api/references/x_1?version={v}"), None).await;
        assert_eq!(st, StatusCode::OK, "{gone}");
        let now = text(&root);
        assert!(now.contains("% mine, a@b.org") && now.contains("% about y") && !now.contains("x_1"), "{now}");
        assert_eq!(gone["list"]["references"].as_array().unwrap().len(), 1);
        assert_eq!(ask(&app, "DELETE", &format!("/api/references/x_1?version={}", gone["list"]["version"].as_str().unwrap()), None).await.0, StatusCode::NOT_FOUND);
        // a file that cannot be read is neither shown nor written
        fs::write(root.join("references.bib"), "@misc{k, title={x}").unwrap();
        assert_eq!(send(&app, get_("/api/references")).await.0, StatusCode::UNPROCESSABLE_ENTITY);
        let (st, _) = add(&app, "", "misc", &[("title", "T"), ("url", "u"), ("year", "2000")]).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(text(&root), "@misc{k, title={x}");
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
            assert_eq!((st, v["error"].as_str()), (StatusCode::FORBIDDEN, Some(link::REFERENCES_REASON)), "{method} {uri}");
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
        let seen: Vec<(&str, &str)> = all.iter().map(|e| (e["name"].as_str().unwrap(), e["outcome"].as_str().unwrap())).collect();
        assert_eq!(seen, [("Add Listed reference", "refused"), ("Remove Listed reference Doe_2001", "done"), ("Edit Listed reference Doe_2001", "done"), ("Add Listed reference", "done")]);
        assert!(all[3]["reason"].as_str().unwrap().contains("Doe_2001") && all[3]["source"] == "user", "{}", all[3]);
        let _ = fs::remove_dir_all(&root);
    }
}
