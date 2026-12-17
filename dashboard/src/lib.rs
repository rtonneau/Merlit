//! The Dashboard server of Merlit: an axum server over a Data root, with the Svelte front end
//! (`web/dist`) embedded. The `merlit` command runs it as `merlit dashboard` ([`run`]); `merlit app`
//! starts it with [`start`] and shows it in a window.

mod authors;
mod cardmeta;
mod citegraph;
mod collections;
mod confirm;
mod dto;
mod figures;
#[cfg(test)]
mod golden;
mod ingest;
mod issues;
mod link;
mod log;
mod maintenance;
mod papers;
mod references;
mod search;
mod semantic;
mod settings;
mod source;
mod tags;
mod tasks;

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::{
    body::Body,
    extract::{DefaultBodyLimit, FromRef, Multipart, Path as UrlPath, State},
    http::{header, HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use rust_embed::RustEmbed;
use serde_json::{json, Value};

use source::DiskSource;

#[derive(RustEmbed)]
#[folder = "web/dist"]
struct Assets;

/// The options of `merlit dashboard`. The Data root is the command's global `--data` (alias
/// `--root`), given to [`run`].
#[derive(clap::Args)]
pub struct Args {
    /// Port to listen on (127.0.0.1 only).
    #[arg(long, default_value_t = 7878)]
    pub port: u16,
    /// Command Start runs from the Data root, split on white space; `--ocr-cap N --date D`
    /// is appended. Default: the CLI's launcher.
    #[arg(long, default_value = LAUNCHER)]
    launcher: String,
    /// Command "Add papers" runs from the Data root, split on white space; `run <status>
    /// --budget B` is appended. Default: the CLI's ingest launcher (`merlit ingest`).
    #[arg(long, default_value = INGEST_LAUNCHER)]
    ingest_launcher: String,
    /// Command "Make task" and "Tasks from decided issues" run from the Data root, split on
    /// white space; `--issue issues/<id>.md` or `--issues` is appended. Default: the CLI's generator.
    #[arg(long, default_value = GENERATOR)]
    generator: String,
}

// The `--launcher`, `--ingest-launcher` and `--generator` defaults.
const LAUNCHER: &str = "merlit tasks run";
const INGEST_LAUNCHER: &str = "merlit ingest";
const GENERATOR: &str = "merlit tasks generate";

/// The Ingest run launcher the tests' app uses (never started by them).
#[cfg(test)]
fn ingest_cli() -> tasks::Launcher {
    tasks::Launcher { program: "merlit".into(), args: vec!["ingest".into()] }
}

#[derive(Clone)]
struct AppState {
    root: Arc<PathBuf>,
    /// This desktop's name: its settings are `env/<machine>/settings.toml` (read per request).
    machine: Arc<String>,
    /// Full-text index of the base (kept current by a file watcher in `run`).
    search: Arc<search::SearchIndex>,
    /// The embedding model and the Vector cache of the semantic search (loaded by the first request).
    semantic: Arc<semantic::Semantic>,
    /// The citation graph of the base, built again when a card or a reference list changes.
    citegraph: Arc<citegraph::CiteGraph>,
    /// What Start runs (`merlit tasks run`; a stub in tests).
    launcher: Arc<tasks::Launcher>,
    /// The launcher this server started last: a second Start is refused while it is alive.
    batch: Arc<tasks::BatchSlot>,
    /// What "Make task" runs (`merlit tasks generate`; a stub in tests).
    generator: Arc<tasks::Launcher>,
    /// What "Add papers" runs (`merlit ingest`; `run <status> --budget B` is appended).
    ingest_launcher: Arc<tasks::Launcher>,
    /// The Ingest run launcher this server started last.
    ingest: Arc<tasks::BatchSlot>,
    /// Serialises ruling saves, card metadata saves, tag list, author and Collection edits and task Selection / Start.
    write_lock: Arc<Mutex<()>>,
    /// The Maintenance commands: the state of each, and the one that runs.
    maintenance: Arc<maintenance::Maintenance>,
    /// The Log: what was asked of the Dashboard and how it went.
    log: Arc<log::Log>,
    /// How a Loose PDF is removed: the OS Recycle Bin (a folder under the temp directory in tests).
    remover: ingest::Remover,
    /// The API keys (the OS keyring and the environment; a keyring file in tests).
    keys: merlit_cli::apikeys::Keys,
    /// The network of the Settings view's tests (canned answers in tests).
    net: settings::NetFactory,
    /// The Word pane of this account (nothing in tests).
    word: Arc<settings::WordPane>,
}

impl FromRef<AppState> for Arc<settings::WordPane> {
    fn from_ref(st: &AppState) -> Self {
        st.word.clone()
    }
}

fn error(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, dto::sorted(&merlit_core::api::ApiError { error: msg.into() })).into_response()
}

/// Run `op` with the write lock held, in a blocking thread.
///
/// The `*_locked` functions below expect that lock to be held. Each is the whole of what one of
/// the Dashboard's protected buttons does, checks included: the button's handler and a Confirm
/// request the user accepted (confirm.rs) both run it, so the two behave the same.
async fn locked(st: AppState, op: impl FnOnce(&AppState) -> Response + Send + 'static) -> Response {
    tokio::task::spawn_blocking(move || {
        let _guard = st.write_lock.lock().unwrap_or_else(|e| e.into_inner());
        op(&st)
    })
    .await
    .unwrap_or_else(|e| error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

async fn health(State(st): State<AppState>) -> Json<Value> {
    dto::sorted(&dto::Health { root: st.root.display().to_string(), status: "ok".into() })
}

async fn list_papers(State(st): State<AppState>) -> Json<merlit_core::papers::Library> {
    let root = st.root.clone();
    let lib = tokio::task::spawn_blocking(move || merlit_core::papers::scan(&DiskSource::new(&root)))
        .await
        .unwrap_or_default();
    Json(lib)
}

#[derive(serde::Deserialize)]
struct SearchParams {
    q: Option<String>,
    limit: Option<usize>,
    /// Search only the papers this Collection (its id) or this fixed entry of the Side bar shows.
    collection: Option<String>,
    entry: Option<collections::FixedEntry>,
}

/// Default and largest number of hits one search returns.
const SEARCH_LIMIT: usize = 50;
const SEARCH_LIMIT_MAX: usize = 500;

async fn search(State(st): State<AppState>, axum::extract::Query(p): axum::extract::Query<SearchParams>) -> Response {
    let q = p.q.unwrap_or_default();
    let limit = p.limit.unwrap_or(SEARCH_LIMIT).min(SEARCH_LIMIT_MAX);
    let search = move || {
        let scope = collections::search_scope(&st.root, p.collection.as_deref(), p.entry)?;
        Ok(st.search.search_in(&q, limit, scope.as_ref()))
    };
    match tokio::task::spawn_blocking(search).await {
        Ok(Ok(r)) => Json(r).into_response(),
        Ok(Err((status, why))) => error(status, why),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(serde::Deserialize)]
struct SemanticParams {
    q: Option<String>,
    /// `1` or `true`: fuse the BM25 term ranking in (Hybrid search).
    hybrid: Option<String>,
    /// `0` or `false`: skip the cross-encoder reranking (on by default).
    rerank: Option<String>,
    limit: Option<usize>,
}

#[derive(serde::Deserialize)]
struct RelatedParams {
    key: Option<String>,
    limit: Option<usize>,
}

/// Default and largest number of papers one semantic request returns (as the MCP tools).
const SEMANTIC_LIMIT: usize = 10;
const SEMANTIC_LIMIT_MAX: usize = 50;

fn semantic_failure(f: semantic::Failure) -> Response {
    use semantic::Failure::*;
    match f {
        BadRequest(m) => error(StatusCode::BAD_REQUEST, m),
        NotFound(m) => error(StatusCode::NOT_FOUND, m),
        Unavailable(m) => error(StatusCode::SERVICE_UNAVAILABLE, m),
    }
}

async fn semantic_search(
    State(st): State<AppState>,
    axum::extract::Query(p): axum::extract::Query<SemanticParams>,
) -> Response {
    let q = p.q.unwrap_or_default();
    let hybrid = matches!(p.hybrid.as_deref(), Some("1" | "true"));
    let rerank = !matches!(p.rerank.as_deref(), Some("0" | "false"));
    let limit = p.limit.unwrap_or(SEMANTIC_LIMIT).clamp(1, SEMANTIC_LIMIT_MAX);
    let (root, model) = (st.root.clone(), st.semantic.clone());
    match tokio::task::spawn_blocking(move || model.search(&root, &q, hybrid, limit, rerank)).await {
        Ok(Ok(r)) => dto::sorted(&r).into_response(),
        Ok(Err(f)) => semantic_failure(f),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn related_papers(
    State(st): State<AppState>,
    axum::extract::Query(p): axum::extract::Query<RelatedParams>,
) -> Response {
    let key = p.key.unwrap_or_default();
    let limit = p.limit.unwrap_or(SEMANTIC_LIMIT).clamp(1, SEMANTIC_LIMIT_MAX);
    let (root, model) = (st.root.clone(), st.semantic.clone());
    match tokio::task::spawn_blocking(move || model.related(&root, &key, limit)).await {
        Ok(Ok(r)) => dto::sorted(&r).into_response(),
        Ok(Err(f)) => semantic_failure(f),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn list_issues(State(st): State<AppState>) -> Json<merlit_core::issues::IssueList> {
    let root = st.root.clone();
    let list = tokio::task::spawn_blocking(move || merlit_core::issues::list(&DiskSource::new(&root)))
        .await
        .unwrap_or_default();
    Json(list)
}

/// One issue plus the passage of its paper that it cites.
async fn get_issue(State(st): State<AppState>, UrlPath(id): UrlPath<String>) -> Response {
    let root = st.root.clone();
    let found = tokio::task::spawn_blocking(move || {
        let src = DiskSource::new(&root);
        merlit_core::issues::get(&src, &id).map(|i| {
            let ctx = merlit_core::issues::context(&src, &i);
            (i, ctx)
        })
    })
    .await
    .unwrap_or(None);
    match found {
        Some((issue, context)) => dto::sorted(&merlit_core::api::IssueDetail { context, issue }).into_response(),
        None => error(StatusCode::NOT_FOUND, "no such issue"),
    }
}

#[derive(serde::Deserialize)]
struct Ruling {
    text: String,
}

/// Save a ruling on an open issue (the write lock held: see `locked`).
fn ruling_locked(st: &AppState, id: &str, text: &str, today: &str) -> Response {
    match issues::decide(&st.root, id, text, today) {
        Ok(issue) => dto::sorted(&dto::IssueWritten { issue }).into_response(),
        Err(issues::RulingError::NotFound) => error(StatusCode::NOT_FOUND, "no such issue"),
        Err(issues::RulingError::Invalid(m)) => error(StatusCode::UNPROCESSABLE_ENTITY, m),
        Err(issues::RulingError::Io(m)) => error(StatusCode::INTERNAL_SERVER_ERROR, m),
    }
}

async fn save_ruling(State(st): State<AppState>, UrlPath(id): UrlPath<String>, Json(ruling): Json<Ruling>) -> Response {
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    locked(st, move |st| ruling_locked(st, &id, &ruling.text, &today)).await
}

/// Mark a `decided` issue `done` (the write lock held: see `locked`).
fn done_locked(st: &AppState, id: &str) -> Response {
    match issues::mark_done(&st.root, id) {
        Ok(issue) => dto::sorted(&dto::IssueWritten { issue }).into_response(),
        Err(issues::DoneError::NotFound) => error(StatusCode::NOT_FOUND, "no such issue"),
        Err(issues::DoneError::Conflict(m)) => error(StatusCode::CONFLICT, m),
        Err(issues::DoneError::Io(m)) => error(StatusCode::INTERNAL_SERVER_ERROR, m),
    }
}

/// Mark a `decided` issue `done`: only its `status:` line changes, and nothing is committed.
async fn mark_issue_done(State(st): State<AppState>, UrlPath(id): UrlPath<String>) -> Response {
    locked(st, move |st| done_locked(st, &id)).await
}

/// Run the generator with `args`, add the tasks it made or found to the Selection and answer
/// `{results: [{name, outcome, reason?}]}`.
async fn generate_tasks(st: AppState, args: Vec<String>) -> Response {
    let root = st.root.clone();
    let lock = st.write_lock.clone();
    let generator = st.generator.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let results = tasks::run_generator(&root, &generator, &args)?;
        tasks::select_generated(&root, &results)
            .map_err(|e| format!("the tasks were generated, but the Selection could not be saved: {e}"))?;
        Ok::<_, String>(results)
    })
    .await;
    match res {
        Ok(Ok(results)) => {
            let note = results
                .iter()
                .map(|r| match &r.reason {
                    Some(why) => format!("{}: {} ({why})", r.name, r.outcome),
                    None => format!("{}: {}", r.name, r.outcome),
                })
                .collect::<Vec<_>>()
                .join(", ");
            let note = if note.is_empty() { "no task made".to_string() } else { note };
            link::noted(dto::sorted(&dto::GeneratedTasks { results }).into_response(), note)
        }
        Ok(Err(m)) => error(StatusCode::INTERNAL_SERVER_ERROR, m),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// Make the task of one issue (`merlit tasks generate --issue issues/<id>.md`).
async fn make_issue_task(State(st): State<AppState>, UrlPath(id): UrlPath<String>) -> Response {
    let root = st.root.clone();
    let known = {
        let id = id.clone();
        tokio::task::spawn_blocking(move || merlit_core::issues::exists(&DiskSource::new(&root), &id))
            .await
            .unwrap_or(false)
    };
    if !known {
        return error(StatusCode::NOT_FOUND, "no such issue");
    }
    generate_tasks(st, vec!["--issue".into(), format!("issues/{id}.md")]).await
}

/// Make the tasks of every decided issue (`merlit tasks generate --issues`).
async fn make_issue_tasks(State(st): State<AppState>) -> Response {
    generate_tasks(st, vec!["--issues".into()]).await
}

/// The tasks, their statuses, and the saved Selection.
async fn list_tasks(State(st): State<AppState>) -> Json<Value> {
    let root = st.root.clone();
    let (list, selection) =
        tokio::task::spawn_blocking(move || (tasks::list(&root), tasks::selection(&root))).await.unwrap_or_default();
    dto::sorted(&dto::TaskListing { errors: list.errors, lock: list.lock, selection, tasks: list.tasks })
}

#[derive(serde::Deserialize)]
struct SelectionBody {
    tasks: Vec<String>,
}

async fn save_selection(State(st): State<AppState>, Json(body): Json<SelectionBody>) -> Response {
    let root = st.root.clone();
    let lock = st.write_lock.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        tasks::set_selection(&root, &body.tasks)
    })
    .await;
    match res {
        Ok(Ok(selection)) => {
            let note = if selection.is_empty() { "nothing selected".to_string() } else { selection.join(", ") };
            link::noted(dto::sorted(&dto::SelectionSaved { selection }).into_response(), note)
        }
        Ok(Err(tasks::SelectionError::Invalid(m))) => error(StatusCode::UNPROCESSABLE_ENTITY, m),
        Ok(Err(tasks::SelectionError::Io(m))) => error(StatusCode::INTERNAL_SERVER_ERROR, m),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(serde::Deserialize, Default)]
struct StartBody {
    /// Most OCR pages the batch may spend (the launcher's `--ocr-cap`); 0 when absent.
    #[serde(default)]
    ocr_cap: u32,
}

pub(crate) const BATCH_INGEST_LIVE: &str = "an Ingest run is live; start the Batch when it ends";

/// Start a Batch of the Selection, asked by `source` (the write lock held: see `locked`).
fn start_tasks_locked(st: &AppState, ocr_cap: u32, today: &str, source: log::LogSource) -> Response {
    if let Some(busy) = st.maintenance.blocks("the Batch") {
        return busy;
    }
    if tasks::slot_alive(&st.ingest) {
        return error(StatusCode::CONFLICT, BATCH_INGEST_LIVE);
    }
    let on_end = Some(log::batch_ended(st.log.clone(), source));
    match tasks::start(&st.root, &st.launcher, today, ocr_cap, &st.batch, on_end) {
        Ok(started) => {
            tasks::watch(st.batch.clone());
            Json(started).into_response()
        }
        Err(e) => start_error(e),
    }
}

/// The answer to a refused or failed Start (or to the preview of one).
fn start_error(e: tasks::StartError) -> Response {
    match e {
        tasks::StartError::Invalid(m) => error(StatusCode::UNPROCESSABLE_ENTITY, m),
        tasks::StartError::Conflict(m) => error(StatusCode::CONFLICT, m),
        tasks::StartError::Io(m) => error(StatusCode::INTERNAL_SERVER_ERROR, m),
    }
}

async fn start_tasks(State(st): State<AppState>, Json(body): Json<StartBody>) -> Response {
    // before the write lock, which a running rebuild holds
    if let Some(busy) = st.maintenance.blocks("the Batch") {
        return busy;
    }
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    locked(st, move |st| start_tasks_locked(st, body.ocr_cap, &today, log::LogSource::User)).await
}

/// The Change sets of every batch still to accept or reject.
async fn batch_review(State(st): State<AppState>) -> Json<Value> {
    let root = st.root.clone();
    let review = tokio::task::spawn_blocking(move || tasks::review(&root)).await.unwrap_or_default();
    dto::sorted(&review)
}

#[derive(serde::Deserialize)]
struct ReviewFileParams {
    date: String,
    task: String,
    path: String,
}

/// The answer to a refused or failed Batch review request.
fn review_error(e: tasks::ReviewError) -> Response {
    match e {
        tasks::ReviewError::NotFound(m) => error(StatusCode::NOT_FOUND, m),
        tasks::ReviewError::Invalid(m) => error(StatusCode::UNPROCESSABLE_ENTITY, m),
        tasks::ReviewError::Conflict(m) => error(StatusCode::CONFLICT, m),
        tasks::ReviewError::Io(m) => error(StatusCode::INTERNAL_SERVER_ERROR, m),
    }
}

/// One file of a Change set, its before and after as text (the view draws the diff).
async fn batch_review_file(
    State(st): State<AppState>,
    axum::extract::Query(p): axum::extract::Query<ReviewFileParams>,
) -> Response {
    let root = st.root.clone();
    match tokio::task::spawn_blocking(move || tasks::review_diff(&root, &p.date, &p.task, &p.path)).await {
        Ok(Ok(diff)) => dto::sorted(&diff).into_response(),
        Ok(Err(e)) => review_error(e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(serde::Deserialize)]
struct SettleBody {
    date: String,
    /// The tasks to settle; all of the batch's when empty or absent.
    #[serde(default)]
    tasks: Vec<String>,
}

/// Accept or reject Change sets (the write lock held: see `locked`). A running batch does not stop
/// it: the batch writes no Data root, and the before-hash check protects a later accept.
fn settle_locked(st: &AppState, accept: bool, body: &SettleBody) -> Response {
    match tasks::settle(&st.root, accept, &body.date, &body.tasks) {
        Ok(message) => dto::sorted(&dto::ReviewSettled { message }).into_response(),
        Err(e) => review_error(e),
    }
}

/// Copy Change sets into the Data root (`merlit tasks accept`).
async fn accept_review(State(st): State<AppState>, Json(body): Json<SettleBody>) -> Response {
    locked(st, move |st| settle_locked(st, true, &body)).await
}

/// Drop Change sets (`merlit tasks reject`).
async fn reject_review(State(st): State<AppState>, Json(body): Json<SettleBody>) -> Response {
    locked(st, move |st| settle_locked(st, false, &body)).await
}

fn ingest_error(e: ingest::IngestError) -> Response {
    match e {
        ingest::IngestError::Invalid(m) => error(StatusCode::UNPROCESSABLE_ENTITY, m),
        ingest::IngestError::Conflict(m) => error(StatusCode::CONFLICT, m),
        ingest::IngestError::Io(m) => error(StatusCode::INTERNAL_SERVER_ERROR, m),
    }
}

/// The scan table of loose PDFs and supplements, with the per-PDF agent budget. First, uploads older
/// than `ingest::UPLOAD_EXPIRY_DAYS` go to the Recycle Bin: `expired` lists them, `expire_warnings`
/// what could not be removed (or a malformed Upload record).
#[derive(serde::Deserialize)]
struct ScanParams {
    expire: Option<bool>,
}

async fn ingest_scan(
    State(st): State<AppState>,
    axum::extract::Query(p): axum::extract::Query<ScanParams>,
    headers: axum::http::HeaderMap,
) -> Response {
    // Only the user's own scans send old uploads to the Recycle Bin: an agent removes no PDF.
    let expire = p.expire.unwrap_or(true) && !link::is_agent(&headers);
    let budget =
        settings::load(&st.root, &st.machine).map(|s| s.ingest_budget()).unwrap_or(settings::DEFAULT_INGEST_BUDGET);
    let res = tokio::task::spawn_blocking(move || {
        let expired = if !expire {
            ingest::Expired { removed: Vec::new(), warnings: Vec::new() }
        } else {
            let _guard = st.write_lock.lock().unwrap_or_else(|e| e.into_inner());
            let busy = ingest::busy_pdfs(&st.root, &st.ingest);
            let now = chrono::Local::now().naive_local();
            ingest::expire_uploads(&st.root, now, &busy, st.remover).unwrap_or_else(|e| ingest::Expired {
                removed: Vec::new(),
                warnings: vec![match e {
                    ingest::IngestError::Invalid(m) | ingest::IngestError::Conflict(m) | ingest::IngestError::Io(m) => {
                        m
                    }
                }],
            })
        };
        (ingest::scan(&st.root), expired)
    })
    .await;
    match res {
        Ok((mut v, expired)) => {
            v["budget"] = json!(budget);
            v["expired"] = json!(expired.removed);
            v["expire_warnings"] = json!(expired.warnings);
            Json(v).into_response()
        }
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// Multipart: `supplement_of` (optional, a paper folder) then one or more `file` parts.
/// Each file is saved or refused on its own: `{saved: [path], errors: [{name, error}]}`. A saved
/// file goes into the Upload record (a failure there is an error entry too; the file stays).
async fn ingest_upload(State(st): State<AppState>, mut form: Multipart) -> Response {
    let mut target: Option<String> = None;
    let mut saved = Vec::new();
    let mut errors = Vec::new();
    loop {
        let field = match form.next_field().await {
            Ok(Some(f)) => f,
            Ok(None) => break,
            Err(e) => return error(StatusCode::BAD_REQUEST, e.to_string()),
        };
        let name = field.name().unwrap_or("").to_string();
        let file_name = field.file_name().map(str::to_string);
        let bytes = match field.bytes().await {
            Ok(b) => b,
            Err(e) => return error(StatusCode::BAD_REQUEST, e.to_string()),
        };
        if name == "supplement_of" {
            target = Some(String::from_utf8_lossy(&bytes).trim().to_string()).filter(|s| !s.is_empty());
            continue;
        }
        let Some(file_name) = file_name else { continue };
        let _guard = st.write_lock.lock().unwrap_or_else(|e| e.into_inner());
        match ingest::save_upload(&st.root, &file_name, &bytes, target.as_deref()) {
            Ok(rel) => {
                if let Err(
                    ingest::IngestError::Invalid(m) | ingest::IngestError::Conflict(m) | ingest::IngestError::Io(m),
                ) = ingest::record_upload(&st.root, &rel, chrono::Local::now().naive_local())
                {
                    errors.push(dto::UploadError {
                        error: format!("saved, but not recorded for the 30-day clean-up: {m}"),
                        name: file_name.clone(),
                    });
                }
                saved.push(rel)
            }
            Err(ingest::IngestError::Invalid(m) | ingest::IngestError::Conflict(m) | ingest::IngestError::Io(m)) => {
                errors.push(dto::UploadError { error: m, name: file_name.clone() })
            }
        }
    }
    dto::sorted(&dto::UploadAnswer { errors, saved }).into_response()
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct IngestRemoveBody {
    pdf: String,
}

/// The bin of a scan row: send one Loose PDF to the Recycle Bin. 422 for a path that is not a Loose
/// PDF, 409 for a PDF of the live Ingest run.
async fn ingest_remove(State(st): State<AppState>, Json(body): Json<IngestRemoveBody>) -> Response {
    let res = tokio::task::spawn_blocking(move || {
        let _guard = st.write_lock.lock().unwrap_or_else(|e| e.into_inner());
        let busy = ingest::busy_pdfs(&st.root, &st.ingest);
        ingest::remove_loose(&st.root, &body.pdf, &busy, st.remover).map(|()| body.pdf)
    })
    .await;
    match res {
        Ok(Ok(removed)) => dto::sorted(&dto::PdfRemoved { removed }).into_response(),
        Ok(Err(e)) => ingest_error(e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(serde::Deserialize)]
struct IngestStartBody {
    pdfs: Vec<String>,
}

/// Start an Ingest run of `pdfs` with `budget` per PDF, asked by `source` (the write lock held: see
/// `locked`).
fn ingest_start_locked(st: &AppState, pdfs: &[String], budget: f64, stamp: &str, source: log::LogSource) -> Response {
    if let Some(busy) = st.maintenance.blocks("the Ingest run") {
        return busy;
    }
    let status = merlit_cli::ingest::state_file(&st.root, &format!("ingest-{stamp}.json"));
    let on_end = Some(log::ingest_ended(st.log.clone(), source, status));
    match ingest::start(&st.root, &st.ingest_launcher, pdfs, budget, &st.ingest, &st.batch, stamp, on_end) {
        Ok(started) => {
            tasks::watch(st.ingest.clone());
            Json(started).into_response()
        }
        Err(e) => ingest_error(e),
    }
}

async fn ingest_start(State(st): State<AppState>, Json(body): Json<IngestStartBody>) -> Response {
    // before the write lock, which a running rebuild holds
    if let Some(busy) = st.maintenance.blocks("the Ingest run") {
        return busy;
    }
    let budget = match settings::load(&st.root, &st.machine) {
        Ok(s) => s.ingest_budget(),
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    locked(st, move |st| ingest_start_locked(st, &body.pdfs, budget, &stamp, log::LogSource::User)).await
}

/// The newest Ingest run: its status file, whether it is live, and its log tail.
async fn ingest_status(State(st): State<AppState>) -> Json<Value> {
    let st2 = st.clone();
    let v = tokio::task::spawn_blocking(move || ingest::status(&st2.root, &st2.ingest))
        .await
        .unwrap_or_else(|e| json!({ "run": null, "error": e.to_string() }));
    Json(v)
}

/// The end of the newest batch log (`log` is null when no batch was started from here).
async fn batch_log(State(st): State<AppState>) -> Json<Value> {
    let root = st.root.clone();
    let log = tokio::task::spawn_blocking(move || tasks::latest_log(&root)).await.unwrap_or(None);
    dto::sorted(&dto::BatchLog { log })
}

#[derive(serde::Deserialize, Default)]
struct SiParam {
    #[serde(default)]
    si: bool,
}

/// The editable card metadata of one paper, with the allowed tags.
async fn get_paper_meta(State(st): State<AppState>, UrlPath(folder): UrlPath<String>) -> Response {
    let root = st.root.clone();
    match tokio::task::spawn_blocking(move || cardmeta::read(&root, &folder)).await {
        Ok(Some(m)) => Json(m).into_response(),
        Ok(None) => error(StatusCode::NOT_FOUND, "no such paper"),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// Save changed card fields, then rebuild INDEX.md and library.bib (nothing is committed).
async fn save_paper_meta(
    State(st): State<AppState>,
    UrlPath(folder): UrlPath<String>,
    Json(body): Json<serde_json::Map<String, Value>>,
) -> Response {
    let st2 = st.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _guard = st2.write_lock.lock().unwrap_or_else(|e| e.into_inner());
        let live = ingest::is_live(&st2.root, &st2.ingest);
        cardmeta::save(&st2.root, &folder, &body, &builder_of(&st2), live)
    })
    .await;
    match res {
        Ok(Ok(saved)) => {
            let note = if saved.changed.is_empty() {
                "nothing changed".to_string()
            } else {
                format!("changed {}", saved.changed.join(", "))
            };
            link::noted(Json(saved).into_response(), note)
        }
        Ok(Err(cardmeta::MetaError::NotFound)) => error(StatusCode::NOT_FOUND, "no such paper"),
        Ok(Err(cardmeta::MetaError::Invalid(p))) => {
            (StatusCode::UNPROCESSABLE_ENTITY, field_problems(p)).into_response()
        }
        Ok(Err(cardmeta::MetaError::Conflict(m))) => error(StatusCode::CONFLICT, m),
        Ok(Err(cardmeta::MetaError::Failed(m))) => error(StatusCode::INTERNAL_SERVER_ERROR, m),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// The Author entries of the base, each with its full name, paper count and papers.
async fn list_authors(State(st): State<AppState>) -> Response {
    let root = st.root.clone();
    match tokio::task::spawn_blocking(move || merlit_core::authors::list(&DiskSource::new(&root))).await {
        Ok(authors) => dto::sorted(&merlit_core::api::AuthorList { authors }).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// The 400 or 422 of a card or author write that has unusable fields: one problem per field.
fn field_problems(problems: Vec<(String, String)>) -> Json<Value> {
    dto::sorted(&dto::FieldProblems {
        error: "some fields are not valid".into(),
        problems: problems.into_iter().collect(),
    })
}

/// The answer to a refused or failed authors write (or to the preview of one).
fn author_error(e: authors::AuthorError) -> Response {
    match e {
        authors::AuthorError::NotFound => error(StatusCode::NOT_FOUND, "no such author"),
        authors::AuthorError::Invalid(p) => (StatusCode::BAD_REQUEST, field_problems(p)).into_response(),
        authors::AuthorError::Conflict(m) => error(StatusCode::CONFLICT, m),
        authors::AuthorError::Merge(preview) => {
            let msg = if preview.can_merge {
                format!("'{}' exists already; confirm the merge of '{}' into it", preview.into, preview.from)
            } else {
                format!(
                    "'{}' cannot be merged into '{}': they have different {}",
                    preview.from,
                    preview.into,
                    preview.conflicts.iter().map(|c| c.field.as_str()).collect::<Vec<_>>().join(" and ")
                )
            };
            (StatusCode::CONFLICT, dto::sorted(&dto::MergeRefused { error: msg, merge: *preview })).into_response()
        }
        authors::AuthorError::Unreadable(m) => error(StatusCode::UNPROCESSABLE_ENTITY, m),
        authors::AuthorError::Failed(m) => error(StatusCode::INTERNAL_SERVER_ERROR, m),
    }
}

/// Run one authors write (the write lock held: see `locked`) and answer with its outcome.
fn author_locked(
    st: &AppState,
    op: impl FnOnce(&Path, &cardmeta::Builder, bool) -> Result<authors::AuthorsWritten, authors::AuthorError>,
) -> Response {
    let live = ingest::is_live(&st.root, &st.ingest);
    match op(&st.root, &builder_of(st), live) {
        Ok(w) => Json(w).into_response(),
        Err(e) => author_error(e),
    }
}

/// Run one authors write under the write lock, then answer with its outcome.
async fn author_write(
    st: AppState,
    op: impl FnOnce(&Path, &cardmeta::Builder, bool) -> Result<authors::AuthorsWritten, authors::AuthorError>
        + Send
        + 'static,
) -> Response {
    locked(st, move |st| author_locked(st, op)).await
}

/// The rebuild of an edit: `merlit build` in-process (a stand-in in some tests).
fn builder_of(st: &AppState) -> cardmeta::Builder {
    cardmeta::builder_for(&st.root)
}

/// Save an author's details; with a new `name` rename it (the cards using it are rewritten) or, onto an
/// existing author and with `merge: true`, merge it. An agent may only save details.
async fn edit_author(
    State(st): State<AppState>,
    UrlPath(name): UrlPath<String>,
    headers: HeaderMap,
    Json(body): Json<authors::Update>,
) -> Response {
    if link::is_agent(&headers) && (body.merge || body.new_name(&name).is_some()) {
        return error(StatusCode::FORBIDDEN, link::AUTHOR_RENAME_REASON);
    }
    author_write(st, move |root, b, live| authors::update(root, b, live, &name, &body)).await
}

/// Remove an author's details from authors.toml (refused while a card lists the author).
async fn remove_author(State(st): State<AppState>, UrlPath(name): UrlPath<String>) -> Response {
    author_write(st, move |root, b, live| authors::remove(root, b, live, &name)).await
}

#[derive(serde::Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct FetchBody {
    author: Option<String>,
}

/// The proposals of `merlit authors fetch --json` (OpenAlex and Crossref; writes nothing),
/// computed in-process with the server's keys and network.
async fn fetch_authors(State(st): State<AppState>, body: axum::body::Bytes) -> Response {
    let body: FetchBody = if body.iter().all(u8::is_ascii_whitespace) {
        FetchBody::default()
    } else {
        match serde_json::from_slice(&body) {
            Ok(b) => b,
            Err(e) => return error(StatusCode::UNPROCESSABLE_ENTITY, e.to_string()),
        }
    };
    let author = body.author.as_deref().map(str::trim).filter(|a| !a.is_empty()).map(str::to_string);
    let note = format!("{}, nothing written", author.as_deref().unwrap_or("all authors"));
    let res = tokio::task::spawn_blocking(move || {
        let ctx = crossref_context(&st);
        let (openalex_key, _) = st.keys.lookup("openalex").unwrap_or_default();
        let mut client = ctx.client(Box::new(|_| {}));
        let mut services = merlit_cli::authors::Services {
            openalex: ctx.transport.as_ref(),
            openalex_root: merlit_cli::openalex::API_ROOT,
            openalex_key: &openalex_key,
            crossref: &mut client,
        };
        merlit_cli::authors::fetch_details(&st.root, author.as_deref(), &mut services)
            .map(|r| r.to_value().to_serde())
            .map_err(|e| format!("merlit authors fetch failed: ERROR {e}"))
    })
    .await;
    match res {
        Ok(Ok(v)) => link::noted(Json(v).into_response(), note),
        Ok(Err(m)) => error(StatusCode::INTERNAL_SERVER_ERROR, m),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AcceptBody {
    proposals: Vec<authors::Accepted>,
}

/// Write the accepted proposals of a fetch (name, field, proposed, source) into authors.toml.
async fn accept_authors(State(st): State<AppState>, Json(body): Json<AcceptBody>) -> Response {
    let note = body.proposals.iter().map(|p| format!("{} of {}", p.field, p.name)).collect::<Vec<_>>().join(", ");
    let res = author_write(st, move |root, b, live| authors::accept(root, b, live, &body.proposals)).await;
    link::noted(res, note)
}

// ---- API keys (ADR 0005): kept by `merlit_cli::apikeys` in the OS keyring, never sent back ----

/// The keys `merlit apikeys` knows; any other name is a 404.
const API_KEYS: [&str; 2] = [merlit_cli::apikeys::KEYS[0].name, merlit_cli::apikeys::KEYS[1].name];

/// Run `op` (keyring and network calls) in a blocking thread and answer its JSON; an error text
/// never holds `secret`.
async fn external_json(
    st: AppState,
    secret: Option<String>,
    op: impl FnOnce(&AppState) -> Result<merlit_cli::pyjson::Value, String> + Send + 'static,
) -> Response {
    let res = tokio::task::spawn_blocking(move || op(&st)).await;
    let redact = |m: String| match secret.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => m.replace(s, "***"),
        None => m,
    };
    match res {
        Ok(Ok(v)) => Json(v.to_serde()).into_response(),
        Ok(Err(m)) => error(StatusCode::INTERNAL_SERVER_ERROR, redact(m)),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// Which API keys are set and where from (`env` or `keyring`); never a value.
async fn list_keys(State(st): State<AppState>) -> Response {
    external_json(st, None, |st| Ok(st.keys.status())).await
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct KeyBody {
    value: String,
}

/// Store an API key in the OS keyring and return its status.
async fn set_key(State(st): State<AppState>, UrlPath(name): UrlPath<String>, Json(body): Json<KeyBody>) -> Response {
    if !API_KEYS.contains(&name.as_str()) {
        return error(StatusCode::NOT_FOUND, format!("unknown API key {name}"));
    }
    let value = body.value.trim().to_string();
    if value.is_empty() {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "the key is empty");
    }
    let secret = Some(value.clone());
    external_json(st, secret, move |st| {
        st.keys.store(&name, &value)?;
        st.keys.status_of(&name)
    })
    .await
}

/// Remove an API key from the OS keyring and return its status.
async fn clear_key(State(st): State<AppState>, UrlPath(name): UrlPath<String>) -> Response {
    if !API_KEYS.contains(&name.as_str()) {
        return error(StatusCode::NOT_FOUND, format!("unknown API key {name}"));
    }
    external_json(st, None, move |st| {
        st.keys.clear(&name)?;
        st.keys.status_of(&name)
    })
    .await
}

// ---- Crossref (`merlit_cli::crossref` owns the pool rule; ADR 0005, ADR 0006) ----

/// The Crossref context of this app: its root, the settings file it edits, its keys and network.
fn crossref_context(st: &AppState) -> merlit_cli::crossref::Context {
    merlit_cli::crossref::Context {
        root: st.root.as_ref().clone(),
        machine: st.machine.to_string(),
        keys: st.keys.clone(),
        transport: (st.net)(),
        clock: Arc::new(merlit_cli::net::SystemClock::default()),
        api_root: merlit_cli::crossref::API_ROOT.into(),
        cache: true,
    }
}

/// The Crossref status: `{mode, label, mailto, mailto_source, mailto_env, key_set, key_source,
/// key_env, warnings}` (`merlit crossref status --json`; never the key).
async fn crossref_status_json(st: AppState) -> Response {
    external_json(st, None, |st| Ok(crossref_context(st).access(&mut |_| {}).status())).await
}

/// The Crossref pool in use, the Contact e-mail and its source, whether the Metadata Plus key is set.
async fn crossref_status(State(st): State<AppState>) -> Response {
    crossref_status_json(st).await
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct MailtoBody {
    value: String,
}

/// Save (or, with an empty value, remove) the Contact e-mail, `crossref_mailto` of the machine
/// settings, and return the new Crossref status; a malformed address is refused (422, nothing written).
async fn set_crossref_mailto(State(st): State<AppState>, Json(body): Json<MailtoBody>) -> Response {
    let value = body.value.trim().to_string();
    if !value.is_empty() {
        if let Err(m) = authors::check_email(&value) {
            return error(StatusCode::UNPROCESSABLE_ENTITY, m);
        }
    }
    {
        let _guard = st.write_lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut s = match settings::load(&st.root, &st.machine) {
            Ok(s) => s,
            Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
        };
        s.crossref_mailto = (!value.is_empty()).then_some(value);
        if let Err(e) = settings::save(&st.root, &st.machine, &s) {
            return error(StatusCode::INTERNAL_SERVER_ERROR, e);
        }
    }
    crossref_status_json(st).await
}

/// One uncached request to Crossref: the pool it answers from (`x-api-pool`) against the expected one
/// (`merlit crossref test --json`).
async fn crossref_test(State(st): State<AppState>) -> Response {
    external_json(st, None, |st| Ok(crossref_context(st).client(Box::new(|_| {})).test())).await
}

/// One uncached request to OpenAlex: whether the API key is set and accepted, with its daily budget
/// (`merlit openalex test --json`; never the key).
async fn openalex_test(State(st): State<AppState>) -> Response {
    external_json(st, None, |st| {
        let (key, source) = st.keys.lookup("openalex")?;
        Ok(merlit_cli::openalex::test(&key, source, (st.net)().as_ref(), merlit_cli::openalex::API_ROOT))
    })
    .await
}

/// The tag list with, for each tag, its description and the cards that use it.
async fn list_tags(State(st): State<AppState>) -> Response {
    let root = st.root.clone();
    match tokio::task::spawn_blocking(move || merlit_core::tags::list(&DiskSource::new(&root))).await {
        Ok(tags) => dto::sorted(&merlit_core::api::TagList { tags }).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TagBody {
    /// POST: the new tag. PUT: the new name (a rename).
    name: Option<String>,
    description: Option<String>,
}

/// The answer to a refused or failed tag write (or to the preview of one).
fn tag_error(e: tags::TagError) -> Response {
    match e {
        tags::TagError::NotFound => error(StatusCode::NOT_FOUND, "no such tag"),
        tags::TagError::Invalid(m) => error(StatusCode::UNPROCESSABLE_ENTITY, m),
        tags::TagError::Conflict(m) => error(StatusCode::CONFLICT, m),
        tags::TagError::Failed(m) => error(StatusCode::INTERNAL_SERVER_ERROR, m),
    }
}

/// Run one tag write (the write lock held: see `locked`) and answer with its outcome.
fn tag_locked(
    st: &AppState,
    op: impl FnOnce(&Path, &cardmeta::Builder, bool) -> Result<tags::TagsWritten, tags::TagError>,
    ok: StatusCode,
) -> Response {
    let live = ingest::is_live(&st.root, &st.ingest);
    match op(&st.root, &builder_of(st), live) {
        Ok(w) => (ok, Json(w)).into_response(),
        Err(e) => tag_error(e),
    }
}

/// Run one tag write under the write lock, then answer with its outcome.
async fn tag_write(
    st: AppState,
    op: impl FnOnce(&Path, &cardmeta::Builder, bool) -> Result<tags::TagsWritten, tags::TagError> + Send + 'static,
    ok: StatusCode,
) -> Response {
    locked(st, move |st| tag_locked(st, op, ok)).await
}

/// Add a tag (kebab-case, new) with an optional description.
async fn add_tag(State(st): State<AppState>, Json(body): Json<TagBody>) -> Response {
    let Some(name) = body.name else {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "the tag needs a name");
    };
    let desc = body.description.unwrap_or_default();
    let note = name.trim().to_string();
    let res = tag_write(st, move |root, b, live| tags::add(root, b, live, &name, &desc), StatusCode::CREATED).await;
    link::noted(res, note)
}

/// Edit a tag's description and/or rename it (the cards using it are rewritten). An agent may only
/// edit the description.
async fn edit_tag(
    State(st): State<AppState>,
    UrlPath(name): UrlPath<String>,
    headers: HeaderMap,
    Json(body): Json<TagBody>,
) -> Response {
    if link::is_agent(&headers) && tags::new_name(&name, body.name.as_deref()).is_some() {
        return error(StatusCode::FORBIDDEN, link::TAG_RENAME_REASON);
    }
    tag_write(
        st,
        move |root, b, live| tags::update(root, b, live, &name, body.name.as_deref(), body.description.as_deref()),
        StatusCode::OK,
    )
    .await
}

/// Remove a tag from the list and from every card that uses it.
async fn remove_tag(State(st): State<AppState>, UrlPath(name): UrlPath<String>) -> Response {
    tag_write(st, move |root, b, live| tags::remove(root, b, live, &name), StatusCode::OK).await
}

/// One paper: card, text files and their page markers.
async fn get_paper(State(st): State<AppState>, UrlPath(folder): UrlPath<String>) -> Response {
    let root = st.root.clone();
    let graph = st.citegraph.clone();
    let detail = move || {
        let g = graph.get(&root);
        merlit_core::papers::detail_with(&DiskSource::new(&root), &folder, &g)
    };
    match tokio::task::spawn_blocking(detail).await {
        Ok(Some(Ok(d))) => Json(d).into_response(),
        Ok(Some(Err(e))) => error(StatusCode::UNPROCESSABLE_ENTITY, format!("cannot read the card: {e}")),
        Ok(None) => error(StatusCode::NOT_FOUND, "no such paper"),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(serde::Deserialize)]
struct PageParams {
    #[serde(default)]
    si: bool,
    page: u32,
}

/// The text of one page of a paper's `.lite.md` (or `.si.lite.md` with `si=true`).
async fn get_paper_page(
    State(st): State<AppState>,
    UrlPath(folder): UrlPath<String>,
    axum::extract::Query(p): axum::extract::Query<PageParams>,
) -> Response {
    let root = st.root.clone();
    let page = move || merlit_core::papers::page(&DiskSource::new(&root), &folder, p.si, p.page);
    match tokio::task::spawn_blocking(page).await {
        Ok(Some(text)) => dto::sorted(&merlit_core::api::PageText { page: p.page, si: p.si, text }).into_response(),
        Ok(None) => error(StatusCode::NOT_FOUND, format!("no text for page {}", p.page)),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// The whole `.lite.md` of a paper (or `.si.lite.md` with `si=true`).
async fn get_paper_text(
    State(st): State<AppState>,
    UrlPath(folder): UrlPath<String>,
    axum::extract::Query(q): axum::extract::Query<SiParam>,
) -> Response {
    let root = st.root.clone();
    let si = q.si;
    match tokio::task::spawn_blocking(move || merlit_core::papers::full_text(&DiskSource::new(&root), &folder, si))
        .await
    {
        Ok(Some((file, text))) => dto::sorted(&merlit_core::api::FullText { file, si, text }).into_response(),
        Ok(None) => error(StatusCode::NOT_FOUND, "no such text"),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// A file of a paper's `assets/` folder (the figures the text embeds).
async fn get_paper_asset(State(st): State<AppState>, UrlPath((folder, file)): UrlPath<(String, String)>) -> Response {
    let Some(path) = papers::asset_path(&st.root, &folder, &file) else {
        return error(StatusCode::NOT_FOUND, "no such asset");
    };
    match tokio::fs::read(&path).await {
        Ok(data) => {
            let mime = mime_guess::from_path(&path).first_or_octet_stream();
            ([(header::CONTENT_TYPE, mime.to_string())], data).into_response()
        }
        Err(e) => error(StatusCode::NOT_FOUND, format!("cannot read the asset: {e}")),
    }
}

/// The PDF path of a paper in its `not_to_use/` folder, or the error response.
#[allow(clippy::result_large_err)] // the error is an axum response, returned as is
fn store_pdf(st: &AppState, folder: &str, si: bool) -> Result<PathBuf, Response> {
    issues::pdf_path_of(&st.root, folder, si)
        .map_err(|(code, msg)| error(StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_REQUEST), msg))
}

#[derive(serde::Deserialize, Default)]
struct OpenParam {
    #[serde(default)]
    si: bool,
    /// "pdfcraft", "system" or a viewer's name; absent means "pdfcraft".
    #[serde(default)]
    viewer: Option<String>,
}

/// The "Open with" entries (PdfCraft, the system default, the user's viewers) and the last one used.
async fn list_viewers(State(st): State<AppState>) -> Response {
    let s = match settings::load(&st.root, &st.machine) {
        Ok(s) => s,
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let choice =
        |id: &str, label: &str, available: bool| dto::ViewerChoice { available, id: id.into(), label: label.into() };
    let mut viewers = vec![
        choice(settings::PDFCRAFT, "PdfCraft", s.pdfcraft_exe().is_some_and(|e| e.is_file())),
        choice(settings::SYSTEM, "System default", true),
    ];
    for v in &s.viewers {
        viewers.push(choice(&v.name, &v.name, std::path::Path::new(&v.exe).is_file()));
    }
    dto::sorted(&dto::ViewerList { last: s.last_viewer().unwrap_or(settings::PDFCRAFT).into(), viewers })
        .into_response()
}

/// Open a paper's PDF (`si`: its supplement) with the chosen viewer, detached from this server,
/// and remember that viewer as `last_viewer` in the machine settings.
async fn open_with(
    State(st): State<AppState>,
    UrlPath(folder): UrlPath<String>,
    body: Option<Json<OpenParam>>,
) -> Response {
    let p = body.map(|b| b.0).unwrap_or_default();
    let viewer = p.viewer.as_deref().map(str::trim).filter(|v| !v.is_empty()).unwrap_or(settings::PDFCRAFT).to_string();
    let s = match settings::load(&st.root, &st.machine) {
        Ok(s) => s,
        Err(e) => return error(StatusCode::SERVICE_UNAVAILABLE, e),
    };
    // exe None: the system's default handler
    let (exe, label) = if viewer == settings::PDFCRAFT {
        let Some(exe) = s.pdfcraft_exe().filter(|e| e.is_file()) else {
            return error(
                StatusCode::SERVICE_UNAVAILABLE,
                "PdfCraft is not configured: set its executable in Settings (gear icon)",
            );
        };
        (Some(exe), "PdfCraft".to_string())
    } else if viewer == settings::SYSTEM {
        (None, "the system default viewer".to_string())
    } else {
        let Some(v) = s.viewers.iter().find(|v| v.name == viewer) else {
            return error(StatusCode::NOT_FOUND, format!("no viewer named {viewer}: add it in Settings (gear icon)"));
        };
        let exe = PathBuf::from(v.exe.trim());
        if !exe.is_file() {
            return error(StatusCode::SERVICE_UNAVAILABLE, format!("{}: {} is not a file", v.name, exe.display()));
        }
        (Some(exe), v.name.clone())
    };
    let path = match store_pdf(&st, &folder, p.si) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let started = match &exe {
        Some(exe) => tasks::spawn_gui(exe, &path),
        None => tasks::open_default(&path),
    };
    if let Err(e) = started {
        return error(StatusCode::INTERNAL_SERVER_ERROR, format!("cannot start {label}: {e}"));
    }
    // Remember the choice; a failure here does not undo the opening.
    if s.last_viewer() != Some(viewer.as_str()) {
        let _guard = st.write_lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(mut now) = settings::load(&st.root, &st.machine) {
            now.last_viewer = Some(viewer.clone());
            let _ = settings::save(&st.root, &st.machine, &now);
        }
    }
    let note = format!("{}with {label}", if p.si { "supplement, " } else { "" });
    let res = dto::sorted(&dto::PdfOpened {
        label,
        opened: path.file_name().map(|n| n.to_string_lossy().into_owned()),
        viewer,
    });
    link::noted(res.into_response(), note)
}

/// Open a paper's folder (`papers/<folder>/`, where its markdown lives) in the file manager.
async fn reveal_folder(State(st): State<AppState>, UrlPath(folder): UrlPath<String>) -> Response {
    if !issues::safe_name(&folder) {
        return error(StatusCode::NOT_FOUND, "no such paper");
    }
    let dir = st.root.join("papers").join(&folder);
    if !dir.join("card.md").is_file() {
        return error(StatusCode::NOT_FOUND, "no such paper");
    }
    if let Err(e) = tasks::open_default(&dir) {
        return error(StatusCode::INTERNAL_SERVER_ERROR, format!("cannot open the folder: {e}"));
    }
    link::noted(dto::sorted(&dto::FolderOpened { opened: folder }).into_response(), "folder".to_string())
}

/// The former PdfCraft-only endpoint, kept as an alias of `open` with `viewer: "pdfcraft"`.
async fn open_in_pdfcraft(st: State<AppState>, folder: UrlPath<String>, body: Option<Json<SiParam>>) -> Response {
    let si = body.map(|b| b.0.si).unwrap_or(false);
    open_with(st, folder, Some(Json(OpenParam { si, viewer: Some(settings::PDFCRAFT.into()) }))).await
}

/// Stream a paper's PDF from its `not_to_use/` folder (`?si=true`: its supplement).
async fn get_pdf(
    State(st): State<AppState>,
    UrlPath(folder): UrlPath<String>,
    axum::extract::Query(q): axum::extract::Query<SiParam>,
) -> Response {
    let si = q.si;
    let path = match store_pdf(&st, &folder, si) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let file = match tokio::fs::File::open(&path).await {
        Ok(f) => f,
        Err(e) => return error(StatusCode::NOT_FOUND, format!("cannot open the PDF: {e}")),
    };
    let len = file.metadata().await.map(|m| m.len()).ok();
    let body = Body::from_stream(tokio_util::io::ReaderStream::new(file));
    let mut res = Response::new(body);
    res.headers_mut().insert(header::CONTENT_TYPE, "application/pdf".parse().unwrap());
    if let Some(len) = len {
        res.headers_mut().insert(header::CONTENT_LENGTH, len.into());
    }
    res
}

/// An embedded file of the front end (`web/dist`) with its content type; None when there is none at this path.
/// The Word service (crates/word) serves the page of the Word pane from here.
pub fn web_file(path: &str) -> Option<Response> {
    let file = Assets::get(path)?;
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    Some(([(header::CONTENT_TYPE, mime.to_string())], file.data).into_response())
}

async fn static_handler(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    match web_file(path) {
        Some(file) => file,
        None if path.starts_with("api/") || path.contains('.') => StatusCode::NOT_FOUND.into_response(),
        // SPA fallback.
        None => match Assets::get("index.html") {
            Some(f) => ([(header::CONTENT_TYPE, "text/html")], f.data).into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        },
    }
}

/// The machine settings, with the problems of the values set and the file they live in.
async fn get_settings(State(st): State<AppState>) -> Response {
    match settings::load(&st.root, &st.machine) {
        Ok(s) => dto::sorted(&settings_view(&st, &s)).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

fn settings_view(st: &AppState, s: &settings::Settings) -> dto::SettingsView {
    dto::SettingsView {
        config_data_root: merlit_cli::dataroot::config_data_root().ok().flatten().map(|p| p.display().to_string()),
        config_file: merlit_cli::dataroot::config_path().map(|p| p.display().to_string()).unwrap_or_default(),
        data_root: st.root.display().to_string(),
        default_pdfcraft: settings::DEFAULT_PDFCRAFT.into(),
        error: None,
        file: format!("{}/{}/{}", settings::ENV_DIR, st.machine, settings::FILE_NAME),
        machine: st.machine.to_string(),
        problems: settings::validate(s).into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
        settings: s.clone(),
    }
}

/// Save the machine settings; refused (422, nothing written) when a set value is unusable.
async fn save_settings(State(st): State<AppState>, Json(body): Json<settings::Settings>) -> Response {
    let problems = settings::validate(&body);
    if !problems.is_empty() {
        let mut v = settings_view(&st, &body);
        v.error = Some(problems.iter().map(|(_, m)| m.as_str()).collect::<Vec<_>>().join("; "));
        return (StatusCode::UNPROCESSABLE_ENTITY, dto::sorted(&v)).into_response();
    }
    let _guard = st.write_lock.lock().unwrap_or_else(|e| e.into_inner());
    // The Settings form sends neither last_viewer nor crossref_mailto (the External services card saves
    // that one through /api/crossref/mailto): keep the stored ones.
    let mut body = body;
    if body.last_viewer.is_none() || body.crossref_mailto.is_none() {
        let stored = settings::load(&st.root, &st.machine).unwrap_or_default();
        body.last_viewer = body.last_viewer.or(stored.last_viewer);
        body.crossref_mailto = body.crossref_mailto.or(stored.crossref_mailto);
    }
    match settings::save(&st.root, &st.machine, &body).and_then(|_| settings::load(&st.root, &st.machine)) {
        Ok(s) => dto::sorted(&settings_view(&st, &s)).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(serde::Deserialize)]
struct DataRootBody {
    path: String,
}

/// Name the Data root in the User config, as `merlit settings set-data` does; refused (422) when
/// it is not a folder. It applies when the Dashboard restarts (this server keeps its own root).
async fn save_data_root(State(st): State<AppState>, Json(body): Json<DataRootBody>) -> Response {
    let path = PathBuf::from(body.path.trim());
    let settings_now = || settings::load(&st.root, &st.machine).map(|s| settings_view(&st, &s));
    if !path.is_dir() {
        let mut v = match settings_now() {
            Ok(v) => v,
            Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
        };
        let msg = format!("{} is not a folder", path.display());
        v.problems.insert("data_root".into(), msg.clone());
        v.error = Some(msg);
        return (StatusCode::UNPROCESSABLE_ENTITY, dto::sorted(&v)).into_response();
    }
    let _guard = st.write_lock.lock().unwrap_or_else(|e| e.into_inner());
    match merlit_cli::dataroot::set_data_root(&path).and_then(|_| settings_now()) {
        Ok(v) => dto::sorted(&v).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// Machine name the tests' app uses for its settings file.
#[cfg(test)]
const TEST_MACHINE: &str = "TEST-MACHINE";

/// Port the tests' app claims to listen on (the Host / Origin guard checks it).
#[cfg(test)]
const TEST_PORT: u16 = 7878;

/// The app with its own search index of `root` (no file watcher; `run` adds one).
#[cfg(test)]
fn app(root: PathBuf) -> Router {
    app_with(root)
}

#[cfg(test)]
fn app_with(root: PathBuf) -> Router {
    app_with_launcher(root, tasks::Launcher::default_cli())
}

/// Tests give Start a stub command; none ever runs the real `merlit tasks run`.
#[cfg(test)]
fn app_with_launcher(root: PathBuf, launcher: tasks::Launcher) -> Router {
    app_with_generator(root, launcher, tasks::Launcher::default_generator())
}

/// As `app_with_launcher`, with a stub for the generator behind "Make task" too.
#[cfg(test)]
fn app_with_generator(root: PathBuf, launcher: tasks::Launcher, generator: tasks::Launcher) -> Router {
    let index = Arc::new(search::SearchIndex::build(&root));
    let link = Arc::new(link::Link::new());
    let log = Arc::new(log::Log::new(None));
    router(root, TEST_MACHINE.into(), index, launcher, ingest_cli(), generator, TEST_PORT, link, log)
}

/// The app on `root` with its launchers and its link given (stubs, and a link whose Confirm
/// requests wait as long as the test needs).
#[cfg(test)]
fn app_with_link(
    root: PathBuf,
    launcher: tasks::Launcher,
    ingest_launcher: tasks::Launcher,
    generator: tasks::Launcher,
    link: Arc<link::Link>,
) -> Router {
    app_with_log(root, launcher, ingest_launcher, generator, link, Arc::new(log::Log::new(None)))
}

/// As `app_with_link`, with the Log given (one that is kept in a file, for a test of that file).
#[cfg(test)]
fn app_with_log(
    root: PathBuf,
    launcher: tasks::Launcher,
    ingest_launcher: tasks::Launcher,
    generator: tasks::Launcher,
    link: Arc<link::Link>,
    log: Arc<log::Log>,
) -> Router {
    let index = Arc::new(search::SearchIndex::build(&root));
    router(root, TEST_MACHINE.into(), index, launcher, ingest_launcher, generator, TEST_PORT, link, log)
}

/// Is `host` (a `Host` header, or the authority of an `Origin`) this server: a loopback
/// name with this port? A page on another site, or a DNS name that points at 127.0.0.1,
/// carries a different one.
fn is_own_authority(host: &str, port: u16) -> bool {
    let host = host.to_ascii_lowercase();
    ["127.0.0.1", "localhost", "[::1]"].iter().any(|h| host == format!("{h}:{port}"))
}

/// Refuse a request whose `Host` or `Origin` is not this server. The server listens on
/// loopback only, but a web page can still reach it from the user's browser: through a
/// DNS-rebinding name (wrong `Host`), or with a cross-site request that carries a
/// foreign `Origin`. A request with neither header (curl, tests) passes.
async fn guard_origin(State(port): State<u16>, req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    fn header_text(headers: &axum::http::HeaderMap, name: header::HeaderName) -> Option<String> {
        headers.get(name).map(|v| v.to_str().unwrap_or("\u{0}").to_string())
    }
    let host = header_text(req.headers(), header::HOST);
    let origin = header_text(req.headers(), header::ORIGIN);
    if let Some(host) = host {
        if !is_own_authority(&host, port) {
            return error(StatusCode::FORBIDDEN, format!("Host {host:?} is not this dashboard"));
        }
    }
    if let Some(origin) = origin {
        let own = origin.strip_prefix("http://").is_some_and(|authority| is_own_authority(authority, port));
        if !own {
            return error(StatusCode::FORBIDDEN, format!("Origin {origin:?} is not this dashboard"));
        }
    }
    next.run(req).await
}

/// The semantic search of `index`'s base; the tests' one embeds with the deterministic fake.
fn semantic_of(index: &search::SearchIndex) -> semantic::Semantic {
    #[cfg(test)]
    return semantic::Semantic::with_factory(
        index.semantic_stale(),
        Box::new(|| Ok(Box::new(merlit_semantic::fake::FakeEmbedder::new()))),
        Box::new(|| Ok(Box::new(merlit_semantic::rerank::fake::FakeReranker::new()))),
    );
    #[cfg(not(test))]
    semantic::Semantic::new(index.semantic_stale())
}

#[allow(clippy::too_many_arguments)]
fn router(
    root: PathBuf,
    machine: String,
    index: Arc<search::SearchIndex>,
    launcher: tasks::Launcher,
    ingest_launcher: tasks::Launcher,
    generator: tasks::Launcher,
    port: u16,
    link: Arc<link::Link>,
    log: Arc<log::Log>,
) -> Router {
    let keys = settings::keys(&root);
    let state = AppState {
        root: Arc::new(root),
        machine: Arc::new(machine),
        semantic: Arc::new(semantic_of(&index)),
        citegraph: Arc::default(),
        search: index,
        launcher: Arc::new(launcher),
        batch: Arc::new(Mutex::new(None)),
        generator: Arc::new(generator),
        ingest_launcher: Arc::new(ingest_launcher),
        ingest: Arc::new(Mutex::new(None)),
        write_lock: Arc::new(Mutex::new(())),
        maintenance: Arc::default(),
        log: log.clone(),
        remover: ingest::REMOVER,
        keys,
        net: settings::NET,
        word: Arc::default(),
    };
    Router::new()
        .route("/api/health", get(health))
        .route("/api/papers", get(list_papers))
        .route("/api/papers/{folder}", get(get_paper))
        .route("/api/papers/{folder}/meta", get(get_paper_meta).put(save_paper_meta))
        .route("/api/papers/{folder}/page", get(get_paper_page))
        .route("/api/papers/{folder}/text", get(get_paper_text))
        .route("/api/papers/{folder}/assets/{file}", get(get_paper_asset))
        .route("/api/papers/{folder}/digitised/{file}", get(figures::digitised))
        .route("/api/papers/{folder}/figures", get(figures::list))
        .route("/api/papers/{folder}/figures/open", post(figures::open))
        .route("/api/papers/{folder}/figures/import", post(figures::import))
        .route("/api/papers/{folder}/figures/verify", post(figures::verify))
        .route("/api/papers/{folder}/pdfcraft", post(open_in_pdfcraft))
        .route("/api/papers/{folder}/open", post(open_with))
        .route("/api/papers/{folder}/reveal", post(reveal_folder))
        .route("/api/authors", get(list_authors))
        .route("/api/authors/fetch", post(fetch_authors))
        .route("/api/authors/accept", post(accept_authors))
        .route("/api/authors/{name}", put(edit_author).delete(remove_author))
        .route("/api/tags", get(list_tags).post(add_tag))
        .route("/api/tags/{name}", put(edit_tag).delete(remove_tag))
        .route("/api/collections", get(collections::list).post(collections::create))
        .route("/api/collections/{id}", put(collections::change).delete(collections::delete))
        .route("/api/collections/{id}/papers/add", post(collections::add_papers))
        .route("/api/collections/{id}/papers/remove", post(collections::remove_papers))
        .route("/api/references", get(references::list).post(references::add))
        .route("/api/references/lookup", get(references::lookup))
        .route("/api/references/search", get(references::search))
        .route(
            "/api/references/import/preview",
            post(references::import_preview).layer(DefaultBodyLimit::max(references::IMPORT_FILE_MAX)),
        )
        .route(
            "/api/references/import",
            post(references::import).layer(DefaultBodyLimit::max(references::IMPORT_BODY_MAX)),
        )
        .route("/api/references/{key}", put(references::edit).delete(references::remove))
        .route("/api/viewers", get(list_viewers))
        .route("/api/search", get(search))
        .route("/api/semantic", get(semantic_search))
        .route("/api/related", get(related_papers))
        .route("/api/issues", get(list_issues))
        .route("/api/issues/{id}", get(get_issue))
        .route("/api/issues/{id}/ruling", post(save_ruling))
        .route("/api/issues/{id}/task", post(make_issue_task))
        .route("/api/issues/{id}/done", post(mark_issue_done))
        .route("/api/tasks/from-issues", post(make_issue_tasks))
        .route("/api/tasks", get(list_tasks))
        .route("/api/tasks/selection", put(save_selection))
        .route("/api/tasks/start", post(start_tasks))
        .route("/api/tasks/review", get(batch_review))
        .route("/api/tasks/review/file", get(batch_review_file))
        .route("/api/tasks/review/accept", post(accept_review))
        .route("/api/tasks/review/reject", post(reject_review))
        .route("/api/tasks/log", get(batch_log))
        .route("/api/ingest/scan", get(ingest_scan))
        .route("/api/ingest/upload", post(ingest_upload).layer(DefaultBodyLimit::max(ingest::MAX_UPLOAD_BYTES)))
        .route("/api/ingest/remove", post(ingest_remove))
        .route("/api/ingest/start", post(ingest_start))
        .route("/api/ingest/status", get(ingest_status))
        .route("/api/pdf/{folder}", get(get_pdf))
        .route("/api/settings", get(get_settings).put(save_settings))
        .route("/api/settings/data-root", put(save_data_root))
        .route("/api/settings/word", get(settings::word_pane).put(settings::set_word_pane))
        .route("/api/keys", get(list_keys))
        .route("/api/keys/{name}", put(set_key).delete(clear_key))
        .route("/api/crossref", get(crossref_status))
        .route("/api/crossref/mailto", put(set_crossref_mailto))
        .route("/api/crossref/test", post(crossref_test))
        .route("/api/openalex/test", post(openalex_test))
        .route("/api/maintenance", get(maintenance::list))
        .route("/api/maintenance/{command}", post(maintenance::start))
        .route("/api/log", get(log::list).post(log::add).layer(DefaultBodyLimit::max(log::BODY_MAX)))
        .fallback(static_handler)
        .with_state(state.clone())
        .merge(link::routes(link.clone()))
        .merge(confirm::routes(state, link.clone()))
        // Over every route above: what an agent's request may do. Other requests pass.
        .layer(axum::middleware::from_fn_with_state(link.clone(), link::agent_gate))
        .layer(axum::middleware::from_fn_with_state(link, link::note_agent))
        // Over the two above, so it sees what the gate refuses; under the guard, so a foreign page
        // fills nothing.
        .layer(axum::middleware::from_fn_with_state(log, log::layer))
        // Added last, so it runs first and covers every route above.
        .layer(axum::middleware::from_fn_with_state(port, guard_origin))
}

/// `Path::canonicalize` without the Windows verbatim prefix (`\\?\`).
pub fn canonicalize(path: &Path) -> std::io::Result<PathBuf> {
    path.canonicalize().map(|p| strip_verbatim(&p))
}

/// Remove a `\\?\` or `\\?\UNC\` prefix: `\\?\UNC\x\y` becomes `\\x\y`.
/// Other paths are returned unchanged.
pub fn strip_verbatim(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

/// Why [`start`] failed: what to tell the user, and the exit code of `merlit dashboard` (1: the
/// port could not be bound, 2: the Data root or an option is unusable).
#[derive(Debug)]
pub struct StartError {
    pub message: String,
    pub code: i32,
}

/// A Dashboard server that is bound and indexed but not yet serving: [`Started::serve`] runs it.
pub struct Started {
    /// The loopback address the server listens on.
    pub addr: SocketAddr,
    /// The Data root served, as the Dashboard names it.
    pub root: PathBuf,
    /// Files in the search index when it was built.
    pub indexed: usize,
    listener: tokio::net::TcpListener,
    router: Router,
    /// Keeps the search index following the files for as long as the server lives.
    _watch: Option<search::Watch>,
}

impl Started {
    /// Serve until the future is dropped (or the process ends).
    pub async fn serve(self) {
        axum::serve(self.listener, self.router).await.expect("server");
    }
}

/// `text` as a launcher; when it is the default one and `exe` is given, that program in place of
/// the `merlit` of PATH (a path may hold white space, which `Launcher::parse` splits on).
fn launcher_of(text: &str, default: &str, exe: Option<&Path>, flag: &str) -> Result<tasks::Launcher, StartError> {
    let parsed =
        tasks::Launcher::parse(text).ok_or_else(|| StartError { message: format!("{flag} is empty"), code: 2 })?;
    Ok(match exe {
        Some(exe) if text == default => {
            tasks::Launcher { program: exe.to_string_lossy().into_owned(), args: parsed.args }
        }
        _ => parsed,
    })
}

/// Bind the port and index the base: everything of `merlit dashboard` but serving. `data`: the
/// `--data` given, else MERLIT_DATA, else data_root of the User config. `exe`: the program that
/// the default launchers run in place of `merlit` from PATH (the app passes its own executable).
pub async fn start(data: Option<PathBuf>, args: &Args, exe: Option<&Path>) -> Result<Started, StartError> {
    let root = merlit_cli::dataroot::resolve(data.as_deref()).map_err(|message| StartError { message, code: 2 })?;
    let root = canonicalize(&root).unwrap_or(root);
    // Loopback only: no option for another host.
    let addr = SocketAddr::from(([127, 0, 0, 1], args.port));
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| StartError { message: format!("cannot bind {addr}: {e}"), code: 1 })?;
    // Index the base, then keep the index current while the server runs.
    let index = Arc::new(search::SearchIndex::build(&root));
    let indexed = index.file_count();
    let watch = match search::watch(index.clone()) {
        Ok(w) => Some(w),
        Err(e) => {
            eprintln!("file watcher not started, the search index will not follow changes: {e}");
            None
        }
    };
    let launcher = launcher_of(&args.launcher, LAUNCHER, exe, "--launcher")?;
    let ingest_launcher = launcher_of(&args.ingest_launcher, INGEST_LAUNCHER, exe, "--ingest-launcher")?;
    let generator = launcher_of(&args.generator, GENERATOR, exe, "--generator")?;
    let link = Arc::new(link::Link::new());
    let log = Arc::new(log::Log::new(Some(merlit_cli::dataroot::state_path(&root, "log/log.jsonl"))));
    let router = router(
        root.clone(),
        settings::machine_name(),
        index,
        launcher,
        ingest_launcher,
        generator,
        args.port,
        link,
        log,
    );
    Ok(Started { addr, root, indexed, listener, router, _watch: watch })
}

/// Serve the Dashboard until the process ends (`merlit dashboard`). `data`: the `--data` given,
/// else MERLIT_DATA, else data_root of the User config; exit 2 when there is none.
#[tokio::main]
pub async fn run(data: Option<PathBuf>, args: &Args) {
    let started = start(data, args, None).await.unwrap_or_else(|e| {
        eprintln!("{}", e.message);
        std::process::exit(e.code);
    });
    println!("Merlit dashboard on http://{} (Data root {})", started.addr, started.root.display());
    println!("indexed {} files", started.indexed);
    started.serve().await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use http_body_util::BodyExt;
    use merlit_cli::ingest::{state_dir as dash_dir, state_file as dash_file};
    use tower::ServiceExt;

    #[test]
    fn strip_verbatim_removes_the_prefix() {
        assert_eq!(strip_verbatim(Path::new(r"\\?\C:\DEV\x")), PathBuf::from(r"C:\DEV\x"));
        assert_eq!(strip_verbatim(Path::new(r"\\?\UNC\srv\share\x")), PathBuf::from(r"\\srv\share\x"));
        assert_eq!(strip_verbatim(Path::new(r"C:\DEV\x")), PathBuf::from(r"C:\DEV\x"));
        assert_eq!(strip_verbatim(Path::new("/some/root")), PathBuf::from("/some/root"));
    }

    #[test]
    fn default_launchers_run_the_given_program_and_the_others_stay() {
        let exe = Path::new(r"C:\Program Files\Merlit\merlit.exe");
        let l = launcher_of(LAUNCHER, LAUNCHER, Some(exe), "--launcher").unwrap();
        assert_eq!(
            (l.program.as_str(), l.args.as_slice()),
            (exe.to_str().unwrap(), ["tasks".to_string(), "run".to_string()].as_slice())
        );
        assert_eq!(launcher_of(LAUNCHER, LAUNCHER, None, "--launcher").unwrap().program, "merlit");
        assert_eq!(launcher_of("my-runner x", LAUNCHER, Some(exe), "--launcher").unwrap().program, "my-runner");
        let e = launcher_of("  ", LAUNCHER, None, "--generator").unwrap_err();
        assert_eq!((e.message.as_str(), e.code), ("--generator is empty", 2));
    }

    #[tokio::test]
    async fn start_reports_a_port_in_use_instead_of_exiting() {
        use clap::Parser;
        #[derive(clap::Parser)]
        struct Cli {
            #[command(flatten)]
            args: Args,
        }
        let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = held.local_addr().unwrap().port().to_string();
        let args = Cli::parse_from(["x", "--port", &port]).args;
        let e = start(Some(fixture("start-port")), &args, None).await.err().expect("the port is held");
        assert_eq!(e.code, 1);
        assert!(e.message.starts_with("cannot bind 127.0.0.1:"), "{}", e.message);
    }

    #[tokio::test]
    async fn health_returns_root() {
        let res = app(PathBuf::from("/some/root"))
            .oneshot(Request::get("/api/health").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let v: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(v["root"], "/some/root");
    }

    // scenario: dashboard/Every card is listed
    #[tokio::test]
    async fn papers_endpoint_lists_cards() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("tests/fixture");
        let n = std::fs::read_dir(root.join("papers"))
            .unwrap()
            .flatten()
            .filter(|e| e.path().join("card.md").is_file())
            .count();
        let res = app(root).oneshot(Request::get("/api/papers").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let v: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(v["papers"].as_array().unwrap().len(), n);
        assert!(v["errors"].as_array().unwrap().is_empty());
    }

    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    async fn call(router: Router, req: Request<Body>) -> (StatusCode, Vec<u8>, axum::http::HeaderMap) {
        let res = router.oneshot(req).await.unwrap();
        let status = res.status();
        let headers = res.headers().clone();
        let bytes = res.into_body().collect().await.unwrap().to_bytes().to_vec();
        (status, bytes, headers)
    }

    /// A repo with one paper (page markers 1 and 2) and one open issue citing p. 2.
    fn fixture(name: &str) -> PathBuf {
        let root = tmp(name);
        let p = root.join("papers/2099_T_p");
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(p.join("card.md"), "---\nkey: T_2099\ntitle: T\ntags: [flash]\n---\n").unwrap();
        std::fs::write(p.join("2099_T_p.lite.md"), "<!-- page 1 -->\n\nFirst.\n\n<!-- page 2 -->\n\nSecond.\n")
            .unwrap();
        std::fs::create_dir_all(root.join("issues")).unwrap();
        std::fs::write(
            root.join("issues/2026-01-01_x.md"),
            "---\nstatus: open\npaper: 2099_T_p\n---\n# Title\n\nSee PDF p. 2.\n",
        )
        .unwrap();
        std::fs::write(root.join("issues/README.md"), "# Issues\n").unwrap();
        root
    }

    // scenario: dashboard/Issue is shown with its passage
    // scenario: dashboard/Ruling is saved from the issue
    #[tokio::test]
    async fn issues_endpoints_list_show_and_rule() {
        let root = fixture("api-issues");
        let r = || app_with(root.clone());
        let (st, body, _) = call(r(), Request::get("/api/issues").body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::OK);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["issues"].as_array().unwrap().len(), 1);
        let i = &v["issues"][0];
        assert_eq!(i["status"], "open");
        assert_eq!(i["paper"], "2099_T_p");
        assert_eq!(i["title"], "Title");
        assert!(i["body"].as_str().unwrap().contains("PDF p. 2"));
        assert!(i["task"].is_null());

        let (st, body, _) = call(r(), Request::get("/api/issues/2026-01-01_x").body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::OK);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["context"]["page"], 2);
        assert_eq!(v["context"]["passage"], "Second.");
        assert_eq!(v["context"]["folder"], "2099_T_p");

        let (st, _, _) = call(r(), Request::get("/api/issues/nope").body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::NOT_FOUND);

        let rule = |text: &str| {
            Request::post("/api/issues/2026-01-01_x/ruling")
                .header("content-type", "application/json")
                .body(Body::from(json!({ "text": text }).to_string()))
                .unwrap()
        };
        let (st, _, _) = call(r(), rule("   ")).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        let (st, body, _) = call(r(), rule("Fix the card.")).await;
        assert_eq!(st, StatusCode::OK);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["issue"]["status"], "decided");
        let on_disk = std::fs::read_to_string(root.join("issues/2026-01-01_x.md")).unwrap();
        assert!(on_disk.contains("status: decided\n"));
        assert!(on_disk.contains("\n## Decision\n\n**Ruling (user, "));
        assert!(on_disk.ends_with("Fix the card.\n"));
        // a second ruling is refused
        let (st, _, _) = call(r(), rule("Again.")).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Card, text and PDF are shown
    // scenario: dashboard/Missing PDF or text is said
    #[tokio::test]
    async fn pdf_endpoint_streams_and_refuses() {
        let root = fixture("api-pdf-repo");
        let r = || app_with(root.clone());
        let get = |u: &str| Request::get(u).body(Body::empty()).unwrap();
        // the paper has no PDF yet
        let (st, _, _) = call(r(), get("/api/pdf/2099_T_p")).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let dir = root.join("papers/2099_T_p/not_to_use");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("2099_T_p.pdf"), b"%PDF-1.4 test").unwrap();
        // a file outside the paper folder that traversal would reach
        std::fs::write(root.join("papers/secret.pdf"), b"secret").unwrap();
        let (st, body, h) = call(r(), get("/api/pdf/2099_T_p")).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(body, b"%PDF-1.4 test");
        assert_eq!(h[header::CONTENT_TYPE], "application/pdf");
        assert_eq!(h[header::CONTENT_LENGTH], "13");
        for bad in
            ["/api/pdf/..", "/api/pdf/%2e%2e", "/api/pdf/..%2fsecret", "/api/pdf/..%5Csecret", "/api/pdf/unknown"]
        {
            let (st, body, _) = call(r(), get(bad)).await;
            assert_ne!(st, StatusCode::OK, "{bad}");
            assert_ne!(body, b"secret", "{bad}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Card, text and PDF are shown
    // scenario: dashboard/Missing PDF or text is said
    #[tokio::test]
    async fn text_and_asset_endpoints() {
        let root = fixture("api-text-repo");
        let assets = root.join("papers/2099_T_p/assets");
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::write(assets.join("img-0.jpeg"), b"jpg-bytes").unwrap();
        let r = || app_with(root.clone());
        let get = |u: &str| Request::get(u).body(Body::empty()).unwrap();
        let (st, body, _) = call(r(), get("/api/papers/2099_T_p/text")).await;
        assert_eq!(st, StatusCode::OK);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["file"], "2099_T_p.lite.md");
        assert!(v["text"].as_str().unwrap().contains("Second."));
        let (st, _, _) = call(r(), get("/api/papers/2099_T_p/text?si=true")).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let (st, body, h) = call(r(), get("/api/papers/2099_T_p/assets/img-0.jpeg")).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(body, b"jpg-bytes");
        assert_eq!(h[header::CONTENT_TYPE], "image/jpeg");
        for bad in [
            "/api/papers/2099_T_p/assets/..",
            "/api/papers/2099_T_p/assets/..%2fcard.md",
            "/api/papers/2099_T_p/assets/..%5Ccard.md",
            "/api/papers/2099_T_p/assets/%2e%2e",
            "/api/papers/2099_T_p/assets/img-9.jpeg",
            "/api/papers/..%2f2099_T_p/assets/img-0.jpeg",
            "/api/papers/../text",
        ] {
            let (st, _, _) = call(r(), get(bad)).await;
            assert_ne!(st, StatusCode::OK, "{bad}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Bad setting is refused
    #[tokio::test]
    async fn settings_endpoint_reads_validates_and_writes() {
        let root = fixture("api-settings-repo");
        let r = || app_with(root.clone());
        let (st, body, _) = call(r(), Request::get("/api/settings").body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::OK);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["machine"], TEST_MACHINE);
        assert!(v["settings"].get(merlit_cli::settings::RETIRED_KEY.0).is_none());
        let put = |b: Value| {
            Request::put("/api/settings")
                .header("content-type", "application/json")
                .body(Body::from(b.to_string()))
                .unwrap()
        };
        // a bad value is refused and nothing is written
        let (st, _, _) = call(r(), put(json!({"theme": "blue"}))).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(!settings::path(&root, TEST_MACHINE).exists());
        // a leftover retired key is ignored and not written back
        let retired = merlit_cli::settings::RETIRED_KEY.0;
        let (st, body, _) = call(r(), put(json!({ retired: "E:/old", "default_ocr_cap": 3 }))).await;
        assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        let s = settings::load(&root, TEST_MACHINE).unwrap();
        assert!(!std::fs::read_to_string(settings::path(&root, TEST_MACHINE)).unwrap().contains(retired));
        assert_eq!(s.default_ocr_cap, Some(3));
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Data root changes at the next start
    #[tokio::test]
    async fn the_settings_view_shows_the_data_root_and_can_change_it() {
        let root = fixture("api-data-root");
        let next = tmp("api-data-root-next");
        // the User config of this test is its own, not the shared one (this is the only test that reads or writes it)
        std::env::set_var(merlit_cli::dataroot::CONFIG_DIR_ENV, tmp("api-data-root-config"));
        let r = || app_with(root.clone());
        let put = |p: &str| {
            Request::put("/api/settings/data-root")
                .header("content-type", "application/json")
                .body(Body::from(json!({ "path": p }).to_string()))
                .unwrap()
        };
        let (st, body, _) = call(r(), Request::get("/api/settings").body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::OK);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["data_root"], root.display().to_string());
        assert!(v["config_file"].as_str().unwrap().ends_with("config.toml"));
        // not a folder: refused, the User config unchanged
        let before = merlit_cli::dataroot::config_data_root().unwrap();
        let missing = next.join("nope");
        let (st, body, _) = call(r(), put(&missing.display().to_string())).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{}", String::from_utf8_lossy(&body));
        assert_eq!(merlit_cli::dataroot::config_data_root().unwrap(), before);
        // a folder: written to the User config, shown back; this server keeps its root
        let (st, body, _) = call(r(), put(&next.display().to_string())).await;
        assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["config_data_root"], next.display().to_string());
        assert_eq!(v["data_root"], root.display().to_string());
        assert_eq!(merlit_cli::dataroot::config_data_root().unwrap(), Some(next.clone()));
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&next);
    }

    // scenario: dashboard/Bibliography links the base to itself
    #[tokio::test]
    async fn paper_endpoint_carries_citations() {
        let root = tmp("api-citations");
        for (f, k, d) in [("2099_A_a", "A_2099", "10.1000/aaa"), ("2099_B_b", "B_2099", "10.1000/bbb")] {
            let p = root.join("papers").join(f);
            std::fs::create_dir_all(p.join("assets")).unwrap();
            std::fs::write(
                p.join("card.md"),
                format!(
                    "---
key: {k}
title: Title of {k}
doi: {d}
---
"
                ),
            )
            .unwrap();
        }
        std::fs::write(
            root.join("papers/2099_B_b/assets/references.md"),
            "<a id=\"ref-1\"></a>**[1]** x [doi:10.1000/AAA](https://doi.org/10.1000/AAA)

<a id=\"ref-2\"></a>**[2]** self https://doi.org/10.1000/bbb
",
        )
        .unwrap();
        let get = |u: &str| Request::get(u).body(Body::empty()).unwrap();
        let (st, body, _) = call(app_with(root.clone()), get("/api/papers/2099_B_b")).await;
        assert_eq!(st, StatusCode::OK);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["citations"]["cites"], json!([{"n": 1, "key": "A_2099", "folder": "2099_A_a"}]));
        assert_eq!(v["citations"]["cited_by"], json!([]));
        let (_, body, _) = call(app_with(root.clone()), get("/api/papers/2099_A_a")).await;
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["citations"]["cited_by"], json!([{"key": "B_2099", "folder": "2099_B_b", "n": 1}]));
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Supplement is chosen
    // scenario: dashboard/PDF opens in a chosen viewer
    // scenario: dashboard/Viewer that is not set is refused
    // scenario: dashboard/Save keeps what it does not show
    #[tokio::test]
    async fn paper_view_endpoints() {
        let root = fixture("api-paper-repo");
        let r = || app_with(root.clone());
        let get = |u: &str| Request::get(u).body(Body::empty()).unwrap();
        let (st, body, _) = call(r(), get("/api/papers/2099_T_p")).await;
        assert_eq!(st, StatusCode::OK);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["paper"]["key"], "T_2099");
        assert_eq!(v["pages"], json!([1, 2]));
        assert!(v["si_file"].is_null());
        assert_eq!(v["citations"], json!({"cites": [], "cited_by": []}));
        let (st, body, _) = call(r(), get("/api/papers/2099_T_p/page?page=2")).await;
        assert_eq!(st, StatusCode::OK);
        assert!(String::from_utf8_lossy(&body).contains("Second."));
        let (st, _, _) = call(r(), get("/api/papers/2099_T_p/page?page=9")).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let (st, _, _) = call(r(), get("/api/papers/..")).await;
        assert_ne!(st, StatusCode::OK);
        // the supplement PDF is <folder>.si.pdf
        let dir = root.join("papers/2099_T_p/not_to_use");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("2099_T_p.si.pdf"), b"%PDF si").unwrap();
        let (st, body, _) = call(r(), get("/api/pdf/2099_T_p?si=true")).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(body, b"%PDF si");
        // PdfCraft not configured: a clear error, nothing started
        let post = Request::post("/api/papers/2099_T_p/pdfcraft")
            .header("content-type", "application/json")
            .body(Body::from("{}"))
            .unwrap();
        let (st, body, _) = call(r(), post).await;
        assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);
        assert!(String::from_utf8_lossy(&body).contains("PdfCraft"));
        // Open with: an unknown viewer is refused, nothing started
        let post = |b: &str| {
            Request::post("/api/papers/2099_T_p/open")
                .header("content-type", "application/json")
                .body(Body::from(b.to_string()))
                .unwrap()
        };
        let (st, _, _) = call(r(), post(r#"{"viewer":"Nope"}"#)).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        // a listed viewer opens the PDF and becomes last_viewer; a Settings save keeps it
        let exe = if cfg!(windows) {
            PathBuf::from(std::env::var("ComSpec").unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".into()))
        } else {
            PathBuf::from("/usr/bin/true") // macOS has no /bin/true
        };
        let mut s = settings::load(&root, TEST_MACHINE).unwrap();
        s.viewers = vec![settings::Viewer { name: "Shell".into(), exe: exe.display().to_string() }];
        settings::save(&root, TEST_MACHINE, &s).unwrap();
        // from here on an app that leaves the settings file as it is
        let r = || app_with(root.clone());
        let (st, body, _) = call(r(), get("/api/viewers")).await;
        assert_eq!(st, StatusCode::OK);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["last"], "pdfcraft");
        assert_eq!(v["viewers"].as_array().unwrap().len(), 3);
        let (st, body, _) = call(r(), post(r#"{"viewer":"Shell","si":true}"#)).await;
        assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        assert_eq!(settings::load(&root, TEST_MACHINE).unwrap().last_viewer(), Some("Shell"));
        // the viewer start is recorded, never run
        let log = std::fs::read_to_string(crate::figures::test_launch_log()).unwrap_or_default();
        assert!(log.lines().any(|l| l.starts_with(&format!("{}\t", exe.display()))), "{log}");
        let put = Request::put("/api/settings")
            .header("content-type", "application/json")
            .body(Body::from(
                serde_json::to_string(&json!({ "viewers": [{ "name": "Shell", "exe": exe.display().to_string() }] }))
                    .unwrap(),
            ))
            .unwrap();
        let (st, body, _) = call(r(), put).await;
        assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        assert_eq!(settings::load(&root, TEST_MACHINE).unwrap().last_viewer(), Some("Shell"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn pdfjs_is_vendored_and_served_as_javascript() {
        for f in ["/pdfjs/pdf.min.mjs", "/pdfjs/pdf.worker.min.mjs"] {
            let (st, body, h) = call(app_with(PathBuf::from(".")), Request::get(f).body(Body::empty()).unwrap()).await;
            assert_eq!(st, StatusCode::OK, "{f}");
            assert!(body.len() > 100_000, "{f}");
            let ct = h[header::CONTENT_TYPE].to_str().unwrap().to_string();
            assert!(ct.contains("javascript"), "{f}: {ct}");
        }
    }

    fn add_paper(root: &Path, folder: &str, key: &str, title: &str, text: &str) {
        let dir = root.join("papers").join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("card.md"),
            format!(
                "---
key: {key}
title: {title}
tags: [flash]
---

{title}
"
            ),
        )
        .unwrap();
        std::fs::write(
            dir.join(format!("{folder}.lite.md")),
            format!(
                "<!-- page 1 -->

{text}
"
            ),
        )
        .unwrap();
    }

    // scenario: dashboard/Papers are shown with their passages
    // scenario: dashboard/Word matching and reranking can be turned off
    // scenario: dashboard/Related papers are listed
    #[tokio::test]
    async fn semantic_and_related_endpoints_answer_with_the_dtos() {
        let root = fixture("api-semantic");
        add_paper(
            &root,
            "2099_A_oxygen",
            "A_2099",
            "Oxygen depletion in water",
            "Oxygen depletion in irradiated water.",
        );
        add_paper(
            &root,
            "2099_B_oxygen",
            "B_2099",
            "Oxygen depletion in tissue",
            "Oxygen depletion in irradiated tissue.",
        );
        add_paper(&root, "2099_C_pfas", "C_2099", "Fluorinated compounds", "Defluorination by hydrated electrons.");
        let app = app_with(root.clone());
        let get = |u: &str| Request::get(u).body(Body::empty()).unwrap();
        let (st, body, _) = call(app.clone(), get("/api/semantic?q=oxygen%20depletion&limit=2")).await;
        assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["hybrid"], false);
        assert_eq!(v["reranked"], true, "reranking is on by default");
        assert_eq!(v["query"], "oxygen depletion");
        let papers = v["papers"].as_array().unwrap();
        assert!(!papers.is_empty() && papers.len() <= 2);
        assert!(papers[0]["key"].is_string() && papers[0]["folder"].is_string() && papers[0]["passages"].is_array());
        let (st, body, _) = call(app.clone(), get("/api/semantic?q=oxygen&rerank=0")).await;
        assert_eq!(st, StatusCode::OK);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["reranked"], false);
        let (st, body, _) = call(app.clone(), get("/api/semantic?q=oxygen&hybrid=1")).await;
        assert_eq!(st, StatusCode::OK);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["hybrid"], true);
        let (st, body, _) = call(app.clone(), get("/api/related?key=A_2099")).await;
        assert_eq!(st, StatusCode::OK);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["key"], "A_2099");
        assert_eq!(v["papers"][0]["key"], "B_2099");
        assert!(v["papers"][0]["similarity"].is_number());
        let (st, _, _) = call(app.clone(), get("/api/related?key=Nobody_1")).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let (st, _, _) = call(app.clone(), get("/api/semantic")).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        let (st, _, _) = call(app, get("/api/related")).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Missing vectors say what to run
    #[tokio::test]
    async fn semantic_endpoint_refuses_a_cold_large_base_with_a_503() {
        let root = fixture("api-semantic-cold");
        for i in 0..=merlit_cli::mcp::semantic::COLD_BUILD_MAX_PAPERS {
            add_paper(&root, &format!("2099_P{i}_x"), &format!("P{i}_2099"), "Title", "Text.");
        }
        let app = app_with(root.clone());
        let (st, body, _) = call(app, Request::get("/api/semantic?q=title").body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert!(v["error"].as_str().unwrap().contains("merlit embed"));
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Text search lists passages
    #[tokio::test]
    async fn search_endpoint_finds_latex_written_text() {
        let root = fixture("api-search");
        std::fs::write(
            root.join("papers/2099_T_p/2099_T_p.lite.md"),
            "<!-- page 1 -->\n\nFirst.\n\n<!-- page 2 -->\n\nA 2 \\( \\mu \\) m foil.\n",
        )
        .unwrap();
        let r = || app_with(root.clone());
        let get = |u: &str| Request::get(u).body(Body::empty()).unwrap();
        let (st, body, _) = call(r(), get("/api/search?q=2%20%C2%B5m")).await;
        assert_eq!(st, StatusCode::OK);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["total"], 1);
        let h = &v["hits"][0];
        assert_eq!(h["file"], "papers/2099_T_p/2099_T_p.lite.md");
        assert_eq!(h["paper"], "2099_T_p");
        assert_eq!(h["page"], 2);
        assert_eq!(h["matched"], "2 \\( \\mu \\) m");
        // case-insensitive, and no q is an empty result, not an error
        let (_, body, _) = call(r(), get("/api/search?q=FIRST")).await;
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["hits"][0]["page"], 1);
        let (st, body, _) = call(r(), get("/api/search")).await;
        assert_eq!(st, StatusCode::OK);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["total"], 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    fn task_doc(status: &str, paper: &str, ocr: u32) -> String {
        format!("---\nstatus: {status}\npaper: {paper}\nallowed: [notes/*.md]\ndone: [merlit check]\nocr_pages: {ocr}\n---\nDo it.\n")
    }

    /// A temp git repo: tasks a (failed), b (running), c (done), plus a README.
    /// A Data root with three tasks (a failed, b running, c done) and an unrelated file.
    fn task_repo(name: &str) -> PathBuf {
        let root = tmp(name);
        std::fs::create_dir_all(root.join("tasks")).unwrap();
        std::fs::write(root.join("tasks/README.md"), "# Tasks\n").unwrap();
        std::fs::write(root.join("tasks/a.md"), task_doc("failed", "P_a", 0)).unwrap();
        std::fs::write(root.join("tasks/b.md"), task_doc("running", "P_b", 3)).unwrap();
        std::fs::write(root.join("tasks/c.md"), task_doc("done", "P_c", 12)).unwrap();
        std::fs::write(root.join("other.txt"), "one\n").unwrap();
        root
    }

    /// A stand-in for `merlit tasks run`: prints its arguments and its directory, waits, prints again.
    fn stub_launcher(name: &str) -> tasks::Launcher {
        stub_launcher_for(name, 4)
    }

    /// A launcher stub that logs, then stays alive `secs` seconds (long enough that a slow, loaded
    /// machine cannot make the "not waited for" tests finish it early).
    fn stub_launcher_for(name: &str, secs: u32) -> tasks::Launcher {
        let dir = tmp(name);
        let script = dir.join("stub.py");
        std::fs::write(
            &script,
            format!("import os, sys, time\nprint('stub args:', ' '.join(sys.argv[1:]), flush=True)\nprint('stub cwd:', os.path.basename(os.getcwd()), flush=True)\ntime.sleep({secs})\nprint('stub finished', flush=True)\n"),
        )
        .unwrap();
        tasks::Launcher { program: "python".into(), args: vec![script.display().to_string()] }
    }

    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let (src, dst) = (e.path(), to.join(e.file_name()));
            if src.is_dir() {
                if e.file_name() != "__pycache__" {
                    copy_dir(&src, &dst);
                }
            } else {
                std::fs::copy(&src, &dst).unwrap();
            }
        }
    }

    /// A `merlit build` step that fails (exit 3) and writes nothing.
    fn failing_build(_: &Path, _: &[String], _: &mut dyn std::io::Write) -> u8 {
        3
    }

    /// A temp copy of the test fixture base.
    fn meta_fixture(name: &str) -> PathBuf {
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
        let root = tmp(name);
        copy_dir(&repo.join("tests/fixture"), &root);
        root
    }

    /// `merlit check` on a temp base, in-process: whether it passes, and its errors.
    fn base_check(root: &Path) -> (bool, String) {
        let report = merlit_cli::check::check(root);
        (report.errors.is_empty(), report.errors.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n"))
    }

    fn put_meta(body: Value) -> Request<Body> {
        Request::put("/api/papers/2099_Testauthor_synthetic_paper/meta")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    }

    // scenario: dashboard/Bad values are refused by field
    // scenario: dashboard/Save changes only the edited fields
    // scenario: dashboard/Key that no longer fits is warned about
    #[tokio::test]
    async fn card_meta_is_read_validated_saved_and_rebuilt() {
        let root = meta_fixture("meta-save");
        let card = root.join("papers/2099_Testauthor_synthetic_paper/card.md");
        let before = std::fs::read(&card).unwrap();
        let r = || app(root.clone());

        let (st, body, _) =
            call(r(), Request::get("/api/papers/2099_Testauthor_synthetic_paper/meta").body(Body::empty()).unwrap())
                .await;
        assert_eq!(st, StatusCode::OK);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["key"], "Testauthor_2099");
        assert_eq!(v["fields"]["added"], "2026-11-23");
        assert!(v["tags"].as_array().unwrap().iter().any(|t| t == "kinetics"));
        let (st, _, _) = call(r(), Request::get("/api/papers/nope/meta").body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::NOT_FOUND);

        // invalid values: 422 per field, nothing written
        let (st, body, _) = call(r(), put_meta(json!({ "topic": "FLASH", "tags": ["notatag"], "key": "X_1" }))).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        let v: Value = serde_json::from_slice(&body).unwrap();
        for f in ["topic", "tags", "key"] {
            assert!(v["problems"][f].is_string(), "{f}");
        }
        assert_eq!(std::fs::read(&card).unwrap(), before);

        // a valid save rewrites the card and rebuilds INDEX.md and library.bib
        let (st, body, _) = call(
            r(),
            put_meta(
                json!({ "tags": ["flash", "kinetics"], "journal": "J. Fixt.", "added": "2026-11-20", "year": "2098" }),
            ),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert!(v["key_warning"].as_str().unwrap().contains("2098"));
        let text = std::fs::read_to_string(&card).unwrap();
        assert!(text.contains("tags: [flash, kinetics]\n") && text.contains("journal: \"J. Fixt.\"\n"));
        assert!(text.contains("added: 2026-11-20\n") && text.contains("key: Testauthor_2099\n"));
        let index = std::fs::read_to_string(root.join("INDEX.md")).unwrap();
        assert!(index.contains("kinetics"));
        let bib = std::fs::read_to_string(root.join("library.bib")).unwrap();
        assert!(bib.contains("{J. Fixt.}") && bib.contains("{2098}"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// An authors edit also rebuilds the authors tables of records.sql; other edits leave them alone.
    // scenario: dashboard/Author change updates the database
    #[tokio::test]
    async fn card_meta_authors_edit_rebuilds_the_database() {
        let root = meta_fixture("meta-authors-db");
        let (st, body, _) = call(app(root.clone()), put_meta(json!({ "tags": ["flash"] }))).await;
        assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        assert!(!root.join("records.sql").exists());
        let (st, body, _) =
            call(app(root.clone()), put_meta(json!({ "authors": ["Testauthor A.", "Newcomer N."] }))).await;
        assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        let sql = std::fs::read_to_string(root.join("records.sql")).unwrap();
        assert!(
            sql.contains(
                "INSERT INTO paper_authors (paper, author, position) VALUES ('Testauthor_2099', 'Newcomer N.', 2);"
            ),
            "{sql}"
        );
        assert!(root.join("records.sqlite").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Card or tag edit during an Ingest run is refused
    #[tokio::test]
    async fn card_meta_save_is_refused_while_an_ingest_run_is_live() {
        let root = meta_fixture("meta-lock");
        std::fs::create_dir_all(dash_dir(&root)).unwrap();
        std::fs::write(dash_file(&root, "ingest.lock"), "").unwrap();
        let (st, _, _) = call(app(root.clone()), put_meta(json!({ "tags": ["flash"] }))).await;
        assert_eq!(st, StatusCode::CONFLICT);
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Failed save puts the card back
    #[tokio::test]
    async fn card_meta_failed_rebuild_puts_the_card_back() {
        let root = meta_fixture("meta-fail");
        cardmeta::stub_build(&root, failing_build);
        let card = root.join("papers/2099_Testauthor_synthetic_paper/card.md");
        let before = std::fs::read(&card).unwrap();
        let (st, body, _) = call(app(root.clone()), put_meta(json!({ "tags": ["flash"] }))).await;
        assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(String::from_utf8_lossy(&body).contains("put back"));
        assert_eq!(std::fs::read(&card).unwrap(), before);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Most rebuilds at work at once, and how many ran, for `slow_build`.
    static BUILDS: std::sync::Mutex<(usize, usize, usize)> = std::sync::Mutex::new((0, 0, 0)); // (active, most, total)

    /// A `merlit build` step that takes a while, so that two saves overlap unless one waits.
    fn slow_build(_: &Path, _: &[String], _: &mut dyn std::io::Write) -> u8 {
        {
            let mut b = BUILDS.lock().unwrap();
            *b = (b.0 + 1, b.1.max(b.0 + 1), b.2 + 1);
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
        BUILDS.lock().unwrap().0 -= 1;
        0
    }

    // scenario: dashboard/Saves are applied one after the other
    #[tokio::test]
    async fn two_saves_at_the_same_time_are_both_kept() {
        let root = meta_fixture("meta-two-saves");
        cardmeta::stub_build(&root, slow_build);
        let app = app(root.clone());
        let ((one, a, _), (two, b, _)) = tokio::join!(
            call(app.clone(), put_meta(json!({ "journal": "J. One" }))),
            call(app.clone(), put_meta(json!({ "tags": ["flash"] }))),
        );
        assert_eq!(one, StatusCode::OK, "{}", String::from_utf8_lossy(&a));
        assert_eq!(two, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
        let card = std::fs::read_to_string(root.join("papers/2099_Testauthor_synthetic_paper/card.md")).unwrap();
        assert!(card.contains("journal: \"J. One\"\n") && card.contains("tags: [flash]\n"), "{card}");
        // the second save waited for the rebuild of the first
        let (_, most, total) = *BUILDS.lock().unwrap();
        assert!(total >= 2, "{total}");
        assert_eq!(most, 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The meta fixture plus a second card (a comment on its tags line, CRLF line ends) and a third.
    fn tags_fixture(name: &str) -> PathBuf {
        let root = meta_fixture(name);
        let dir = root.join("papers/2098_Otherauthor_second_paper");
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        let card = "---\r\nkey: Otherauthor_2098\r\ntitle: \"A second paper\"\r\nauthors: [Otherauthor A.]\r\nyear: 2098\r\nadded: 2026-11-24\r\ndoi: 10.0000/fixture.2098.001\r\ntags: [pfas, flash]   # keep me\r\ntype: article\r\n---\r\n\r\n## One-line summary\r\nSecond.\r\n";
        std::fs::write(dir.join("card.md"), card).unwrap();
        std::fs::write(dir.join("2098_Otherauthor_second_paper.lite.md"), "<!-- page 1 -->\nText.\n").unwrap();
        // a third card whose only tag is `thesis`
        let dir = root.join("papers/2097_Third_third_paper");
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        let card = "---\nkey: Third_2097\ntitle: \"A third paper\"\nauthors: [Third A.]\nyear: 2097\nadded: 2026-11-24\ndoi: 10.0000/fixture.2097.001\ntags: [thesis]\ntype: thesis\n---\n\nThird.\n";
        std::fs::write(dir.join("card.md"), card).unwrap();
        std::fs::write(dir.join("2097_Third_third_paper.lite.md"), "<!-- page 1 -->\nText.\n").unwrap();
        root
    }

    fn tag_req(method: &str, url: &str, body: Option<Value>) -> Request<Body> {
        let b = Request::builder().method(method).uri(url);
        match body {
            Some(v) => b.header("content-type", "application/json").body(Body::from(v.to_string())).unwrap(),
            None => b.body(Body::empty()).unwrap(),
        }
    }

    const FIRST: &str = "papers/2099_Testauthor_synthetic_paper/card.md";
    const SECOND: &str = "papers/2098_Otherauthor_second_paper/card.md";
    const THIRD: &str = "papers/2097_Third_third_paper/card.md";

    fn read(root: &Path, rel: &str) -> String {
        std::fs::read_to_string(root.join(rel)).unwrap()
    }

    // scenario: authors/Names are listed with their papers
    #[tokio::test]
    async fn authors_are_listed_with_full_names_and_papers() {
        let root = tags_fixture("authors-list");
        let v = get_json(app(root.clone()), "/api/authors").await;
        let a = v["authors"].as_array().unwrap();
        let find = |n: &str| a.iter().find(|x| x["name"] == n).unwrap_or_else(|| panic!("{n} in {v}"));
        let t = find("Testauthor A.");
        assert_eq!(t["count"], 1);
        assert_eq!(t["papers"][0]["key"], "Testauthor_2099");
        assert_eq!(t["papers"][0]["folder"], "2099_Testauthor_synthetic_paper");
        // no bib entry for the extra cards: no full name
        assert!(find("Otherauthor A.")["full_name"].is_null());
        assert_eq!(find("Third A.")["count"], 1);
        // the list endpoint also carries each paper's authors
        let p = get_json(app(root.clone()), "/api/papers").await;
        assert!(p["papers"].as_array().unwrap().iter().any(|x| x["authors"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n == "Third A.")));
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Tags are listed with their cards
    // scenario: dashboard/Tag is added or described
    // scenario: dashboard/Bad tag is refused
    #[tokio::test]
    async fn tags_are_listed_with_their_cards_then_added_and_described() {
        let root = tags_fixture("tags-add");
        let r = || app(root.clone());
        let v = get_json(r(), "/api/tags").await;
        let flash = v["tags"].as_array().unwrap().iter().find(|t| t["name"] == "flash").unwrap();
        assert_eq!(flash["count"], 2);
        assert_eq!(flash["description"], "");
        let folders: Vec<&str> =
            flash["cards"].as_array().unwrap().iter().map(|c| c["folder"].as_str().unwrap()).collect();
        assert_eq!(folders, ["2098_Otherauthor_second_paper", "2099_Testauthor_synthetic_paper"]);
        assert_eq!(flash["cards"][1]["key"], "Testauthor_2099");
        let before = read(&root, "tags.toml");

        // refused: a duplicate, a name that is not kebab-case, a missing name, a multi-line description
        for (body, want) in [
            (json!({ "name": "flash" }), StatusCode::CONFLICT),
            (json!({ "name": "Not_Kebab" }), StatusCode::UNPROCESSABLE_ENTITY),
            (json!({ "name": "a--b" }), StatusCode::UNPROCESSABLE_ENTITY),
            (json!({ "description": "x" }), StatusCode::UNPROCESSABLE_ENTITY),
            (json!({ "name": "ok-name", "description": "two\nlines" }), StatusCode::UNPROCESSABLE_ENTITY),
        ] {
            let (st, b, _) = call(r(), tag_req("POST", "/api/tags", Some(body.clone()))).await;
            assert_eq!(st, want, "{body}: {}", String::from_utf8_lossy(&b));
        }
        assert_eq!(read(&root, "tags.toml"), before);

        // add: appended in list order, header kept, description escaped
        let (st, b, _) = call(
            r(),
            tag_req("POST", "/api/tags", Some(json!({ "name": "new-tag", "description": "A \"quoted\" \\ one" }))),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED, "{}", String::from_utf8_lossy(&b));
        let text = read(&root, "tags.toml");
        assert!(text.starts_with("# The tag list:"));
        assert!(text.ends_with("thesis = \"\"\nnew-tag = \"A \\\"quoted\\\" \\\\ one\"\n"), "{text}");
        let v: Value = serde_json::from_slice(&b).unwrap();
        assert_eq!(v["tags"].as_array().unwrap().last().unwrap()["name"], "new-tag");
        assert_eq!(v["changed"].as_array().unwrap().len(), 0);

        // describe: only the description changes, the cards are untouched
        let cards = [read(&root, FIRST), read(&root, SECOND), read(&root, THIRD)];
        let (st, _, _) =
            call(r(), tag_req("PUT", "/api/tags/flash", Some(json!({ "description": "FLASH effect" })))).await;
        assert_eq!(st, StatusCode::OK);
        assert!(read(&root, "tags.toml").contains("flash = \"FLASH effect\"\npfas = \"\"\n"));
        assert_eq!([read(&root, FIRST), read(&root, SECOND), read(&root, THIRD)], cards);
        let (st, _, _) = call(r(), tag_req("PUT", "/api/tags/nope", Some(json!({ "description": "x" })))).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let v = get_json(r(), "/api/tags").await;
        assert_eq!(v["tags"][0]["description"], "FLASH effect");
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Rename reaches every card
    // scenario: dashboard/Bad tag is refused
    #[tokio::test]
    async fn a_rename_rewrites_the_tags_line_of_every_card_and_refuses_an_existing_name() {
        let root = tags_fixture("tags-rename");
        let r = || app(root.clone());
        let (first, second, third) = (read(&root, FIRST), read(&root, SECOND), read(&root, THIRD));

        let (st, _, _) = call(r(), tag_req("PUT", "/api/tags/flash", Some(json!({ "name": "pfas" })))).await;
        assert_eq!(st, StatusCode::CONFLICT);
        let (st, _, _) = call(r(), tag_req("PUT", "/api/tags/flash", Some(json!({ "name": "Bad_Name" })))).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            [read(&root, FIRST), read(&root, SECOND), read(&root, THIRD)],
            [first.clone(), second.clone(), third.clone()]
        );

        let (st, b, _) =
            call(r(), tag_req("PUT", "/api/tags/flash", Some(json!({ "name": "flash-rt", "description": "renamed" }))))
                .await;
        assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
        let v: Value = serde_json::from_slice(&b).unwrap();
        assert_eq!(v["changed"].as_array().unwrap().len(), 2);
        // only the tags line changed; the comment and the CRLF line ends are kept
        assert_eq!(
            read(&root, FIRST),
            first.replace("tags: [flash, radiolysis, review]", "tags: [flash-rt, radiolysis, review]")
        );
        assert_eq!(
            read(&root, SECOND),
            second.replace("tags: [pfas, flash]   # keep me", "tags: [pfas, flash-rt]   # keep me")
        );
        assert_eq!(read(&root, THIRD), third);
        // the tag keeps its place in the list, with its new description
        let toml = read(&root, "tags.toml");
        assert!(toml.contains("flash-rt = \"renamed\"\npfas = \"\"\n") && !toml.contains("\nflash = "));
        assert!(read(&root, "INDEX.md").contains("flash-rt"));
        let v = get_json(r(), "/api/tags").await;
        assert_eq!(v["tags"][0]["name"], "flash-rt");
        assert_eq!(v["tags"][0]["count"], 2);
        // a rename to the same name changes no card
        let (st, b, _) = call(r(), tag_req("PUT", "/api/tags/flash-rt", Some(json!({ "name": "flash-rt" })))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(serde_json::from_slice::<Value>(&b).unwrap()["changed"].as_array().unwrap().len(), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Removal reaches every card
    // scenario: dashboard/Removal that breaks the base is refused
    #[tokio::test]
    async fn a_removal_strips_the_tag_from_every_card_and_from_the_list() {
        let root = tags_fixture("tags-remove");
        let r = || app(root.clone());
        let (first, second) = (read(&root, FIRST), read(&root, SECOND));
        let (st, _, _) = call(r(), tag_req("DELETE", "/api/tags/nope", None)).await;
        assert_eq!(st, StatusCode::NOT_FOUND);

        let (st, b, _) = call(r(), tag_req("DELETE", "/api/tags/flash", None)).await;
        assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
        let v: Value = serde_json::from_slice(&b).unwrap();
        assert_eq!(v["changed"].as_array().unwrap().len(), 2);
        assert_eq!(
            read(&root, FIRST),
            first.replace("tags: [flash, radiolysis, review]", "tags: [radiolysis, review]")
        );
        assert_eq!(read(&root, SECOND), second.replace("tags: [pfas, flash]   # keep me", "tags: [pfas]   # keep me"));
        assert!(!read(&root, "tags.toml").contains("flash"));
        assert!(!v["tags"].as_array().unwrap().iter().any(|t| t["name"] == "flash"));

        // a removal that would leave a card with no tag is refused, nothing is written
        let files = ["tags.toml", FIRST, SECOND, THIRD, "INDEX.md", "library.bib"];
        let before: Vec<String> = files.iter().map(|f| read(&root, f)).collect();
        let (st, b, _) = call(r(), tag_req("DELETE", "/api/tags/thesis", None)).await;
        let text = String::from_utf8_lossy(&b).to_string();
        assert_eq!(st, StatusCode::CONFLICT, "{text}");
        assert!(text.contains("Third_2097"), "{text}");
        let after: Vec<String> = files.iter().map(|f| read(&root, f)).collect();
        assert_eq!(before, after);
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Unreadable tag list is never overwritten
    // scenario: dashboard/Removal that breaks the base is refused
    #[tokio::test]
    async fn a_malformed_tags_toml_refuses_every_write_and_stays_unchanged() {
        let root = tags_fixture("tags-strict");
        let path = root.join("tags.toml");
        std::fs::write(
            &path,
            "[tags]
flash = \"ok\"
Bad_Name = \"x\"
broken = 3
",
        )
        .unwrap();
        let before = std::fs::read(&path).unwrap();
        let body = serde_json::json!({"name": "new-tag", "description": "d"});
        let (st, b, _) = call(app(root.clone()), tag_req("POST", "/api/tags", Some(body))).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{}", String::from_utf8_lossy(&b));
        let (st, _, _) = call(app(root.clone()), tag_req("DELETE", "/api/tags/flash", None)).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(std::fs::read(&path).unwrap(), before);
        std::fs::write(&path, "not [valid toml").unwrap();
        let before = std::fs::read(&path).unwrap();
        let body = serde_json::json!({"name": "new-tag", "description": "d"});
        let (st, _, _) = call(app(root.clone()), tag_req("POST", "/api/tags", Some(body))).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(std::fs::read(&path).unwrap(), before);
        // the last tag of the list cannot be removed
        std::fs::write(
            &path,
            "[tags]
flash = \"only\"
",
        )
        .unwrap();
        let before = std::fs::read(&path).unwrap();
        let (st, _, _) = call(app(root.clone()), tag_req("DELETE", "/api/tags/flash", None)).await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Failed tag edit is undone
    #[tokio::test]
    async fn a_failed_rebuild_puts_tags_toml_the_cards_and_the_index_back() {
        let root = tags_fixture("tags-fail");
        let files = ["tags.toml", FIRST, SECOND, THIRD, "INDEX.md", "library.bib"];
        let before: Vec<String> = files.iter().map(|f| read(&root, f)).collect();
        cardmeta::stub_build(&root, failing_build);
        for (method, url, body) in [
            ("PUT", "/api/tags/flash", Some(json!({ "name": "flash-rt" }))),
            ("DELETE", "/api/tags/flash", None),
            ("POST", "/api/tags", Some(json!({ "name": "new-tag" }))),
            ("PUT", "/api/tags/flash", Some(json!({ "description": "d" }))),
        ] {
            let (st, b, _) = call(app(root.clone()), tag_req(method, url, body)).await;
            assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR, "{method} {url}");
            assert!(String::from_utf8_lossy(&b).contains("put back"));
            let after: Vec<String> = files.iter().map(|f| read(&root, f)).collect();
            assert_eq!(after, before, "{method} {url}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Card or tag edit during an Ingest run is refused
    #[tokio::test]
    async fn tag_edits_are_refused_while_an_ingest_run_is_live() {
        let root = tags_fixture("tags-lock");
        std::fs::create_dir_all(dash_dir(&root)).unwrap();
        std::fs::write(dash_file(&root, "ingest.lock"), "").unwrap();
        let before = read(&root, "tags.toml");
        let (st, _, _) = call(app(root.clone()), tag_req("DELETE", "/api/tags/flash", None)).await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(read(&root, "tags.toml"), before);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A rename done through the API leaves a base that `merlit check` accepts (run on the temp copy).
    // scenario: dashboard/Rename reaches every card
    #[tokio::test]
    async fn check_passes_after_a_rename() {
        let root = tags_fixture("tags-check");
        let check = base_check;
        for what in ["index", "bib"] {
            assert_eq!(
                merlit_cli::build::run_step(&root, &[what.to_string()], &mut Vec::new()),
                0,
                "merlit build {what}"
            );
        }
        let (ok, text) = check(&root);
        assert!(ok, "the check fails on the fixture before the rename: {text}");
        let (st, _, _) =
            call(app(root.clone()), tag_req("PUT", "/api/tags/flash", Some(json!({ "name": "flash-rt" })))).await;
        assert_eq!(st, StatusCode::OK);
        let (ok, text) = check(&root);
        assert!(ok, "{text}");
        // a removal that would leave a card without tags is refused, so the check still passes
        let (st, _, _) = call(app(root.clone()), tag_req("DELETE", "/api/tags/thesis", None)).await;
        assert_eq!(st, StatusCode::CONFLICT);
        let (ok, text) = check(&root);
        assert!(ok, "{text}");
        let _ = std::fs::remove_dir_all(&root);
    }
    // ---- authors: details, rename, merge, delete, fetch, accept ----

    /// The tags fixture with the second card's `authors:` line carrying a comment.
    fn authors_fixture(name: &str) -> PathBuf {
        let root = tags_fixture(name);
        let second = read(&root, SECOND);
        std::fs::write(
            root.join(SECOND),
            second.replace("authors: [Otherauthor A.]", "authors: [Otherauthor A.]   # keep me"),
        )
        .unwrap();
        root
    }

    /// Every file an authors write may touch, as bytes (None when absent).
    fn snapshot(root: &Path) -> Vec<Option<Vec<u8>>> {
        ["authors.toml", FIRST, SECOND, THIRD, "INDEX.md", "library.bib", "records.sql", "records.sqlite"]
            .iter()
            .map(|f| std::fs::read(root.join(f)).ok())
            .collect()
    }

    fn author<'a>(v: &'a Value, name: &str) -> &'a Value {
        v["authors"].as_array().unwrap().iter().find(|a| a["name"] == name).unwrap_or_else(|| panic!("{name} in {v}"))
    }

    fn has_author(v: &Value, name: &str) -> bool {
        v["authors"].as_array().unwrap().iter().any(|a| a["name"] == name)
    }

    async fn send(root: &Path, method: &str, url: &str, body: Option<Value>) -> (StatusCode, Value) {
        let (st, b, _) = call(app(root.to_path_buf()), tag_req(method, url, body)).await;
        let v = serde_json::from_slice(&b).unwrap_or(Value::Null);
        (st, v)
    }

    const ORCID_A: &str = "0000-0002-1825-0097";
    const ORCID_B: &str = "0000-0002-1694-233X";

    /// A `merlit build` step that logs its sub-command to `<root>/build-calls.log`, then runs.
    fn logging_build(root: &Path, args: &[String], out: &mut dyn std::io::Write) -> u8 {
        let mut log = std::fs::OpenOptions::new().create(true).append(true).open(root.join("build-calls.log")).unwrap();
        std::io::Write::write_all(&mut log, format!("{}\n", args[0]).as_bytes()).unwrap();
        merlit_cli::build::run_step(root, args, out)
    }

    /// Make the server's `merlit build` steps (not `db`) log their sub-command; the log's path.
    fn log_build_calls(root: &Path) -> PathBuf {
        cardmeta::stub_build(root, logging_build);
        root.join("build-calls.log")
    }

    fn calls(log: &Path) -> Vec<String> {
        std::fs::read_to_string(log).unwrap_or_default().lines().map(str::to_string).collect()
    }

    // scenario: authors/Bad values are refused naming the field
    // scenario: authors/Save sets the source and rebuilds the database only
    #[tokio::test]
    async fn author_details_are_validated_saved_and_only_the_database_is_rebuilt() {
        let root = authors_fixture("authors-save");
        let log = log_build_calls(&root);
        let url = "/api/authors/Testauthor%20A.";
        // a bad ORCID checksum, a bad ORCID shape, a bad e-mail: 400 with the field, nothing written
        let before = snapshot(&root);
        for (body, field, word) in [
            (json!({ "orcid": "0000-0002-1825-0098" }), "orcid", "checksum"),
            (json!({ "orcid": "1234" }), "orcid", "form"),
            (json!({ "email": "not-an-email" }), "email", "local@domain.tld"),
            (json!({ "affiliation": "two\nlines" }), "affiliation", "one line"),
        ] {
            let (st, v) = send(&root, "PUT", url, Some(body)).await;
            assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
            assert!(v["problems"][field].as_str().unwrap().contains(word), "{v}");
        }
        let (st, _) = send(&root, "PUT", url, Some(json!({ "colour": "red" }))).await;
        assert!(st.is_client_error());
        let (st, _) = send(&root, "PUT", "/api/authors/Nobody%20N.", Some(json!({ "email": "n@x.org" }))).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        assert_eq!(snapshot(&root), before);
        assert!(calls(&log).is_empty());

        // a valid save: the ORCID and affiliation get the source `manual`; only `db` is rebuilt
        let (st, v) = send(
            &root,
            "PUT",
            url,
            Some(json!({ "orcid": ORCID_A.to_lowercase(), "affiliation": " Univ. Test, FR ", "email": "t@x.org", "full_name": "Testauthor, Alice" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{v}");
        let a = &v["author"];
        assert_eq!(a["name"], "Testauthor A.");
        assert_eq!((a["orcid"].as_str(), a["orcid_source"].as_str()), (Some(ORCID_A), Some("manual")));
        assert_eq!(
            (a["affiliation"].as_str(), a["affiliation_source"].as_str()),
            (Some("Univ. Test, FR"), Some("manual"))
        );
        assert_eq!(
            (a["email"].as_str(), a["full_name"].as_str(), a["used"].as_bool()),
            (Some("t@x.org"), Some("Testauthor, Alice"), Some(true))
        );
        assert_eq!(v["changed"], json!([]));
        // only `db` runs (`merlit build db`): no index or bib step, records.sql is written
        assert!(calls(&log).is_empty());
        let toml = read(&root, "authors.toml");
        assert!(toml.ends_with(&format!(
            "\n[\"Testauthor A.\"]\nfull_name = \"Testauthor, Alice\"\norcid = \"{ORCID_A}\"\norcid_source = \"manual\"\naffiliation = \"Univ. Test, FR\"\naffiliation_source = \"manual\"\nemail = \"t@x.org\"\n"
        )), "{toml}");
        let sql = read(&root, "records.sql");
        assert!(
            sql.contains(&format!(
                "VALUES ('Testauthor A.', 'Testauthor, Alice', '{ORCID_A}', 'Univ. Test, FR', 't@x.org');"
            )),
            "{sql}"
        );
        // the cards, INDEX.md and library.bib are untouched
        assert_eq!(snapshot(&root)[1..6], before[1..6]);
        let v = get_json(app(root.clone()), "/api/authors").await;
        assert_eq!(author(&v, "Testauthor A.")["orcid"], ORCID_A);

        // saving the same values again changes nothing (the source stays), not even a rebuild
        std::fs::remove_file(root.join("records.sql")).unwrap();
        let (st, v) = send(
            &root,
            "PUT",
            url,
            Some(json!({ "orcid": ORCID_A, "affiliation": "Univ. Test, FR", "full_name": "Testauthor, Alice" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(v["author"]["orcid_source"], "manual");
        assert!(calls(&log).is_empty());
        assert!(!root.join("records.sql").exists(), "no rebuild");

        // a value of authors.toml that fetch wrote keeps its source until the user changes it
        std::fs::write(
            root.join("authors.toml"),
            toml.replace("orcid_source = \"manual\"", "orcid_source = \"crossref\"")
                .replace("affiliation_source = \"manual\"", "affiliation_source = \"openalex\""),
        )
        .unwrap();
        let (_, v) = send(&root, "PUT", url, Some(json!({ "orcid": ORCID_A, "email": "new@x.org" }))).await;
        assert_eq!(
            (v["author"]["orcid_source"].as_str(), v["author"]["affiliation_source"].as_str()),
            (Some("crossref"), Some("openalex"))
        );
        let (_, v) = send(&root, "PUT", url, Some(json!({ "orcid": ORCID_B, "affiliation": "Elsewhere" }))).await;
        assert_eq!(
            (v["author"]["orcid_source"].as_str(), v["author"]["affiliation_source"].as_str()),
            (Some("manual"), Some("manual"))
        );

        // clearing everything drops the entry; the author is still listed from its card
        let (st, v) =
            send(&root, "PUT", url, Some(json!({ "full_name": "", "orcid": "", "affiliation": "", "email": "" })))
                .await;
        assert_eq!(st, StatusCode::OK);
        assert!(
            v["author"]["orcid"].is_null()
                && v["author"]["orcid_source"].is_null()
                && v["author"]["full_name"].is_null()
        );
        assert!(!read(&root, "authors.toml").contains("Testauthor"));
        assert!(has_author(&v, "Testauthor A."));
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: authors/Rename rewrites each card
    #[tokio::test]
    async fn a_rename_rewrites_the_authors_line_of_every_card_and_moves_the_entry() {
        let root = authors_fixture("authors-rename");
        let log = log_build_calls(&root);
        std::fs::write(
            root.join("authors.toml"),
            format!("[\"Otherauthor A.\"]\norcid = \"{ORCID_A}\"\norcid_source = \"crossref\"\n"),
        )
        .unwrap();
        let (first, second, third) = (read(&root, FIRST), read(&root, SECOND), read(&root, THIRD));
        // a name that cannot sit in an authors line is refused
        let (st, v) = send(&root, "PUT", "/api/authors/Otherauthor%20A.", Some(json!({ "name": "Bad, Name" }))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        assert!(v["problems"]["name"].is_string());

        let (st, v) = send(
            &root,
            "PUT",
            "/api/authors/Otherauthor%20A.",
            Some(json!({ "name": "  Other   Ann A. ", "email": "o@x.org" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(calls(&log), ["index", "bib"]); // then `db`, in-process: records.sql below
        assert_eq!(v["changed"], json!([{ "key": "Otherauthor_2098", "folder": "2098_Otherauthor_second_paper" }]));
        // only the authors line changed: the comment and the CRLF line ends are kept
        assert_eq!(
            read(&root, SECOND),
            second.replace("authors: [Otherauthor A.]   # keep me", "authors: [Other Ann A.]   # keep me")
        );
        assert_eq!((read(&root, FIRST), read(&root, THIRD)), (first.clone(), third));
        assert!(!has_author(&v, "Otherauthor A.") && has_author(&v, "Other Ann A."));
        let a = &v["author"];
        assert_eq!(
            (
                a["name"].as_str(),
                a["orcid"].as_str(),
                a["orcid_source"].as_str(),
                a["email"].as_str(),
                a["count"].as_u64()
            ),
            (Some("Other Ann A."), Some(ORCID_A), Some("crossref"), Some("o@x.org"), Some(1))
        );
        let toml = read(&root, "authors.toml");
        assert!(toml.contains("[\"Other Ann A.\"]") && !toml.contains("[\"Otherauthor A.\"]"), "{toml}");
        let sql = read(&root, "records.sql");
        assert!(
            sql.contains(
                "INSERT INTO paper_authors (paper, author, position) VALUES ('Otherauthor_2098', 'Other Ann A.', 1);"
            ),
            "{sql}"
        );
        assert!(!sql.contains("'Otherauthor A.'"));

        // a name in the first card only
        let (st, v) = send(&root, "PUT", "/api/authors/Example%20B.", Some(json!({ "name": "Example Bea B." }))).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(
            read(&root, FIRST),
            first.replace("authors: [Testauthor A., Example B.]", "authors: [Testauthor A., Example Bea B.]")
        );
        // an unused entry of authors.toml moves without touching a card, with a `db` rebuild only
        std::fs::write(
            root.join("authors.toml"),
            format!("{}\n[\"Ghost G.\"]\nemail = \"g@x.org\"\n", read(&root, "authors.toml")),
        )
        .unwrap();
        let n = calls(&log).len();
        std::fs::remove_file(root.join("records.sql")).unwrap();
        let (st, v) = send(&root, "PUT", "/api/authors/Ghost%20G.", Some(json!({ "name": "Ghost Gh." }))).await;
        assert_eq!(st, StatusCode::OK);
        assert!(calls(&log)[n..].is_empty());
        assert!(root.join("records.sql").is_file(), "the `db` rebuild ran");
        assert_eq!(v["changed"], json!([]));
        assert_eq!((v["author"]["used"].as_bool(), v["author"]["count"].as_u64()), (Some(false), Some(0)));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn a_rename_reads_the_cards_as_the_author_list_does() {
        let root = authors_fixture("authors-reader");
        // an `authors:` list with no closing `]` reads as a list (the check's reader): its names are
        // listed, and a rename rewrites the line (now closed), not just the list
        let third = read(&root, THIRD);
        std::fs::write(root.join(THIRD), third.replace("authors: [Third A.]", "authors: [Open O., Close C.")).unwrap();
        let v = get_json(app(root.clone()), "/api/authors").await;
        assert!(has_author(&v, "Open O.") && has_author(&v, "Close C."), "{v}");
        let (st, v) = send(&root, "PUT", "/api/authors/Open%20O.", Some(json!({ "name": "Opal O." }))).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(v["changed"], json!([{ "key": "Third_2097", "folder": "2097_Third_third_paper" }]));
        assert_eq!(read(&root, THIRD), third.replace("authors: [Third A.]", "authors: [Opal O., Close C.]"));
        assert!(!has_author(&v, "Open O.") && has_author(&v, "Opal O.") && has_author(&v, "Close C."), "{v}");

        // a card that opens with a BOM does not read (the check, the builds): its names are not
        // listed, a rename of one of them is not found, and a rename of a name it shares with
        // another card rewrites that card only, as the preview says
        let first = format!(
            "\u{feff}{}",
            read(&root, FIRST).replace(
                "authors: [Testauthor A., Example B.]",
                "authors: [Testauthor A., Example B., Otherauthor A.]"
            )
        );
        std::fs::write(root.join(FIRST), &first).unwrap();
        let v = get_json(app(root.clone()), "/api/authors").await;
        assert!(!has_author(&v, "Example B."), "{v}");
        assert_eq!(author(&v, "Otherauthor A.")["count"], 1);
        let (st, _) = send(&root, "PUT", "/api/authors/Example%20B.", Some(json!({ "name": "Example Bea B." }))).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let planned = authors::preview_rename(&root, false, "Otherauthor A.", "Other Ann A.", false).unwrap();
        assert_eq!(
            planned.cards.iter().map(|c| c.folder.as_str()).collect::<Vec<_>>(),
            ["2098_Otherauthor_second_paper"]
        );
        let (st, v) =
            send(&root, "PUT", "/api/authors/Otherauthor%20A.", Some(json!({ "name": "Other Ann A." }))).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(v["changed"], json!([{ "key": "Otherauthor_2098", "folder": "2098_Otherauthor_second_paper" }]));
        assert_eq!(read(&root, FIRST), first);

        // a listed card that cannot be rewritten (lone CR line ends: the list reads them, the
        // line rewriter does not) refuses the rename: nothing is written
        std::fs::write(root.join(THIRD), read(&root, THIRD).replace('\n', "\r")).unwrap();
        let v = get_json(app(root.clone()), "/api/authors").await;
        assert!(has_author(&v, "Close C."), "{v}");
        let before = snapshot(&root);
        let (st, v) = send(&root, "PUT", "/api/authors/Close%20C.", Some(json!({ "name": "Closed C." }))).await;
        assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR, "{v}");
        let msg = v["error"].as_str().unwrap();
        assert!(
            msg.contains("2097_Third_third_paper/card.md lists Close C. but cannot be rewritten")
                && msg.ends_with("nothing saved"),
            "{msg}"
        );
        assert_eq!(snapshot(&root), before);
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: authors/Rename onto an existing author is a merge
    #[tokio::test]
    async fn a_rename_onto_an_existing_author_needs_a_merge_which_fills_the_empty_fields() {
        let root = authors_fixture("authors-merge");
        std::fs::write(
            root.join("authors.toml"),
            format!(
                "[\"Otherauthor A.\"]\norcid = \"{ORCID_A}\"\norcid_source = \"crossref\"\naffiliation = \"Univ. A\"\naffiliation_source = \"openalex\"\n\n\
                 [\"Third A.\"]\nfull_name = \"Third, Tim\"\naffiliation = \"Univ. B\"\naffiliation_source = \"manual\"\nemail = \"t@x.org\"\n"
            ),
        )
        .unwrap();
        let before = snapshot(&root);
        let url = "/api/authors/Third%20A.";
        // no `merge: true`: 409 with the preview, nothing written
        let (st, v) = send(&root, "PUT", url, Some(json!({ "name": "Otherauthor A." }))).await;
        assert_eq!(st, StatusCode::CONFLICT, "{v}");
        let m = &v["merge"];
        assert_eq!(
            (m["from"].as_str(), m["into"].as_str(), m["can_merge"].as_bool()),
            (Some("Third A."), Some("Otherauthor A."), Some(true))
        );
        assert_eq!(m["conflicts"], json!([]));
        assert_eq!(m["cards"], json!([{ "key": "Third_2097", "folder": "2097_Third_third_paper" }]));
        let field = |f: &str| m["fields"].as_array().unwrap().iter().find(|x| x["field"] == f).unwrap().clone();
        assert_eq!(field("orcid"), json!({ "field": "orcid", "from": "", "into": ORCID_A, "result": ORCID_A }));
        assert_eq!(field("affiliation")["result"], "Univ. A");
        assert_eq!(field("email")["result"], "t@x.org");
        assert_eq!(field("full_name")["result"], "Third, Tim");
        assert_eq!(snapshot(&root), before);

        // confirmed: the target's non-empty fields win, its empty ones are filled
        let (st, v) = send(&root, "PUT", url, Some(json!({ "name": "Otherauthor A.", "merge": true }))).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        let a = &v["author"];
        assert_eq!(a["name"], "Otherauthor A.");
        assert_eq!((a["orcid"].as_str(), a["orcid_source"].as_str()), (Some(ORCID_A), Some("crossref")));
        assert_eq!((a["affiliation"].as_str(), a["affiliation_source"].as_str()), (Some("Univ. A"), Some("openalex")));
        assert_eq!(
            (a["email"].as_str(), a["full_name"].as_str(), a["count"].as_u64()),
            (Some("t@x.org"), Some("Third, Tim"), Some(2))
        );
        assert!(!has_author(&v, "Third A."));
        assert_eq!(
            read(&root, THIRD),
            before[3]
                .clone()
                .map(|b| String::from_utf8(b).unwrap().replace("authors: [Third A.]", "authors: [Otherauthor A.]"))
                .unwrap()
        );
        assert!(!read(&root, "authors.toml").contains("Third A."));

        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: authors/Rename onto an existing author is a merge
    #[tokio::test]
    async fn a_merge_is_refused_for_different_orcids_or_emails_whatever_the_request_says() {
        for (what, a, b) in [
            (
                "orcid",
                format!("orcid = \"{ORCID_A}\"\norcid_source = \"manual\""),
                format!("orcid = \"{ORCID_B}\"\norcid_source = \"manual\""),
            ),
            ("email", "email = \"a@x.org\"".to_string(), "email = \"b@x.org\"".to_string()),
        ] {
            let root = authors_fixture(&format!("authors-merge-refused-{what}"));
            std::fs::write(root.join("authors.toml"), format!("[\"Otherauthor A.\"]\n{a}\n\n[\"Third A.\"]\n{b}\n"))
                .unwrap();
            let before = snapshot(&root);
            for merge in [false, true] {
                let (st, v) = send(
                    &root,
                    "PUT",
                    "/api/authors/Third%20A.",
                    Some(json!({ "name": "Otherauthor A.", "merge": merge })),
                )
                .await;
                assert_eq!(st, StatusCode::CONFLICT, "{what} {merge}");
                assert_eq!(v["merge"]["can_merge"], false);
                assert_eq!(v["merge"]["conflicts"][0]["field"], what);
                assert!(v["error"].as_str().unwrap().contains(what));
            }
            assert_eq!(snapshot(&root), before);
            let _ = std::fs::remove_dir_all(&root);
        }
        // the same ORCID on both is no conflict
        let root = authors_fixture("authors-merge-same-orcid");
        std::fs::write(
            root.join("authors.toml"),
            format!("[\"Otherauthor A.\"]\norcid = \"{ORCID_A}\"\n\n[\"Third A.\"]\norcid = \"{ORCID_A}\"\n"),
        )
        .unwrap();
        let (st, _) =
            send(&root, "PUT", "/api/authors/Third%20A.", Some(json!({ "name": "Otherauthor A.", "merge": true })))
                .await;
        assert_eq!(st, StatusCode::OK);
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: authors/Entry is deleted unless a card uses it
    #[tokio::test]
    async fn an_author_entry_is_deleted_unless_a_card_uses_the_name() {
        let root = authors_fixture("authors-delete");
        std::fs::write(
            root.join("authors.toml"),
            "[\"Ghost G.\"]\nemail = \"g@x.org\"\n\n[\"Third A.\"]\nemail = \"t@x.org\"\n",
        )
        .unwrap();
        let v = get_json(app(root.clone()), "/api/authors").await;
        assert_eq!(author(&v, "Ghost G.")["used"], false);
        assert_eq!(author(&v, "Ghost G.")["count"], 0);
        assert_eq!(author(&v, "Ghost G.")["papers"], json!([]));
        assert_eq!(author(&v, "Third A.")["used"], true);
        let before = snapshot(&root);
        let (st, v) = send(&root, "DELETE", "/api/authors/Third%20A.", None).await;
        assert_eq!(st, StatusCode::CONFLICT, "{v}");
        assert!(v["error"].as_str().unwrap().contains("used by 1 paper"));
        let (st, _) = send(&root, "DELETE", "/api/authors/Nobody%20N.", None).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        assert_eq!(snapshot(&root), before);

        let (st, v) = send(&root, "DELETE", "/api/authors/Ghost%20G.", None).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert!(!has_author(&v, "Ghost G.") && has_author(&v, "Third A."));
        assert!(v["author"].is_null());
        let toml = read(&root, "authors.toml");
        assert!(!toml.contains("Ghost") && toml.contains("Third A."));
        // a name no card lists and no entry holds
        let (st, _) = send(&root, "DELETE", "/api/authors/Ghost%20G.", None).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: authors/Failed rebuild puts everything back
    #[tokio::test]
    async fn a_failed_rebuild_puts_authors_toml_the_cards_and_the_database_back() {
        let root = authors_fixture("authors-fail");
        std::fs::write(
            root.join("authors.toml"),
            format!("[\"Ghost G.\"]\nemail = \"g@x.org\"\n\n[\"Otherauthor A.\"]\norcid = \"{ORCID_A}\"\n"),
        )
        .unwrap();
        // a database to put back
        assert_eq!(merlit_cli::build::db::run(&root, &mut Vec::new()), 0);
        let before = snapshot(&root);
        assert!(before[6].is_some() && before[7].is_some());
        // the failing step is the last one (`db`), after the cards and authors.toml were written:
        // index and bib succeed and change nothing (a stand-in); an invalid records.yaml stops `db`
        cardmeta::stub_build(&root, |_, _, _| 0);
        std::fs::write(
            root.join("papers/2097_Third_third_paper/records.yaml"),
            "schema_version: 2\nrecords:\n  - id: x\n",
        )
        .unwrap();
        for (method, url, body) in [
            ("PUT", "/api/authors/Testauthor%20A.", Some(json!({ "email": "t@x.org" }))),
            ("PUT", "/api/authors/Otherauthor%20A.", Some(json!({ "name": "Other Ann A." }))),
            ("PUT", "/api/authors/Third%20A.", Some(json!({ "name": "Otherauthor A.", "merge": true }))),
            ("DELETE", "/api/authors/Ghost%20G.", None),
            (
                "POST",
                "/api/authors/accept",
                Some(
                    json!({ "proposals": [{ "name": "Third A.", "field": "orcid", "proposed": ORCID_B, "source": "crossref" }] }),
                ),
            ),
        ] {
            let (st, v) = send(&root, method, url, body).await;
            assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR, "{method} {url} {v}");
            assert!(v["error"].as_str().unwrap().contains("put back"), "{v}");
            assert_eq!(snapshot(&root), before, "{method} {url}");
        }
        // a first write that creates authors.toml removes it again
        std::fs::remove_file(root.join("authors.toml")).unwrap();
        let before = snapshot(&root);
        let (st, _) = send(&root, "PUT", "/api/authors/Testauthor%20A.", Some(json!({ "email": "t@x.org" }))).await;
        assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(!root.join("authors.toml").exists());
        assert_eq!(snapshot(&root), before);
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: authors/Edits are refused while they would race
    #[tokio::test]
    async fn author_edits_are_refused_while_an_ingest_run_is_live_or_authors_toml_is_malformed() {
        let root = authors_fixture("authors-lock");
        std::fs::write(root.join("authors.toml"), "[\"Third A.\"]\nemail = \"t@x.org\"\n").unwrap();
        std::fs::create_dir_all(dash_dir(&root)).unwrap();
        std::fs::write(dash_file(&root, "ingest.lock"), "").unwrap();
        let before = snapshot(&root);
        let (st, _) = send(&root, "PUT", "/api/authors/Third%20A.", Some(json!({ "email": "n@x.org" }))).await;
        assert_eq!(st, StatusCode::CONFLICT);
        let (st, _) = send(&root, "DELETE", "/api/authors/Ghost%20G.", None).await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(snapshot(&root), before);
        std::fs::remove_file(dash_file(&root, "ingest.lock")).unwrap();
        for bad in
            ["[\"Third A.\"]\nemail = 3\n", "[\"Third A.\"]\nphone = \"1\"\n", "not toml [", "\"Third A.\" = \"x\"\n"]
        {
            std::fs::write(root.join("authors.toml"), bad).unwrap();
            let (st, v) = send(&root, "PUT", "/api/authors/Third%20A.", Some(json!({ "email": "n@x.org" }))).await;
            assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{bad}: {v}");
            assert_eq!(read(&root, "authors.toml"), bad);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Keys are set but never shown
    #[tokio::test]
    async fn api_keys_are_kept_in_the_keyring_and_never_sent_back() {
        use merlit_cli::apikeys::{spec, FileVault, Vault};
        let root = authors_fixture("api-keys");
        // the test build keeps keys in this file, never in the OS keyring
        let vault = FileVault::new(root.join(".scratch/test-keyring.json"));
        let (st, v) = send(&root, "GET", "/api/keys", None).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(
            v,
            json!({ "openalex": { "label": "OpenAlex API key", "env": "OPENALEX_API_KEY", "set": false, "source": null },
                    "crossref": { "label": "Crossref Metadata Plus API key", "env": "CROSSREF_PLUS_TOKEN", "set": false, "source": null } })
        );
        let (st, v) = send(&root, "PUT", "/api/keys/openalex", Some(json!({ "value": "  s3cret-k " }))).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(
            v,
            json!({ "label": "OpenAlex API key", "env": "OPENALEX_API_KEY", "set": true, "source": "keyring" })
        );
        assert_eq!(vault.read_own(spec("openalex").unwrap()).unwrap().as_deref(), Some("s3cret-k"));
        // a key the Python tools stored is found, and a clear removes it
        vault.write_legacy(spec("crossref").unwrap(), "old-k").unwrap();
        let (_, v) = send(&root, "GET", "/api/keys", None).await;
        assert_eq!(v["crossref"]["set"], true);
        assert!(!v.to_string().contains("s3cret-k") && !v.to_string().contains("old-k"));
        let (st, v) = send(&root, "DELETE", "/api/keys/crossref", None).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(v["set"], false);
        assert_eq!(vault.read_legacy(spec("crossref").unwrap()).unwrap(), None);
        // unknown name, empty value, extra field
        let (st, _) = send(&root, "PUT", "/api/keys/mistral", Some(json!({ "value": "x" }))).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let (st, _) = send(&root, "DELETE", "/api/keys/nope", None).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let (st, _) = send(&root, "PUT", "/api/keys/openalex", Some(json!({ "value": "  " }))).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        let (st, _) = send(&root, "PUT", "/api/keys/openalex", Some(json!({ "value": "x", "y": 1 }))).await;
        assert!(st.is_client_error());
        // a refused value: the error text never holds it, and the stored key is kept
        let (st, v) = send(&root, "PUT", "/api/keys/openalex", Some(json!({ "value": "s3cret k2" }))).await;
        assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR);
        let msg = v["error"].as_str().unwrap();
        assert!(msg.contains("white space") && !msg.contains("s3cret"), "{msg}");
        assert_eq!(vault.read_own(spec("openalex").unwrap()).unwrap().as_deref(), Some("s3cret-k"));
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Save keeps what it does not show
    // scenario: dashboard/Services can be tested
    #[tokio::test]
    async fn crossref_routes_report_the_pool_and_save_the_contact_email() {
        let root = authors_fixture("api-crossref");
        let (st, v) = send(&root, "GET", "/api/crossref", None).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(
            v,
            json!({ "mode": "public", "label": "Public", "mailto": null, "mailto_source": null, "mailto_env": "CROSSREF_MAILTO",
                    "key_set": false, "key_source": null, "key_env": "CROSSREF_PLUS_TOKEN", "warnings": [] })
        );
        // a malformed address is refused and nothing is written
        let (st, v) = send(&root, "PUT", "/api/crossref/mailto", Some(json!({ "value": "not an address" }))).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert!(!settings::path(&root, TEST_MACHINE).exists());
        let (st, v) = send(&root, "PUT", "/api/crossref/mailto", Some(json!({ "value": " me@example.org " }))).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(
            (v["mailto"].clone(), v["mode"].clone(), v["mailto_source"].clone()),
            (json!("me@example.org"), json!("polite"), json!("settings"))
        );
        // the connection test asks the pool of these settings (canned answers in tests)
        let (st, v) = send(&root, "POST", "/api/crossref/test", None).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(
            (v["ok"].clone(), v["pool"].clone(), v["expected"].clone()),
            (json!(true), json!("polite-list"), json!("polite"))
        );
        // the Settings form's save carries no crossref_mailto: the stored one is kept
        let (st, v) = send(&root, "PUT", "/api/settings", Some(json!({ "default_ocr_cap": 2 }))).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        let s = settings::load(&root, TEST_MACHINE).unwrap();
        assert_eq!((s.crossref_mailto(), s.default_ocr_cap), (Some("me@example.org"), Some(2)));
        // a malformed address through the Settings form is refused too
        let (st, _) = send(&root, "PUT", "/api/settings", Some(json!({ "crossref_mailto": "nope" }))).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        // an empty value removes it, and keeps the rest
        let (st, v) = send(&root, "PUT", "/api/crossref/mailto", Some(json!({ "value": "  " }))).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert!(v["mailto"].is_null());
        let s = settings::load(&root, TEST_MACHINE).unwrap();
        assert_eq!((s.crossref_mailto.as_deref(), s.default_ocr_cap), (None, Some(2)));
        // with the Metadata Plus key the pool is plus
        let (st, _) = send(&root, "PUT", "/api/keys/crossref", Some(json!({ "value": "k" }))).await;
        assert_eq!(st, StatusCode::OK);
        let (st, v) = send(&root, "POST", "/api/crossref/test", None).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(
            (v["ok"].clone(), v["mode"].clone(), v["pool"].clone()),
            (json!(true), json!("plus"), json!("plus"))
        );
        let (st, _) = send(&root, "PUT", "/api/crossref/mailto", Some(json!({ "value": "a@b.org", "x": 1 }))).await;
        assert!(st.is_client_error());
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: agent-link/Agent's scan removes no PDF
    // scenario: dashboard/Old uploads are cleared
    #[tokio::test]
    async fn an_agent_scan_or_a_scan_without_expiry_removes_no_old_upload() {
        let root = fixture("ingest-no-expiry");
        std::fs::create_dir_all(dash_dir(&root)).unwrap();
        std::fs::write(root.join("papers/old.pdf"), "%PDF-1.7 x").unwrap();
        std::fs::write(
            dash_file(&root, "uploads.json"),
            r#"{"uploads": [{"pdf": "papers/old.pdf", "uploaded": "2000-01-01T00:00:00"}]}"#,
        )
        .unwrap();
        // the expiry runs before the scan itself
        let _ = send(&root, "GET", "/api/ingest/scan?expire=false", None).await;
        assert!(root.join("papers/old.pdf").is_file());
        let req = Request::get("/api/ingest/scan").header(link::AGENT_HEADER, "1").body(Body::empty()).unwrap();
        let _ = call(app(root.clone()), req).await;
        assert!(root.join("papers/old.pdf").is_file());
        // the user's own scan still expires it (into the test bin)
        let _ = send(&root, "GET", "/api/ingest/scan", None).await;
        assert!(!root.join("papers/old.pdf").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Removed PDF goes to the Recycle Bin
    #[tokio::test]
    async fn an_upload_is_recorded_and_the_bin_removes_only_a_loose_pdf() {
        let root = fixture("ingest-remove");
        let body = "--XB\r\nContent-Disposition: form-data; name=\"file\"; filename=\"up.pdf\"\r\n\
                    Content-Type: application/pdf\r\n\r\n%PDF-1.7 x\r\n--XB--\r\n";
        let req = Request::builder()
            .method("POST")
            .uri("/api/ingest/upload")
            .header("content-type", "multipart/form-data; boundary=XB")
            .body(Body::from(body))
            .unwrap();
        let (st, b, _) = call(app(root.clone()), req).await;
        let v: Value = serde_json::from_slice(&b).unwrap();
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!((v["saved"].clone(), v["errors"].clone()), (json!(["papers/up.pdf"]), json!([])));
        let record: Value = serde_json::from_slice(&std::fs::read(dash_file(&root, "uploads.json")).unwrap()).unwrap();
        assert_eq!(record["uploads"][0]["pdf"], "papers/up.pdf");
        // a path that is not a Loose PDF is refused and nothing moves
        for bad in ["papers/../x.pdf", "papers/2099_T_p/card.md", "papers/2099_T_p/2099_T_p.lite.md", "papers/nope.pdf"]
        {
            let (st, v) = send(&root, "POST", "/api/ingest/remove", Some(json!({ "pdf": bad }))).await;
            assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{bad}: {v}");
        }
        let (st, _) = send(&root, "POST", "/api/ingest/remove", Some(json!({ "pdf": "papers/up.pdf", "x": 1 }))).await;
        assert!(st.is_client_error());
        assert!(root.join("papers/2099_T_p/card.md").is_file() && root.join("papers/up.pdf").is_file());
        // the bin removes it (in tests: into a temp folder, never the real Recycle Bin) and empties the record
        let (st, v) = send(&root, "POST", "/api/ingest/remove", Some(json!({ "pdf": "papers/up.pdf" }))).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(v["removed"], "papers/up.pdf");
        assert!(!root.join("papers/up.pdf").exists());
        let record: Value = serde_json::from_slice(&std::fs::read(dash_file(&root, "uploads.json")).unwrap()).unwrap();
        assert_eq!(record["uploads"], json!([]));
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Services can be tested
    #[tokio::test]
    async fn openalex_test_reports_whether_the_key_is_accepted() {
        let root = authors_fixture("api-openalex");
        let (st, v) = send(&root, "POST", "/api/openalex/test", None).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(
            (v["ok"].clone(), v["state"].clone(), v["key_set"].clone()),
            (json!(false), json!("no_key"), json!(false))
        );
        assert_eq!((v["budget_usd"].clone(), v["remaining_usd"].clone()), (json!(0.1), json!(0.05)));
        let (st, _) = send(&root, "PUT", "/api/keys/openalex", Some(json!({ "value": "s3cret-oa" }))).await;
        assert_eq!(st, StatusCode::OK);
        let (st, v) = send(&root, "POST", "/api/openalex/test", None).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(
            (v["ok"].clone(), v["state"].clone(), v["key_source"].clone()),
            (json!(true), json!("accepted"), json!("keyring"))
        );
        assert_eq!(
            v["message"],
            "OpenAlex accepted the API key (OS keyring): USD 0.5 of USD 1 left today, resets 2026-12-07T00:00:00Z"
        );
        assert!(!v.to_string().contains("s3cret-oa"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The fetch runs in-process (`merlit authors fetch --json`) on the server's keys and network
    /// (canned answers in tests: `settings::test_net`): OpenAlex and Crossref know only the work of
    /// the first card.
    #[tokio::test]
    async fn fetch_returns_the_proposals_of_merlit_authors_fetch() {
        let root = authors_fixture("authors-fetch");
        let (st, v) = send(&root, "POST", "/api/authors/fetch", None).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        let rows: Vec<(String, String, Value, String)> = v["proposals"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                (
                    format!("{} {}", p["name"].as_str().unwrap(), p["field"].as_str().unwrap()),
                    p["proposed"].as_str().unwrap().to_string(),
                    p["source"].clone(),
                    p["paper"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        let row = |what: &str, proposed: &str, source: &str| {
            (what.to_string(), proposed.to_string(), json!(source), "Testauthor_2099".to_string())
        };
        assert_eq!(
            rows,
            [
                row("Testauthor A. orcid", ORCID_A, "crossref"),
                row("Testauthor A. affiliation", "Univ. Test, FR", "openalex"),
                row("Testauthor A. full_name", "Testauthor, Alice", "crossref"),
            ]
        );
        assert_eq!(v["proposals"][0]["current"], Value::Null);
        assert_eq!(v["conflicts"], json!([]));
        // the other two cards' DOIs are on neither service: one error per service and DOI
        let errors: Vec<(String, String)> = v["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| (e["doi"].as_str().unwrap().into(), e["message"].as_str().unwrap().into()))
            .collect();
        assert_eq!(errors.len(), 4, "{v}");
        assert_eq!(
            errors[0],
            ("10.0000/fixture.2097.001".to_string(), "OpenAlex: HTTPError: HTTP Error 404: Not Found".to_string())
        );
        assert!(
            errors[1].0 == "10.0000/fixture.2097.001" && errors[1].1.starts_with("Crossref: NotFound: "),
            "{errors:?}"
        );
        assert_eq!(errors[2].0, "10.0000/fixture.2098.001");
        // one author: only the cards that list it are asked
        let (st, v) = send(&root, "POST", "/api/authors/fetch", Some(json!({ "author": " Example  B. " }))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(v, json!({ "proposals": [], "conflicts": [], "errors": [] }));
        let (st, _) = send(&root, "POST", "/api/authors/fetch", Some(json!({ "author": "Cui J.", "x": 1 }))).await;
        assert!(st.is_client_error());
        // the OpenAlex key goes with the request, never into the answer
        let (st, _) = send(&root, "PUT", "/api/keys/openalex", Some(json!({ "value": "s3cret-oa" }))).await;
        assert_eq!(st, StatusCode::OK);
        let (st, v) = send(&root, "POST", "/api/authors/fetch", None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(v["proposals"].as_array().unwrap().len(), 3);
        assert!(!v.to_string().contains("s3cret"));
        // fetch writes nothing
        assert!(!root.join("authors.toml").exists());
        // a malformed authors.toml stops it
        std::fs::write(root.join("authors.toml"), "[\"A B.\"\n").unwrap();
        let (st, v) = send(&root, "POST", "/api/authors/fetch", None).await;
        assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(v["error"].as_str().unwrap().contains("not valid TOML"), "{v}");
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: authors/Accepted proposals are written all or nothing
    #[tokio::test]
    async fn accepted_proposals_are_written_with_their_source_and_bad_ones_refuse_the_whole_batch() {
        let root = authors_fixture("authors-accept");
        let log = log_build_calls(&root);
        let row = |name: &str, field: &str, proposed: &str, source: &str| json!({ "name": name, "field": field, "proposed": proposed, "source": source, "current": null, "paper": "X_1" });
        let before = snapshot(&root);
        for rows in [
            vec![row("Third A.", "orcid", "0000-0002-1825-0098", "crossref")],
            vec![row("Third A.", "email", "t@x.org", "crossref")],
            vec![row("Nobody N.", "orcid", ORCID_A, "crossref")],
            vec![row("Third A.", "orcid", ORCID_A, "somewhere")],
            vec![row("Third A.", "affiliation", "", "openalex")],
            vec![row("Third A.", "orcid", ORCID_A, "crossref"), row("Third A.", "orcid", ORCID_B, "openalex")],
            vec![
                row("Third A.", "affiliation", "Univ. B, FR", "openalex"),
                row("Testauthor A.", "orcid", "x", "crossref"),
            ],
            vec![],
        ] {
            let (st, v) = send(&root, "POST", "/api/authors/accept", Some(json!({ "proposals": rows }))).await;
            assert_eq!(st, StatusCode::BAD_REQUEST, "{rows:?} {v}");
            assert!(v["problems"].as_object().is_some_and(|p| !p.is_empty()));
        }
        assert_eq!(snapshot(&root), before);
        assert!(calls(&log).is_empty());

        let (st, v) = send(
            &root,
            "POST",
            "/api/authors/accept",
            Some(json!({ "proposals": [
                row("Third A.", "orcid", ORCID_A, "crossref"),
                row("Third A.", "affiliation", "Univ. B, FR", "openalex"),
                row("Third A.", "full_name", "Third, Tim", "openalex"),
                row("Testauthor A.", "orcid", ORCID_B, "openalex"),
            ] })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert!(calls(&log).is_empty()); // only `db` runs
        assert!(read(&root, "records.sql")
            .contains(&format!("VALUES ('Third A.', 'Third, Tim', '{ORCID_A}', 'Univ. B, FR', NULL);")));
        let t = author(&v, "Third A.");
        assert_eq!((t["orcid"].as_str(), t["orcid_source"].as_str()), (Some(ORCID_A), Some("crossref")));
        assert_eq!(
            (t["affiliation"].as_str(), t["affiliation_source"].as_str()),
            (Some("Univ. B, FR"), Some("openalex"))
        );
        assert_eq!(t["full_name"], "Third, Tim");
        assert_eq!(author(&v, "Testauthor A.")["orcid_source"], "openalex");
        // a later proposal replaces the value and its source
        let (st, v) = send(
            &root,
            "POST",
            "/api/authors/accept",
            Some(json!({ "proposals": [row("Third A.", "orcid", ORCID_B, "crossref")] })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(author(&v, "Third A.")["orcid"], ORCID_B);
        let sql = read(&root, "records.sql");
        assert!(
            sql.contains(&format!("VALUES ('Third A.', 'Third, Tim', '{ORCID_B}', 'Univ. B, FR', NULL);")),
            "{sql}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn check_passes_after_author_saves_renames_merges_and_deletes() {
        let root = authors_fixture("authors-check");
        for what in ["index", "bib"] {
            assert_eq!(
                merlit_cli::build::run_step(&root, &[what.to_string()], &mut Vec::new()),
                0,
                "merlit build {what}"
            );
        }
        assert_eq!(merlit_cli::build::db::run(&root, &mut Vec::new()), 0, "merlit build db");
        let check = || base_check(&root);
        let (ok, text) = check();
        assert!(ok, "the check fails on the fixture before the edits: {text}");
        let (st, _) = send(
            &root,
            "PUT",
            "/api/authors/Testauthor%20A.",
            Some(json!({ "orcid": ORCID_A, "email": "t@x.org", "affiliation": "Univ. T" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let (ok, text) = check();
        assert!(ok, "{text}");
        let (st, _) = send(
            &root,
            "PUT",
            "/api/authors/Third%20A.",
            Some(json!({ "name": "Third Tim A.", "full_name": "Third, Tim" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let (st, _) =
            send(&root, "PUT", "/api/authors/Otherauthor%20A.", Some(json!({ "name": "Third Tim A.", "merge": true })))
                .await;
        assert_eq!(st, StatusCode::OK);
        let (ok, text) = check();
        assert!(ok, "{text}");
        let (st, _) = send(&root, "PUT", "/api/authors/Example%20B.", Some(json!({ "email": "e@x.org" }))).await;
        assert_eq!(st, StatusCode::OK);
        // a rename moves the details with the name
        let (st, _) =
            send(&root, "PUT", "/api/authors/Testauthor%20A.", Some(json!({ "name": "Testauthor Alice A." }))).await;
        assert_eq!(st, StatusCode::OK);
        let (ok, text) = check();
        assert!(ok, "{text}");
        std::fs::write(
            root.join("authors.toml"),
            format!("{}\n[\"Ghost G.\"]\nemail = \"g@x.org\"\n", read(&root, "authors.toml")),
        )
        .unwrap();
        let (st, _) = send(&root, "DELETE", "/api/authors/Ghost%20G.", None).await;
        assert_eq!(st, StatusCode::OK);
        let (ok, text) = check();
        assert!(ok, "{text}");
        let _ = std::fs::remove_dir_all(&root);
    }

    fn put_selection(names: &[&str]) -> Request<Body> {
        Request::put("/api/tasks/selection")
            .header("content-type", "application/json")
            .body(Body::from(json!({ "tasks": names }).to_string()))
            .unwrap()
    }

    fn start_req(body: Value) -> Request<Body> {
        Request::post("/api/tasks/start")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    }

    fn today() -> String {
        chrono::Local::now().format("%Y-%m-%d").to_string()
    }

    fn wait_for_log(root: &std::path::Path, needle: &str) -> String {
        let log = dash_file(root, &format!("batch-{}.log", today()));
        for _ in 0..600 {
            if let Ok(t) = std::fs::read_to_string(&log) {
                if t.contains(needle) {
                    return t;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        panic!("{needle:?} never appeared in {}", log.display());
    }

    async fn get_json(router: Router, url: &str) -> Value {
        let (st, body, _) = call(router, Request::get(url).body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::OK);
        serde_json::from_slice(&body).unwrap()
    }

    // scenario: dashboard/Selection is kept
    #[tokio::test]
    async fn tasks_endpoint_lists_and_saves_the_selection() {
        let root = task_repo("api-tasks-list");
        std::fs::write(root.join("tasks/d.md"), "no frontmatter\n").unwrap();
        let r = || app_with_launcher(root.clone(), stub_launcher("api-tasks-list-stub"));
        let v = get_json(r(), "/api/tasks").await;
        let t = v["tasks"].as_array().unwrap();
        assert_eq!(t.len(), 3); // README.md is not a task
        assert_eq!(
            t[0],
            json!({ "name": "a", "status": "failed", "paper": "P_a", "ocr_pages": 0, "batch_running": [] })
        );
        assert_eq!(t[1]["status"], "running");
        assert_eq!(t[2]["ocr_pages"], 12);
        assert_eq!(v["errors"].as_array().unwrap().len(), 1);
        assert_eq!(v["errors"][0]["name"], "d");
        assert_eq!(v["selection"], json!([]));

        let (st, body, _) = call(r(), put_selection(&["c", "a", "c"])).await;
        assert_eq!(st, StatusCode::OK);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["selection"], json!(["c", "a"]));
        let file = std::fs::read_to_string(dash_file(&root, "selection.json")).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&file).unwrap(), json!({ "tasks": ["c", "a"] }));
        assert_eq!(get_json(r(), "/api/tasks").await["selection"], json!(["c", "a"]));

        for bad in ["nope", "../README", "..\\x", ""] {
            let (st, _, _) = call(r(), put_selection(&[bad])).await;
            assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
        }
        // the refused saves left the selection as it was
        assert_eq!(get_json(r(), "/api/tasks").await["selection"], json!(["c", "a"]));
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Start queues and launches the Selection
    #[tokio::test]
    async fn start_queues_the_selected_tasks_in_the_data_root_then_launches_detached() {
        let root = task_repo("api-tasks-start");
        // a task made by `generate`, no commit anywhere: the Data root is not in git
        std::fs::write(root.join("tasks/e.md"), task_doc("queued", "P_e", 0)).unwrap();
        let r = || app_with_launcher(root.clone(), stub_launcher_for("api-tasks-start-stub", 15));
        let (st, _, _) = call(r(), put_selection(&["a", "c", "e"])).await;
        assert_eq!(st, StatusCode::OK);

        let t0 = std::time::Instant::now();
        let (st, body, _) = call(r(), start_req(json!({ "ocr_cap": 12 }))).await;
        assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        // the request returned while the stub was still sleeping: the launcher is not waited for
        assert!(t0.elapsed() < std::time::Duration::from_secs(12));
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["tasks"], json!(["a", "c", "e"]));
        assert_eq!(v["date"], today());
        assert_eq!(v["log"], dash_file(&root, &format!("batch-{}.log", today())).to_string_lossy().as_ref());
        assert!(v.get("commit").is_none(), "{v}");

        // the three task files say queued, in the Data root itself, and nothing else changed
        for n in ["a", "c", "e"] {
            let text = std::fs::read_to_string(root.join(format!("tasks/{n}.md"))).unwrap();
            assert!(text.starts_with("---\nstatus: queued\n"), "{n}: {text}");
            assert!(text.ends_with("Do it.\n"));
        }
        // b was not selected; the unrelated file is where it was
        assert!(std::fs::read_to_string(root.join("tasks/b.md")).unwrap().contains("status: running"));
        assert_eq!(std::fs::read_to_string(root.join("other.txt")).unwrap(), "one\n");
        assert!(!root.join(".git").exists());

        // the Selection is cleared, on disk too
        let file = std::fs::read_to_string(dash_file(&root, "selection.json")).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&file).unwrap(), json!({ "tasks": [] }));

        // the launcher got the batch date and the OCR cap, and ran from the Data root
        let log = wait_for_log(&root, "stub cwd:");
        assert!(log.contains(&format!("stub args: --ocr-cap 12 --date {}", today())), "{log}");
        assert!(log.contains(&format!("stub cwd: {}", root.file_name().unwrap().to_string_lossy())), "{log}");
        assert!(!log.contains("stub finished"));

        // the view's tail reads the log while it grows
        let v = get_json(r(), "/api/tasks/log").await;
        assert!(v["log"]["text"].as_str().unwrap().contains("stub args:"));
        assert_eq!(v["log"]["date"], today());
        wait_for_log(&root, "stub finished");
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Start that cannot run is refused
    #[tokio::test]
    async fn start_refuses_a_running_task_and_changes_nothing() {
        let root = task_repo("api-tasks-running");
        let r = || app_with_launcher(root.clone(), stub_launcher("api-tasks-running-stub"));
        let a_before = std::fs::read_to_string(root.join("tasks/a.md")).unwrap();
        // nothing selected
        let (st, _, _) = call(r(), start_req(json!({}))).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        call(r(), put_selection(&["a", "b"])).await;
        let (st, body, _) = call(r(), start_req(json!({}))).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        let msg = String::from_utf8_lossy(&body).to_string();
        assert!(msg.contains("running") && msg.contains('b'), "{msg}");
        assert_eq!(std::fs::read_to_string(root.join("tasks/a.md")).unwrap(), a_before);
        assert!(!dash_file(&root, &format!("batch-{}.log", today())).exists());
        // the Selection is kept, so the user can untick b and start again
        assert_eq!(get_json(r(), "/api/tasks").await["selection"], json!(["a", "b"]));
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Launch that fails is undone
    #[tokio::test]
    async fn start_puts_the_files_back_when_the_launcher_does_not_start() {
        let root = task_repo("api-tasks-nostart");
        std::fs::write(root.join("tasks/e.md"), task_doc("queued", "P_e", 0)).unwrap();
        let a_before = std::fs::read_to_string(root.join("tasks/a.md")).unwrap();
        // a file that is on disk but is no program: it resolves, then cannot be started
        let broken = tmp("api-tasks-nostart-bin").join(if cfg!(windows) { "broken.exe" } else { "broken" });
        std::fs::write(&broken, "not a program").unwrap();
        let launcher = tasks::Launcher { program: broken.display().to_string(), args: vec![] };
        let r = || app_with_launcher(root.clone(), launcher.clone());
        call(r(), put_selection(&["a", "e"])).await;
        let (st, body, _) = call(r(), start_req(json!({}))).await;
        assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR);
        let v: Value = serde_json::from_slice(&body).unwrap();
        let msg = v["error"].as_str().unwrap();
        assert!(msg.contains("the launcher did not start, the tasks are as they were"), "{msg}");
        assert_eq!(std::fs::read_to_string(root.join("tasks/a.md")).unwrap(), a_before);
        assert!(std::fs::read_to_string(root.join("tasks/e.md")).unwrap().contains("status: queued"));
        // the Selection is kept, so the user can start again
        assert_eq!(get_json(r(), "/api/tasks").await["selection"], json!(["a", "e"]));
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Start that cannot run is refused
    #[tokio::test]
    async fn start_refuses_when_the_batch_of_the_day_exists() {
        let root = task_repo("api-tasks-exists");
        // a batch of today whose Staging copy is still there (it runs, or died)
        std::fs::create_dir_all(merlit_cli::tasks::changes::staging_dir(&root, &today())).unwrap();
        let r = || app_with_launcher(root.clone(), stub_launcher("api-tasks-exists-stub"));
        call(r(), put_selection(&["a"])).await;
        let (st, body, _) = call(r(), start_req(json!({}))).await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert!(String::from_utf8_lossy(&body).contains("already exists"));
        assert!(std::fs::read_to_string(root.join("tasks/a.md")).unwrap().contains("status: failed"));
        // the mirror of a dead run alone is enough, and the refusal names it
        std::fs::remove_dir_all(merlit_cli::tasks::changes::staging_dir(&root, &today())).unwrap();
        let mirror = merlit_cli::tasks::changes::base_dir(&root, &today());
        std::fs::create_dir_all(&mirror).unwrap();
        let (st, body, _) = call(r(), start_req(json!({}))).await;
        assert_eq!(st, StatusCode::CONFLICT);
        let said: Value = serde_json::from_slice(&body).unwrap();
        assert!(said["error"].as_str().unwrap().contains(&mirror.display().to_string()), "{said}");
        assert!(std::fs::read_to_string(root.join("tasks/a.md")).unwrap().contains("status: failed"));
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Start that cannot run is refused
    #[tokio::test]
    async fn start_refuses_a_task_running_in_a_staging_copy() {
        let root = task_repo("api-tasks-staging");
        // the runner writes `running` only in the Staging copy; here the Data root says `failed`
        let wt = merlit_cli::tasks::changes::staging_root(&root).join("2020-01-01/tasks");
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::write(wt.join("a.md"), task_doc("running", "P_a", 0)).unwrap();
        // a finished batch and the logs folder do not count
        let done = merlit_cli::tasks::changes::staging_root(&root).join("2019-12-31/tasks");
        std::fs::create_dir_all(&done).unwrap();
        std::fs::write(done.join("c.md"), task_doc("done", "P_c", 0)).unwrap();
        let logs = merlit_cli::tasks::changes::staging_root(&root).join("2020-01-01-logs/tasks");
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::write(logs.join("c.md"), task_doc("running", "P_c", 0)).unwrap();
        let r = || app_with_launcher(root.clone(), stub_launcher("api-tasks-staging-stub"));

        let v = get_json(r(), "/api/tasks").await;
        let t = v["tasks"].as_array().unwrap();
        assert_eq!(t[0]["status"], "failed");
        assert_eq!(t[0]["batch_running"], json!(["2020-01-01"]));
        assert_eq!(t[2]["batch_running"], json!([]));

        call(r(), put_selection(&["a"])).await;
        let (st, body, _) = call(r(), start_req(json!({}))).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        let msg = String::from_utf8_lossy(&body).to_string();
        assert!(msg.contains("running") && msg.contains("2020-01-01"), "{msg}");
        assert!(std::fs::read_to_string(root.join("tasks/a.md")).unwrap().contains("status: failed"));
        // c is not running anywhere that counts: it can be started
        call(r(), put_selection(&["c"])).await;
        let (st, body, _) = call(r(), start_req(json!({}))).await;
        assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        wait_for_log(&root, "stub finished");
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Start that cannot run is refused
    #[tokio::test]
    async fn start_is_refused_while_the_last_launcher_is_alive() {
        let root = task_repo("api-tasks-alive");
        let app = app_with_launcher(root.clone(), stub_launcher("api-tasks-alive-stub"));
        call(app.clone(), put_selection(&["a"])).await;
        let (st, body, _) = call(app.clone(), start_req(json!({}))).await;
        assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        // the stub sleeps 4 s: a second Start, with another task, is refused and changes nothing
        call(app.clone(), put_selection(&["c"])).await;
        let (st, body, _) = call(app.clone(), start_req(json!({}))).await;
        assert_eq!(st, StatusCode::CONFLICT);
        let msg = String::from_utf8_lossy(&body).to_string();
        assert!(msg.contains("still running"), "{msg}");
        assert!(std::fs::read_to_string(root.join("tasks/c.md")).unwrap().contains("status: done"));
        assert_eq!(get_json(app.clone(), "/api/tasks").await["selection"], json!(["c"]));
        wait_for_log(&root, "stub finished");
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Live Ingest run refuses a Batch
    #[tokio::test]
    async fn start_is_refused_while_an_ingest_run_is_live() {
        let root = task_repo("api-tasks-ingest-live");
        std::fs::create_dir_all(root.join("papers")).unwrap();
        std::fs::write(root.join("papers/a.pdf"), "%PDF-1.7 x").unwrap();
        let app = app_with_link(
            root.clone(),
            stub_launcher("api-tasks-ingest-live-batch"),
            stub_launcher("api-tasks-ingest-live-ingest"),
            tasks::Launcher::default_generator(),
            Arc::new(link::Link::new()),
        );
        call(app.clone(), put_selection(&["a"])).await;
        let (st, body, _) =
            call(app.clone(), post_json("/api/ingest/start", json!({ "pdfs": ["papers/a.pdf"] }))).await;
        assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        // the ingest stub sleeps 4 s: the Batch is refused, its task and the Selection are kept
        let (st, body, _) = call(app.clone(), start_req(json!({}))).await;
        assert_eq!(st, StatusCode::CONFLICT);
        let msg = String::from_utf8_lossy(&body).to_string();
        assert!(msg.contains(BATCH_INGEST_LIVE), "{msg}");
        assert!(std::fs::read_to_string(root.join("tasks/a.md")).unwrap().contains("status: failed"));
        assert_eq!(get_json(app.clone(), "/api/tasks").await["selection"], json!(["a"]));
        // once the run ends, the same Start works
        for _ in 0..600 {
            if get_json(app.clone(), "/api/ingest/status").await["live"] != json!(true) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let (st, body, _) = call(app.clone(), start_req(json!({}))).await;
        assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        wait_for_log(&root, "stub finished");
        let _ = std::fs::remove_dir_all(&root);
    }

    fn post_json(uri: &str, body: Value) -> Request<Body> {
        Request::post(uri).header("content-type", "application/json").body(Body::from(body.to_string())).unwrap()
    }

    // scenario: dashboard/Change set is reviewed by file
    // scenario: dashboard/Change sets are accepted or rejected
    #[tokio::test]
    async fn the_batch_review_routes_list_show_accept_and_reject_change_sets() {
        let root = task_repo("api-tasks-review");
        std::fs::create_dir_all(root.join("notes")).unwrap();
        std::fs::write(root.join("tasks/a.md"), task_doc("queued", "P_a", 0)).unwrap();
        std::fs::write(root.join("tasks/b.md"), task_doc("queued", "P_b", 0)).unwrap();
        std::fs::write(root.join("notes/n.md"), "one\n").unwrap();
        let date = "2099-02-03";
        tasks::test_change_set(
            &root,
            date,
            "a",
            0,
            "done",
            &[("notes/n.md", b"one\n")],
            &[("notes/n.md", b"two\n"), ("notes/a.md", b"a\n")],
        );
        tasks::test_change_set(&root, date, "b", 1, "done", &[], &[("notes/b.md", b"b\n")]);
        let r = || app_with_launcher(root.clone(), stub_launcher("api-tasks-review-stub"));

        let v = get_json(r(), "/api/tasks/review").await;
        assert_eq!(v["errors"], json!([]));
        assert_eq!(v["batches"][0]["date"], date);
        let tasks = v["batches"][0]["tasks"].as_array().unwrap();
        assert_eq!(tasks.iter().map(|t| t["task"].as_str().unwrap()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(
            tasks[0]["files"][1],
            json!({ "path": "notes/n.md", "kind": "changed", "generated": false, "before_bytes": 4, "after_bytes": 4 })
        );

        // a file's two sides, then the refusals: an unknown path (404) and a bad date (422)
        let v = get_json(r(), &format!("/api/tasks/review/file?date={date}&task=a&path=notes/n.md")).await;
        assert_eq!(
            (v["before"].as_str(), v["after"].as_str(), v["binary"].as_bool()),
            (Some("one\n"), Some("two\n"), Some(false))
        );
        let (st, _, _) = call(
            r(),
            Request::get(format!("/api/tasks/review/file?date={date}&task=a&path=notes/b.md"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let (st, _, _) =
            call(r(), Request::get("/api/tasks/review/file?date=tomorrow&task=a&path=x").body(Body::empty()).unwrap())
                .await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);

        // a changed file refuses the accept (409) and names it; nothing is written
        std::fs::write(root.join("notes/n.md"), "edited\n").unwrap();
        let (st, body, _) =
            call(r(), post_json("/api/tasks/review/accept", json!({ "date": date, "tasks": ["a"] }))).await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert!(String::from_utf8_lossy(&body).contains("notes/n.md"), "{}", String::from_utf8_lossy(&body));
        assert!(!root.join("notes/a.md").exists());
        // the other one is free to accept; the first is rejected
        let (st, body, _) =
            call(r(), post_json("/api/tasks/review/accept", json!({ "date": date, "tasks": ["b"] }))).await;
        assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap()["message"],
            format!("accepted: b (batch {date}); 1 file(s) copied into the Data root")
        );
        assert_eq!(std::fs::read_to_string(root.join("notes/b.md")).unwrap(), "b\n");
        let (st, body, _) = call(r(), post_json("/api/tasks/review/reject", json!({ "date": date }))).await;
        assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        assert_eq!(get_json(r(), "/api/tasks/review").await["batches"], json!([]));
        assert_eq!(std::fs::read_to_string(root.join("notes/n.md")).unwrap(), "edited\n");
        let listed = get_json(r(), "/api/tasks").await;
        assert_eq!(listed["tasks"][0]["status"], "rejected");
        assert_eq!(listed["tasks"][1]["status"], "accepted");
        let _ = std::fs::remove_dir_all(merlit_cli::dataroot::state_root(&root).unwrap());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn the_batch_log_is_appended_not_truncated() {
        let root = task_repo("api-tasks-append");
        let dir = dash_dir(&root);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("batch-{}.log", today())), "earlier run\n").unwrap();
        let r = || app_with_launcher(root.clone(), stub_launcher("api-tasks-append-stub"));
        call(r(), put_selection(&["a"])).await;
        let (st, body, _) = call(r(), start_req(json!({}))).await;
        assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        let log = wait_for_log(&root, "stub finished");
        assert!(log.starts_with("earlier run\n"), "{log}");
        assert!(log.contains("stub args:"), "{log}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A stand-in for `merlit tasks generate`: logs its arguments to `args.log` (beside the script),
    /// creates `tasks/<name>.md` in its working directory for each `created <name>` line of
    /// `out.txt`, prints `out.txt` and exits with the number in `code.txt` (0 when absent).
    /// Returns the launcher and the folder holding those files.
    fn stub_generator(name: &str, out: &str) -> (tasks::Launcher, PathBuf) {
        let dir = tmp(name);
        let script = dir.join("gen.py");
        std::fs::write(
            &script,
            "import os, sys\n\
             here = os.path.dirname(os.path.abspath(__file__))\n\
             open(os.path.join(here, 'args.log'), 'a').write(' '.join(sys.argv[1:]) + '\\n')\n\
             out = open(os.path.join(here, 'out.txt')).read()\n\
             for line in out.splitlines():\n\
             \x20   if line.startswith('created '):\n\
             \x20       open(os.path.join('tasks', line[8:] + '.md'), 'w').write('---\\nstatus: queued\\npaper: P\\n---\\nbody\\n')\n\
             sys.stdout.write(out)\n\
             code = os.path.join(here, 'code.txt')\n\
             sys.exit(int(open(code).read()) if os.path.exists(code) else 0)\n",
        )
        .unwrap();
        std::fs::write(dir.join("out.txt"), out).unwrap();
        (tasks::Launcher { program: "python".into(), args: vec![script.display().to_string()] }, dir)
    }

    fn post_empty(uri: &str) -> Request<Body> {
        Request::post(uri).body(Body::empty()).unwrap()
    }

    async fn json_of(res: (StatusCode, Vec<u8>, axum::http::HeaderMap)) -> (StatusCode, Value) {
        let v = serde_json::from_slice(&res.1).unwrap_or(Value::Null);
        (res.0, v)
    }

    /// `fixture` (one open issue) plus a decided issue, with a `tasks/` folder.
    fn issue_task_repo(name: &str) -> PathBuf {
        let root = fixture(name);
        std::fs::create_dir_all(root.join("tasks")).unwrap();
        std::fs::write(root.join("tasks/README.md"), "# Tasks\n").unwrap();
        std::fs::write(
            root.join("issues/2026-01-02_y.md"),
            "---\nstatus: decided\npaper: 2099_T_p\n---\n# Y\n\nBody.\n\n## Decision\n\n**Ruling (user, 2026-01-03):** fix it\n",
        )
        .unwrap();
        root
    }

    // scenario: dashboard/Made task joins the Selection
    #[tokio::test]
    async fn make_task_runs_the_generator_on_one_issue_and_selects_the_task() {
        let root = issue_task_repo("api-make-task");
        let name = merlit_core::issues::issue_task_name("2026-01-02_y");
        let (generator, dir) = stub_generator(
            "api-make-task-stub",
            &format!("created {name}\ngenerated 1 task(s), filed 0 issue(s); commit the new tasks before `run`\n"),
        );
        let r = || app_with_generator(root.clone(), tasks::Launcher::default_cli(), generator.clone());
        let (st, v) = json_of(call(r(), post_empty("/api/issues/2026-01-02_y/task")).await).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(v, json!({ "results": [{ "name": name, "outcome": "created" }] }));
        // the generator got the issue path, relative to the repository root it ran in
        assert_eq!(std::fs::read_to_string(dir.join("args.log")).unwrap().trim(), "--issue issues/2026-01-02_y.md");
        assert!(root.join(format!("tasks/{name}.md")).is_file());
        // the task is in the Selection, and the issue reports it
        let (_, v) = json_of(call(r(), Request::get("/api/tasks").body(Body::empty()).unwrap()).await).await;
        assert_eq!(v["selection"], json!([name]));
        let (_, v) =
            json_of(call(r(), Request::get("/api/issues/2026-01-02_y").body(Body::empty()).unwrap()).await).await;
        assert_eq!(v["issue"]["task"], json!({ "name": name, "status": "queued" }));
        let (_, v) = json_of(call(r(), Request::get("/api/issues").body(Body::empty()).unwrap()).await).await;
        let task_of =
            |id: &str| v["issues"].as_array().unwrap().iter().find(|i| i["id"] == id).unwrap()["task"].clone();
        assert_eq!(task_of("2026-01-02_y"), json!({ "name": name, "status": "queued" }));
        assert!(task_of("2026-01-01_x").is_null());
        // a second run finds it; the Selection keeps one entry
        std::fs::write(dir.join("out.txt"), format!("exists {name}\ngenerated 0 task(s), filed 0 issue(s)\n")).unwrap();
        let (st, v) = json_of(call(r(), post_empty("/api/issues/2026-01-02_y/task")).await).await;
        assert_eq!((st, &v), (StatusCode::OK, &json!({ "results": [{ "name": name, "outcome": "exists" }] })));
        assert_eq!(tasks::selection(&root), std::slice::from_ref(&name));
        // a skipped issue reports its reason and selects nothing
        std::fs::write(
            dir.join("out.txt"),
            "skipped issue-z-000000: issues/2026-01-01_x.md is not decided\ngenerated 0 task(s), filed 0 issue(s)\n",
        )
        .unwrap();
        let (st, v) = json_of(call(r(), post_empty("/api/issues/2026-01-01_x/task")).await).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(
            v,
            json!({ "results": [{ "name": "issue-z-000000", "outcome": "skipped", "reason": "issues/2026-01-01_x.md is not decided" }] })
        );
        assert_eq!(tasks::selection(&root), std::slice::from_ref(&name));
        // an unknown issue is a 404 and the generator does not run
        let runs = std::fs::read_to_string(dir.join("args.log")).unwrap().lines().count();
        for id in ["nope", "README"] {
            let (st, _, _) = call(r(), post_empty(&format!("/api/issues/{id}/task"))).await;
            assert_eq!(st, StatusCode::NOT_FOUND, "{id}");
        }
        assert_eq!(std::fs::read_to_string(dir.join("args.log")).unwrap().lines().count(), runs);
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Tasks are made from all decided issues
    #[tokio::test]
    async fn make_tasks_from_issues_runs_the_bulk_generator() {
        let root = issue_task_repo("api-make-tasks");
        std::fs::write(root.join("tasks/old.md"), task_doc("done", "P", 0)).unwrap();
        let (generator, dir) = stub_generator(
            "api-make-tasks-stub",
            "created issue-new-111111\nexists old\nskipped issue-bad-222222: issues/bad.md has no ruling\ngenerated 1 task(s), filed 0 issue(s)\n",
        );
        let r = || app_with_generator(root.clone(), tasks::Launcher::default_cli(), generator.clone());
        let (st, v) = json_of(call(r(), post_empty("/api/tasks/from-issues")).await).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(
            v,
            json!({ "results": [
                { "name": "issue-new-111111", "outcome": "created" },
                { "name": "old", "outcome": "exists" },
                { "name": "issue-bad-222222", "outcome": "skipped", "reason": "issues/bad.md has no ruling" },
            ] })
        );
        assert_eq!(std::fs::read_to_string(dir.join("args.log")).unwrap().trim(), "--issues");
        // created and existing tasks are selected, the skipped one is not
        assert_eq!(tasks::selection(&root), ["issue-new-111111", "old"]);
        // a generator that fails is an error with its message, and the Selection is kept
        std::fs::write(dir.join("out.txt"), "error: boom\n").unwrap();
        std::fs::write(dir.join("code.txt"), "1").unwrap();
        let (st, v) = json_of(call(r(), post_empty("/api/tasks/from-issues")).await).await;
        assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(v["error"].as_str().unwrap().contains("error: boom"), "{v}");
        assert_eq!(tasks::selection(&root), ["issue-new-111111", "old"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn mark_done_changes_only_the_status_of_a_decided_issue() {
        let root = issue_task_repo("api-mark-done");
        let r = || app(root.clone());
        let before = std::fs::read_to_string(root.join("issues/2026-01-02_y.md")).unwrap();
        let (st, v) = json_of(call(r(), post_empty("/api/issues/2026-01-02_y/done")).await).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(v["issue"]["status"], "done");
        assert_eq!(v["issue"]["decision"], "**Ruling (user, 2026-01-03):** fix it");
        let after = std::fs::read_to_string(root.join("issues/2026-01-02_y.md")).unwrap();
        assert_eq!(after, before.replacen("status: decided", "status: done", 1));
        // done, open and unknown issues are refused (409, 409, 404) and unchanged
        let open = std::fs::read_to_string(root.join("issues/2026-01-01_x.md")).unwrap();
        for (id, want) in [
            ("2026-01-02_y", StatusCode::CONFLICT),
            ("2026-01-01_x", StatusCode::CONFLICT),
            ("nope", StatusCode::NOT_FOUND),
            ("README", StatusCode::NOT_FOUND),
        ] {
            let (st, _, _) = call(r(), post_empty(&format!("/api/issues/{id}/done"))).await;
            assert_eq!(st, want, "{id}");
        }
        assert_eq!(std::fs::read_to_string(root.join("issues/2026-01-02_y.md")).unwrap(), after);
        assert_eq!(std::fs::read_to_string(root.join("issues/2026-01-01_x.md")).unwrap(), open);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn the_new_post_routes_keep_the_host_and_origin_guard() {
        let root = issue_task_repo("api-make-guard");
        let (generator, dir) = stub_generator("api-make-guard-stub", "created issue-g-000000\n");
        let r = || app_with_generator(root.clone(), tasks::Launcher::default_cli(), generator.clone());
        let before = std::fs::read_to_string(root.join("issues/2026-01-02_y.md")).unwrap();
        for uri in ["/api/issues/2026-01-02_y/task", "/api/issues/2026-01-02_y/done", "/api/tasks/from-issues"] {
            for (host, origin) in
                [("127.0.0.1:7878", "http://evil.example"), ("evil.example:7878", "http://127.0.0.1:7878")]
            {
                let req = Request::post(uri).header("host", host).header("origin", origin).body(Body::empty()).unwrap();
                let (st, _, _) = call(r(), req).await;
                assert_eq!(st, StatusCode::FORBIDDEN, "{uri} {host} {origin}");
            }
        }
        assert!(!dir.join("args.log").exists());
        assert_eq!(std::fs::read_to_string(root.join("issues/2026-01-02_y.md")).unwrap(), before);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn host_and_origin_must_be_this_dashboard() {
        let root = task_repo("api-guard");
        let r = || app_with_launcher(root.clone(), stub_launcher("api-guard-stub"));
        let req = |host: Option<&str>, origin: Option<&str>| {
            let mut b = Request::get("/api/tasks");
            if let Some(h) = host {
                b = b.header("host", h);
            }
            if let Some(o) = origin {
                b = b.header("origin", o);
            }
            b.body(Body::empty()).unwrap()
        };
        // allowed: loopback names with this port, no Origin or the same one, no headers at all
        for (h, o) in [
            (None, None),
            (Some("127.0.0.1:7878"), None),
            (Some("localhost:7878"), Some("http://localhost:7878")),
            (Some("[::1]:7878"), Some("http://127.0.0.1:7878")),
            (Some("LOCALHOST:7878"), None),
        ] {
            let (st, _, _) = call(r(), req(h, o)).await;
            assert_eq!(st, StatusCode::OK, "{h:?} {o:?}");
        }
        // refused: a rebinding name, another port, a foreign or opaque Origin
        for (h, o) in [
            (Some("evil.example:7878"), None),
            (Some("evil.example"), None),
            (Some("127.0.0.1"), None),
            (Some("127.0.0.1:9999"), None),
            (Some("127.0.0.1:7878"), Some("http://evil.example")),
            (Some("127.0.0.1:7878"), Some("http://127.0.0.1:9999")),
            (Some("127.0.0.1:7878"), Some("https://127.0.0.1:7878")),
            (Some("127.0.0.1:7878"), Some("null")),
        ] {
            let (st, _, _) = call(r(), req(h, o)).await;
            assert_eq!(st, StatusCode::FORBIDDEN, "{h:?} {o:?}");
        }
        // a cross-site Start changes nothing
        let a_before = std::fs::read_to_string(root.join("tasks/a.md")).unwrap();
        call(r(), put_selection(&["a"])).await;
        let evil = Request::post("/api/tasks/start")
            .header("host", "127.0.0.1:7878")
            .header("origin", "http://evil.example")
            .header("content-type", "application/json")
            .body(Body::from("{}"))
            .unwrap();
        let (st, _, _) = call(r(), evil).await;
        assert_eq!(st, StatusCode::FORBIDDEN);
        assert_eq!(std::fs::read_to_string(root.join("tasks/a.md")).unwrap(), a_before);
        assert!(!dash_file(&root, &format!("batch-{}.log", today())).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn serves_index() {
        let res = app(PathBuf::from(".")).oneshot(Request::get("/").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }
}
