//! The Log (glossary; `dashboard/Log shows what was done and how it went`): what the Dashboard was
//! asked to do and how it went, the errors, and the buttons the page reports. It is not the agent
//! activity list of link.rs, which is unchanged.
//!
//! Three kinds of entry, in one list newest first (`GET /api/log`):
//!
//! - **action**: a request that changes or starts something, with a plain name ("Create
//!   collection", "Save card <folder>"), who asked (`user`, or `agent` by the agent header) and
//!   `done`, `refused` (a 4xx answer) or `failed` (a 5xx one) with the server's reason. A
//!   Maintenance command, a Batch and an Ingest run also leave an entry when this server sees them
//!   end (`ended`);
//! - **error**: a failed `GET` (its path, never its query string) or an error the page reports. An
//!   identical error that comes again, with no action since, is one entry with a count and the time of
//!   the last one;
//! - **detail**: a button pressed or a box opened that sent nothing, reported by the page
//!   (`POST /api/log`, with the errors the page meets).
//!
//! [`layer`] sits over every route, inside the Host / Origin guard (a foreign page cannot fill the
//! Log) and outside the agent gate (a refused request of an agent is seen). It never reads a body or
//! a query string; the reason of a refusal is the server's own text, and it is dropped for the routes
//! that take a secret or typed text ([`Named::quiet`]). The newest `ACTIONS_MAX` actions and errors and,
//! apart, the newest `DETAILS_MAX` details are kept.
//!
//! The entries are kept in memory and appended, one JSON line each, to `log/log.jsonl` in the state
//! folder of the Data root by a thread of their own: a Log that cannot be written stops nothing. A
//! count that goes up appends the entry again under its `id`; the later line wins when the file is read.
//! The file is read back when the server starts (a line that does not parse is skipped) and rewritten
//! when it holds about twice what is kept.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};

use axum::{
    extract::{rejection::JsonRejection, FromRequestParts, MatchedPath, RawPathParams, Request, State},
    http::{HeaderMap, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};

use crate::link::{self, bounded};
use crate::{dto, error, tasks, AppState};

/// Actions and errors kept, and (apart) details kept.
pub const ACTIONS_MAX: usize = 1000;
pub const DETAILS_MAX: usize = 1000;
/// Longest name, label and error message of an entry, in characters.
const NAME_MAX: usize = 200;
/// Longest reason of an entry, in characters.
const REASON_MAX: usize = 500;
/// Most entries one `POST /api/log` takes.
const PAGE_ENTRIES_MAX: usize = 50;
/// Largest body of `POST /api/log`.
pub const BODY_MAX: usize = 64 * 1024;
/// Routes the page calls for the Log's own sake, and its tabs' bookkeeping: logging them would make
/// an entry of every entry. An agent's request to one of them is still logged, as a refusal.
const BOOKKEEPING: [&str; 3] = ["/api/link/tabs/{id}/focus", "/api/link/tabs/{id}/result", "/api/log"];
/// What the Log says of an agent's attempt to read or write it.
pub const LOG_REASON: &str = "the Log is not open to agents; the user reads it in the Dashboard";
/// What stands for the reason of a request whose reason may quote what was typed.
const QUIET_REASON: &str = "the reason is not kept in the Log";

#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogKind {
    Action,
    Error,
    Detail,
}

/// Who asked.
#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogSource {
    User,
    Agent,
}

impl LogSource {
    pub fn of(headers: &HeaderMap) -> LogSource {
        if link::is_agent(headers) {
            LogSource::Agent
        } else {
            LogSource::User
        }
    }
}

/// How an action went.
#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogOutcome {
    Done,
    /// Refused: a 4xx answer.
    Refused,
    /// Failed: a 5xx answer.
    Failed,
}

impl LogOutcome {
    fn of(status: StatusCode) -> LogOutcome {
        if status.is_server_error() {
            LogOutcome::Failed
        } else if status.is_client_error() {
            LogOutcome::Refused
        } else {
            LogOutcome::Done
        }
    }
}

/// One entry of the Log.
#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LogEntry {
    /// Rises with every new entry; an entry that is counted again keeps its own.
    pub id: u64,
    /// Local time, RFC 3339.
    pub time: String,
    pub kind: LogKind,
    /// The action, the failed request, or the label of the button or box.
    pub name: String,
    pub source: LogSource,
    /// Of an action; null for the other kinds.
    pub outcome: Option<LogOutcome>,
    /// What a done action made or changed, why it was refused or failed, or the message of an error; may be empty.
    pub reason: String,
    /// Times an error came, with no action between; 1 for the rest.
    pub count: u32,
    /// The time of the last of those; the time for the rest.
    pub last: String,
}

/// `GET /api/log`: the entries, newest first.
#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Debug, Serialize)]
pub struct LogView {
    pub entries: Vec<LogEntry>,
}

/// What the page reports: an error it met, or a button or box that sent nothing.
#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogPageKind {
    Detail,
    Error,
}

#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LogPageEntry {
    pub kind: LogPageKind,
    /// The button by its label, the box, or what the page was at when the error came.
    pub label: String,
    /// An error's message; a detail has none.
    #[serde(default)]
    pub message: String,
}

/// `POST /api/log`: at most 50 entries; a label or message longer than the limits is cut.
#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LogPageBody {
    pub entries: Vec<LogPageEntry>,
}

fn now() -> String {
    chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

#[derive(Default)]
struct Inner {
    next: u64,
    /// Oldest first.
    entries: VecDeque<LogEntry>,
}

impl Inner {
    /// Add `entry`, and drop the oldest ones over the limits.
    fn push(&mut self, entry: LogEntry) {
        self.next = self.next.max(entry.id + 1);
        self.entries.push_back(entry);
        for (detail, max) in [(false, ACTIONS_MAX), (true, DETAILS_MAX)] {
            let mut over =
                self.entries.iter().filter(|e| (e.kind == LogKind::Detail) == detail).count().saturating_sub(max);
            self.entries.retain(|e| {
                let drop = over > 0 && (e.kind == LogKind::Detail) == detail;
                over -= usize::from(drop);
                !drop
            });
        }
    }
}

enum Message {
    Append(LogEntry),
    /// Answered when everything before it is written (tests).
    #[cfg(test)]
    Flush(mpsc::Sender<()>),
}

pub struct Log {
    inner: Arc<Mutex<Inner>>,
    /// None: the entries are kept in memory only.
    writer: Option<mpsc::Sender<Message>>,
}

impl Log {
    /// The Log kept in `path` (read now), or in memory only.
    pub fn new(path: Option<PathBuf>) -> Log {
        let Some(path) = path else {
            return Log { inner: Arc::default(), writer: None };
        };
        let (inner, lines, unterminated) = read(&path);
        let inner = Arc::new(Mutex::new(inner));
        let (tx, rx) = mpsc::channel();
        let shared = inner.clone();
        std::thread::spawn(move || write_loop(&path, &shared, &rx, lines, unterminated));
        Log { inner, writer: Some(tx) }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The entries, newest first.
    pub fn entries(&self) -> Vec<LogEntry> {
        self.lock().entries.iter().rev().cloned().collect()
    }

    fn record(&self, kind: LogKind, name: String, source: LogSource, outcome: Option<LogOutcome>, reason: String) {
        let (name, reason, time) = (bounded(name, NAME_MAX), bounded(reason, REASON_MAX), now());
        let entry = {
            let mut inner = self.lock();
            // An error that comes again, with no action since, is counted: two polls that fail in turn
            // are two entries, not a full Log.
            let since = inner.entries.iter().rposition(|e| e.kind == LogKind::Action).map_or(0, |at| at + 1);
            let same = |e: &LogEntry| e.kind == LogKind::Error && e.name == name && e.reason == reason;
            let again = (kind == LogKind::Error).then(|| inner.entries.iter().skip(since).position(same)).flatten();
            match again.map(|at| since + at) {
                Some(at) => {
                    let e = &mut inner.entries[at];
                    e.count += 1;
                    e.last = time;
                    e.clone()
                }
                None => {
                    let id = inner.next.max(1); // from 1: 0 is "nothing seen yet" to the page
                    let entry =
                        LogEntry { id, time: time.clone(), kind, name, source, outcome, reason, count: 1, last: time };
                    inner.push(entry.clone());
                    entry
                }
            }
        };
        if let Some(writer) = &self.writer {
            // The thread ends only with the Log.
            let _ = writer.send(Message::Append(entry));
        }
    }

    /// An action, with how it went.
    pub fn action(&self, name: impl Into<String>, source: LogSource, outcome: LogOutcome, reason: impl Into<String>) {
        self.record(LogKind::Action, name.into(), source, Some(outcome), reason.into());
    }

    /// An error.
    pub fn error(&self, name: impl Into<String>, source: LogSource, message: impl Into<String>) {
        self.record(LogKind::Error, name.into(), source, None, message.into());
    }

    fn detail(&self, label: String) {
        self.record(LogKind::Detail, label, LogSource::User, None, String::new());
    }

    /// Wait until what was logged so far is in the file.
    #[cfg(test)]
    pub fn flush(&self) {
        if let Some(writer) = &self.writer {
            let (tx, rx) = mpsc::channel();
            writer.send(Message::Flush(tx)).unwrap();
            rx.recv().unwrap();
        }
    }
}

/// The entries of the file (a later line of an `id` wins), the lines it holds, and whether its last
/// line lacks its line end (the write was cut short): a missing or unreadable file is empty.
fn read(path: &Path) -> (Inner, usize, bool) {
    let Ok(bytes) = fs::read(path) else {
        return (Inner::default(), 0, false);
    };
    let (mut by_id, mut lines) = (BTreeMap::new(), 0);
    for line in bytes.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
        lines += 1;
        if let Ok(entry) = serde_json::from_slice::<LogEntry>(line) {
            by_id.insert(entry.id, entry);
        }
    }
    let mut inner = Inner::default();
    for entry in by_id.into_values() {
        inner.push(entry);
    }
    (inner, lines, !bytes.is_empty() && !bytes.ends_with(b"\n"))
}

/// The thread that writes: appends each entry, and rewrites the file with what is kept when it holds
/// about twice the limits. A write that fails is lost and the next one tries again.
fn write_loop(
    path: &Path,
    shared: &Mutex<Inner>,
    rx: &mpsc::Receiver<Message>,
    mut lines: usize,
    mut unterminated: bool,
) {
    let mut file: Option<fs::File> = None;
    for message in rx {
        // Without the test-only `Flush`, `Append` is all there is.
        #[cfg_attr(not(test), allow(clippy::infallible_destructuring_match))]
        let entry = match message {
            Message::Append(entry) => entry,
            #[cfg(test)]
            Message::Flush(done) => {
                let _ = done.send(());
                continue;
            }
        };
        if file.is_none() {
            let _ = path.parent().map(fs::create_dir_all);
            file = fs::OpenOptions::new().create(true).append(true).open(path).ok();
        }
        let Some(open) = file.as_mut() else { continue };
        let mut line = serde_json::to_string(&entry).unwrap_or_default();
        if std::mem::take(&mut unterminated) {
            line.insert(0, '\n');
        }
        line.push('\n');
        if open.write_all(line.as_bytes()).is_err() {
            file = None;
            continue;
        }
        lines += 1;
        if lines > 2 * (ACTIONS_MAX + DETAILS_MAX) {
            file = None;
            let kept: Vec<LogEntry> =
                shared.lock().unwrap_or_else(|e| e.into_inner()).entries.iter().cloned().collect();
            let text: String = kept.iter().filter_map(|e| serde_json::to_string(e).ok()).map(|l| l + "\n").collect();
            let tmp = path.with_extension("jsonl.tmp");
            if fs::write(&tmp, text).and_then(|()| fs::rename(&tmp, path)).is_ok() {
                lines = kept.len();
            }
        }
    }
}

// ---- Naming the requests ----

/// A request that changes or starts something, by the route the router matched.
struct Named {
    method: &'static str,
    route: &'static str,
    /// The first parameter of the route, percent-decoded, goes where `{}` stands.
    name: &'static str,
    /// The reason of a refusal or a failure may quote what was typed or a secret: it is not kept.
    quiet: bool,
}

const fn named(method: &'static str, route: &'static str, name: &'static str) -> Named {
    Named { method, route, name, quiet: false }
}

const NAMES: &[Named] = &[
    named("PUT", "/api/papers/{folder}/meta", "Save card {}"),
    named("POST", "/api/papers/{folder}/figures/open", "Open the figures of {} in digiplot"),
    named("POST", "/api/papers/{folder}/figures/import", "Import a Digitisation of {}"),
    named("POST", "/api/papers/{folder}/figures/verify", "Mark the figures of {} verified"),
    named("POST", "/api/papers/{folder}/pdfcraft", "Open the PDF of {} in PdfCraft"),
    named("POST", "/api/papers/{folder}/open", "Open the PDF of {}"),
    named("POST", "/api/papers/{folder}/reveal", "Reveal the folder of {}"),
    named("POST", "/api/authors/fetch", "Fetch author details"),
    named("POST", "/api/authors/accept", "Accept author proposals"),
    named("PUT", "/api/authors/{name}", "Edit author {}"),
    named("DELETE", "/api/authors/{name}", "Remove author {}"),
    named("POST", "/api/tags", "Add tag"),
    named("PUT", "/api/tags/{name}", "Edit tag {}"),
    named("DELETE", "/api/tags/{name}", "Remove tag {}"),
    named("POST", "/api/collections", "Create collection"),
    named("PUT", "/api/collections/{id}", "Edit collection {}"),
    named("DELETE", "/api/collections/{id}", "Delete collection {}"),
    named("POST", "/api/collections/{id}/papers/add", "Add papers to collection {}"),
    named("POST", "/api/collections/{id}/papers/remove", "Remove papers from collection {}"),
    named("POST", "/api/references", "Add Listed reference"),
    named("POST", "/api/references/import/preview", "Read a file of references"),
    named("POST", "/api/references/import", "Import Listed references"),
    named("PUT", "/api/references/{key}", "Edit Listed reference {}"),
    named("DELETE", "/api/references/{key}", "Remove Listed reference {}"),
    named("POST", "/api/issues/{id}/ruling", "Save the Ruling of issue {}"),
    named("POST", "/api/issues/{id}/task", "Make the task of issue {}"),
    named("POST", "/api/issues/{id}/done", "Mark issue {} done"),
    named("POST", "/api/tasks/from-issues", "Make tasks from the decided issues"),
    named("PUT", "/api/tasks/selection", "Save the task Selection"),
    named("POST", "/api/tasks/start", "Start a Batch"),
    named("POST", "/api/tasks/review/accept", "Accept the Change sets of a Batch"),
    named("POST", "/api/tasks/review/reject", "Reject the Change sets of a Batch"),
    named("POST", "/api/ingest/upload", "Upload PDFs"),
    named("POST", "/api/ingest/remove", "Remove a Loose PDF"),
    named("POST", "/api/ingest/start", "Start an Ingest run"),
    named("PUT", "/api/settings", "Save settings"),
    named("PUT", "/api/settings/data-root", "Change the Data root"),
    named("PUT", "/api/settings/word", "Turn the Word pane on or off"),
    // the key is in the body and the typed value may be in the reason
    Named { quiet: true, ..named("PUT", "/api/keys/{name}", "Set API key {}") },
    named("DELETE", "/api/keys/{name}", "Clear API key {}"),
    Named { quiet: true, ..named("PUT", "/api/crossref/mailto", "Save the Contact e-mail") },
    named("POST", "/api/crossref/test", "Test Crossref"),
    named("POST", "/api/openalex/test", "Test OpenAlex"),
    named("POST", "/api/maintenance/{command}", "Start Maintenance command {}"),
    named("POST", "/api/link/command", "Screen command"),
    named("POST", "/api/link/pause", "Pause the Dashboard link"),
    named("POST", "/api/link/resume", "Resume the Dashboard link"),
    named("POST", "/api/link/confirm", "Ask for a Confirm request"),
    named("POST", "/api/link/confirm/{id}/accept", "Accept a Confirm request"),
    named("POST", "/api/link/confirm/{id}/reject", "Reject a Confirm request"),
];

fn name_of(method: &Method, route: Option<&str>) -> Option<&'static Named> {
    let route = route?;
    NAMES.iter().find(|n| n.method == method.as_str() && n.route == route)
}

/// Is `route` one the page calls for bookkeeping?
fn is_bookkeeping(route: Option<&str>) -> bool {
    route.is_some_and(|r| BOOKKEEPING.contains(&r))
}

/// What a handler says of its request when the status does not (or says better): the name, who it was
/// done for, how it went. It is not sent to the client.
#[derive(Clone, Default)]
pub struct Note {
    pub name: Option<String>,
    pub source: Option<LogSource>,
    pub outcome: Option<(LogOutcome, String)>,
}

/// `res` with `note`, read by [`layer`].
pub fn noted(mut res: Response, note: Note) -> Response {
    res.extensions_mut().insert(note);
    res
}

// ---- The layer ----

/// What is known of a request before it runs.
struct Asked {
    method: Method,
    path: String,
    route: Option<String>,
    /// The first parameter of the route, percent-decoded.
    target: Option<String>,
    source: LogSource,
}

/// Layer over every route (see the module docs): after the answer, the request is logged. A request
/// that changes something runs in a task of its own, so it is logged also when the client stops waiting.
pub async fn layer(State(st): State<Arc<Log>>, req: Request, next: Next) -> Response {
    let log = st;
    let route = req.extensions().get::<MatchedPath>().map(|p| p.as_str().to_string());
    let source = LogSource::of(req.headers());
    if is_bookkeeping(route.as_deref()) && source == LogSource::User {
        return next.run(req).await;
    }
    let read = matches!(*req.method(), Method::GET | Method::HEAD);
    let (mut parts, body) = req.into_parts();
    let target = if read {
        None
    } else {
        // The path as the router read it (percent-decoded), as the handler gets it.
        RawPathParams::from_request_parts(&mut parts, &())
            .await
            .ok()
            .and_then(|params| params.iter().next().map(|(_, value)| value.to_string()))
    };
    let asked = Asked { method: parts.method.clone(), path: parts.uri.path().to_string(), route, target, source };
    let req = Request::from_parts(parts, body);
    if read {
        let res = next.run(req).await;
        return finish(&log, asked, res).await;
    }
    let name = fallback_name(&asked);
    let task = tokio::spawn({
        let log = log.clone();
        async move {
            let res = next.run(req).await;
            finish(&log, asked, res).await
        }
    });
    task.await.unwrap_or_else(|e| {
        // The handler stopped: it may or may not have done its part.
        log.action(name, source, LogOutcome::Failed, e.to_string());
        error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
    })
}

fn fallback_name(asked: &Asked) -> String {
    format!("{} {}", asked.method, asked.path)
}

/// Log the request that was answered with `res`; the answer goes on unchanged.
async fn finish(log: &Log, asked: Asked, res: Response) -> Response {
    let status = res.status();
    let note = res.extensions().get::<Note>().cloned().unwrap_or_default();
    let refused_agent =
        asked.source == LogSource::Agent && matches!(status, StatusCode::FORBIDDEN | StatusCode::LOCKED);
    let read = matches!(asked.method, Method::GET | Method::HEAD);
    // A read that works, and a page asset that is not there, leave nothing.
    let silent = if read {
        !status.is_client_error() && !status.is_server_error() || (!asked.path.starts_with("/api/") && !refused_agent)
    } else {
        false
    };
    if silent {
        return res;
    }
    let (res, reason) = link::with_reason(res).await;
    let source = note.source.unwrap_or(asked.source);
    if read && !refused_agent {
        let message = if reason.is_empty() { status.to_string() } else { format!("{}: {reason}", status.as_u16()) };
        log.error(fallback_name(&asked), source, message);
        return res;
    }
    let route = asked.route.as_deref();
    let table = name_of(&asked.method, route);
    let name = note.name.unwrap_or_else(|| match (table, &asked.target) {
        (Some(n), Some(target)) => n.name.replace("{}", target),
        (Some(n), None) => n.name.replace(" {}", "").replace("{}", ""),
        (None, _) => fallback_name(&asked),
    });
    let (outcome, reason) = note.outcome.unwrap_or_else(|| {
        let quiet = table.is_some_and(|n| n.quiet) && !reason.is_empty();
        let done = status.is_success().then(|| link::note_of(&res)).flatten();
        (LogOutcome::of(status), if quiet { QUIET_REASON.to_string() } else { done.unwrap_or(reason) })
    });
    log.action(name, source, outcome, reason);
    res
}

// ---- Routes ----

/// `GET /api/log`.
pub async fn list(State(st): State<AppState>) -> Response {
    dto::sorted(&LogView { entries: st.log.entries() }).into_response()
}

/// `POST /api/log`: the page's details and errors. 204; 422 for an entry of another shape, an empty
/// label or more than `PAGE_ENTRIES_MAX` entries, 400 / 413 / 415 for the body.
pub async fn add(State(st): State<AppState>, body: Result<Json<LogPageBody>, JsonRejection>) -> Response {
    let Json(body) = match body {
        Ok(body) => body,
        Err(e) => return error(e.status(), e.body_text()),
    };
    if body.entries.len() > PAGE_ENTRIES_MAX {
        return error(StatusCode::UNPROCESSABLE_ENTITY, format!("at most {PAGE_ENTRIES_MAX} entries at a time"));
    }
    if body.entries.iter().any(|e| e.label.trim().is_empty()) {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "an entry has no label");
    }
    for entry in body.entries {
        match entry.kind {
            LogPageKind::Detail => st.log.detail(entry.label),
            LogPageKind::Error => st.log.error(entry.label, LogSource::User, entry.message),
        }
    }
    StatusCode::NO_CONTENT.into_response()
}

// ---- The end of a run ----

/// What the Log says of a launcher that ended with `exit` (None: it could not be read).
fn exit_text(exit: Option<std::process::ExitStatus>) -> (LogOutcome, String) {
    match exit.map(|e| (e.success(), e.code())) {
        Some((true, _)) => (LogOutcome::Done, "the launcher exited with code 0".into()),
        Some((false, Some(code))) => (LogOutcome::Failed, format!("the launcher exited with code {code}")),
        Some((false, None)) => (LogOutcome::Failed, "the launcher was stopped by a signal".into()),
        None => (LogOutcome::Failed, "how the launcher ended could not be read".into()),
    }
}

/// Tells the Log that a Batch started by `source` ended.
pub fn batch_ended(log: Arc<Log>, source: LogSource) -> tasks::EndHook {
    Box::new(move |exit| {
        let (outcome, reason) = exit_text(exit);
        log.action("Batch ended", source, outcome, reason);
    })
}

/// Tells the Log that an Ingest run started by `source` ended: the exit of the launcher and the
/// final result it wrote in `status` (the run's status file), when it wrote one.
pub fn ingest_ended(log: Arc<Log>, source: LogSource, status: PathBuf) -> tasks::EndHook {
    Box::new(move |exit| {
        let (mut outcome, mut reason) = exit_text(exit);
        let result = fs::read(&status)
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .map(|v| v["final"].clone())
            .filter(|f| f.is_object());
        if let Some(result) = result {
            if result["ok"].as_bool() == Some(true) {
                reason.push_str("; the final steps were done");
            } else {
                outcome = LogOutcome::Failed;
                reason.push_str(&format!(
                    "; the final steps failed: {}",
                    result["output"].as_str().unwrap_or_default().trim()
                ));
            }
        }
        log.action("Ingest run ended", source, outcome, reason);
    })
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::time::{Duration, Instant};

    use axum::body::Body;
    use axum::http::Request;
    use axum::Router;
    use serde_json::{json, Value};

    use super::*;
    use crate::link::tests::{base, get_, json_, post_, raw_, send, waiting_build};

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("merlit-log-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The app on a base, whose Log is `log`; its launchers start nothing.
    fn app_on(root: &Path, log: &Arc<Log>) -> Router {
        let none = tasks::Launcher { program: "no-such-launcher".into(), args: vec![] };
        let link = Arc::new(link::Link::new());
        crate::app_with_log(root.to_path_buf(), none.clone(), none.clone(), none, link, log.clone())
    }

    async fn entries(app: &Router) -> Vec<Value> {
        let (st, v) = send(app, get_("/api/log")).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        v["entries"].as_array().unwrap().clone()
    }

    fn field<'a>(e: &'a Value, f: &str) -> &'a str {
        e[f].as_str().unwrap_or_else(|| panic!("{f} of {e}"))
    }

    /// The entry named `name`.
    fn named_entry(all: &[Value], name: &str) -> Value {
        all.iter().find(|e| e["name"] == name).unwrap_or_else(|| panic!("no entry {name} in {all:#?}")).clone()
    }

    // scenario: dashboard/Action is logged with its result
    #[tokio::test]
    async fn an_action_is_logged_with_its_name_source_and_result() {
        let root = base("log-action");
        let log = Arc::new(Log::new(None));
        let app = app_on(&root, &log);
        let (st, _) = send(&app, json_("POST", "/api/collections", Some(json!({ "name": "Mine" })), false)).await;
        assert_eq!(st, StatusCode::CREATED);
        let (st, _) =
            send(&app, json_("PUT", "/api/papers/2099_T_p/meta", Some(json!({ "title": "Saved" })), false)).await;
        assert_eq!(st, StatusCode::OK);
        // refused (4xx) and failed (5xx)
        let (st, _) = send(&app, json_("PUT", "/api/collections/none", Some(json!({ "name": "X" })), false)).await;
        assert!(st.is_client_error(), "{st}");
        // a read that works leaves nothing
        send(&app, get_("/api/papers")).await;
        let all = entries(&app).await;
        let created = named_entry(&all, "Create collection");
        assert_eq!(created["id"], 1, "the page takes 0 for nothing seen yet");
        assert_eq!(
            (field(&created, "kind"), field(&created, "source"), field(&created, "outcome")),
            ("action", "user", "done")
        );
        assert!(field(&created, "reason").contains("Mine"), "it says which one: {created}");
        let saved = named_entry(&all, "Save card 2099_T_p");
        assert_eq!(field(&saved, "outcome"), "done");
        let refused = named_entry(&all, "Edit collection none");
        assert_eq!(field(&refused, "outcome"), "refused");
        assert!(!field(&refused, "reason").is_empty(), "{refused}");
        // newest first, and nothing else is there (no entry of the reads or of the page's own calls)
        assert_eq!(all.len(), 3, "{all:#?}");
        assert_eq!(field(&all[0], "name"), "Edit collection none");
        // an agent's write is the agent's
        let (st, _) =
            send(&app, json_("PUT", "/api/papers/2099_T_p/meta", Some(json!({ "title": "By agent" })), true)).await;
        assert_eq!(st, StatusCode::OK);
        let all = entries(&app).await;
        assert_eq!((field(&all[0], "name"), field(&all[0], "source")), ("Save card 2099_T_p", "agent"));
        // the Log's own routes are not logged when the page calls them
        let (st, _) = send(&app, json_("POST", "/api/log", Some(json!({ "entries": [] })), false)).await;
        assert_eq!(st, StatusCode::NO_CONTENT);
        assert_eq!(entries(&app).await.len(), 4);
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Action is logged with its result
    #[tokio::test]
    async fn a_failed_action_says_why_and_a_request_the_client_drops_is_logged() {
        let root = base("log-failed");
        let log = Arc::new(Log::new(None));
        let app = app_on(&root, &log);
        // 503: no PdfCraft is set up
        let (st, v) = send(&app, json_("POST", "/api/papers/2099_T_p/pdfcraft", Some(json!({})), false)).await;
        assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);
        let all = entries(&app).await;
        let failed = named_entry(&all, "Open the PDF of 2099_T_p in PdfCraft");
        assert_eq!(field(&failed, "outcome"), "failed");
        assert_eq!(field(&failed, "reason"), field(&v, "error"));
        // the client stops waiting for a save that is slow: the save is logged all the same
        crate::cardmeta::stub_build(&root, waiting_build);
        let slow = app.clone();
        let request = tokio::spawn(async move {
            send(&slow, json_("PUT", "/api/papers/2099_T_p/meta", Some(json!({ "title": "Slow" })), false)).await
        });
        let started = root.join("tools/base/started");
        let end = Instant::now() + Duration::from_secs(30);
        while !started.exists() {
            assert!(Instant::now() < end, "the save does not start");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());
        assert!(!entries(&app).await.iter().any(|e| e["name"] == "Save card 2099_T_p"));
        fs::write(root.join("tools/base/go"), "x").unwrap();
        assert_eq!(field(&entry_named(&app, "Save card 2099_T_p").await, "outcome"), "done");
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Action is logged with its result
    #[test]
    fn a_route_that_is_not_a_get_has_a_name_or_is_bookkeeping() {
        let registered = crate::link::tests::registered();
        assert!(registered.len() > 50);
        for (method, route) in &registered {
            if method == "GET" {
                continue;
            }
            let named = NAMES.iter().any(|n| n.method == method && n.route == route);
            assert!(
                named || BOOKKEEPING.contains(&route.as_str()),
                "{method} {route} has no name in log.rs: add it to NAMES, or to BOOKKEEPING"
            );
        }
        // no name for a route that is gone, and no `{}` where the route has no parameter
        for n in NAMES {
            assert!(
                registered.contains(&(n.method.to_string(), n.route.to_string())),
                "{} {} is not a route",
                n.method,
                n.route
            );
            assert!(!n.name.contains("{}") || n.route.contains('{'), "{} {}", n.method, n.route);
        }
        for route in BOOKKEEPING {
            assert!(registered.iter().any(|(_, r)| r == route), "{route} is not a route");
        }
    }

    // scenario: dashboard/Action is logged with its result
    #[tokio::test]
    async fn what_an_agent_asks_and_the_user_accepts_is_logged_as_the_agents_and_a_screen_command_by_its_name() {
        let root = base("log-confirm");
        let log = Arc::new(Log::new(None));
        let app = app_on(&root, &log);
        // a screen command with no tab: refused, named, its arguments not kept
        let command = json!({ "command": "refresh", "args": { "text": "typed-in-a-box" } });
        let (st, _) = send(&app, json_("POST", "/api/link/command", Some(command), true)).await;
        assert_eq!(st, StatusCode::CONFLICT);
        let refused = named_entry(&entries(&app).await, "Screen command refresh");
        assert_eq!((field(&refused, "source"), field(&refused, "outcome")), ("agent", "refused"));
        assert!(!refused.to_string().contains("typed-in-a-box"));
        // pause and resume are actions of the user
        send(&app, post_("/api/link/pause")).await;
        send(&app, post_("/api/link/resume")).await;
        let tab = crate::link::tests::open_tab(&app, 1).await;
        let ask = json!({ "action": "done", "issue": "decided" });
        let (st, asked) = send(&app, json_("POST", "/api/link/confirm", Some(ask), true)).await;
        assert_eq!(st, StatusCode::OK, "{asked}");
        let id = asked["id"].as_str().unwrap();
        let (st, ended) =
            send(&app, json_("POST", &format!("/api/link/confirm/{id}/accept"), Some(json!({ "tab": tab.id })), false))
                .await;
        assert_eq!((st, &ended["state"]), (StatusCode::OK, &json!("done")), "{ended}");
        let all = entries(&app).await;
        let asked = named_entry(&all, "Ask for a Confirm request");
        assert_eq!((field(&asked, "source"), field(&asked, "outcome")), ("agent", "done"));
        let accepted = named_entry(&all, "Confirmed for the agent: Mark done issue decided");
        assert_eq!((field(&accepted, "source"), field(&accepted, "outcome")), ("agent", "done"));
        for name in ["Pause the Dashboard link", "Resume the Dashboard link"] {
            assert_eq!(field(&named_entry(&all, name), "source"), "user");
        }
        // the tab's own bookkeeping is not logged
        let before = all.len();
        send(&app, json_("POST", &format!("/api/link/tabs/{}/focus", tab.id), Some(json!({ "at": 5 })), false)).await;
        assert_eq!(entries(&app).await.len(), before);
        // the issue is done now: a second request is refused
        let (st, asked) =
            send(&app, json_("POST", "/api/link/confirm", Some(json!({ "action": "done", "issue": "decided" })), true))
                .await;
        assert_eq!(st, StatusCode::CONFLICT, "{asked}");
        assert_eq!(field(&entries(&app).await[0], "outcome"), "refused");
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Run is logged at both ends
    #[tokio::test]
    async fn a_maintenance_command_is_logged_when_it_starts_and_when_it_ends() {
        let root = base("log-maint");
        let log = Arc::new(Log::new(None));
        let app = app_on(&root, &log);
        let (st, _) = send(&app, post_("/api/maintenance/check")).await;
        assert_eq!(st, StatusCode::ACCEPTED);
        let end = Instant::now() + Duration::from_secs(60);
        let all = loop {
            let all = entries(&app).await;
            if all.iter().any(|e| e["name"] == "Maintenance check ended") {
                break all;
            }
            assert!(Instant::now() < end, "no end entry: {all:#?}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        let started = named_entry(&all, "Start Maintenance command check");
        assert_eq!((field(&started, "outcome"), field(&started, "source")), ("done", "user"));
        assert_eq!(field(&named_entry(&all, "Maintenance check ended"), "outcome"), "done");
        // a command that fails says why
        crate::cardmeta::stub_build(&root, |_, args, out| {
            let _ = write!(out, "cannot write {}", args[0]);
            1
        });
        send(&app, post_("/api/maintenance/rebuild")).await;
        let end = Instant::now() + Duration::from_secs(60);
        let all = loop {
            let all = entries(&app).await;
            if all.iter().any(|e| e["name"] == "Maintenance rebuild ended") {
                break all;
            }
            assert!(Instant::now() < end, "no end entry: {all:#?}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        let ended = named_entry(&all, "Maintenance rebuild ended");
        assert_eq!(field(&ended, "outcome"), "failed");
        assert_eq!(field(&ended, "reason"), "not built: INDEX.md, library.bib");
        let _ = fs::remove_dir_all(&root);
    }

    /// A launcher that exits with `code` after writing `final_` in the status file it is given.
    fn launcher(root: &Path, name: &str, code: i32, final_: &str) -> tasks::Launcher {
        let script = root.join(format!("tools/{name}.py"));
        fs::write(
            &script,
            format!(
                "import json, sys\nif 'run' in sys.argv:\n    p = sys.argv[sys.argv.index('run') + 1]\n    d = json.load(open(p))\n    d['final'] = {final_}\n    json.dump(d, open(p, 'w'))\nsys.exit({code})\n"
            ),
        )
        .unwrap();
        tasks::Launcher { program: "python".into(), args: vec![script.display().to_string()] }
    }

    /// Wait for the entry `name` and answer it.
    async fn entry_named(app: &Router, name: &str) -> Value {
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            let all = entries(app).await;
            if let Some(e) = all.iter().find(|e| e["name"] == name) {
                return e.clone();
            }
            assert!(Instant::now() < end, "no entry {name}: {all:#?}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    // scenario: dashboard/Run is logged at both ends
    #[tokio::test]
    async fn a_batch_and_an_ingest_run_are_logged_at_both_ends() {
        let root = base("log-runs");
        let log = Arc::new(Log::new(None));
        let link = Arc::new(link::Link::new());
        let ingest = launcher(&root, "ingest", 3, r#"{'ok': False, 'output': 'build broke'}"#);
        let batch = launcher(&root, "batch", 0, "None");
        let app =
            crate::app_with_log(root.clone(), batch, ingest, tasks::Launcher::default_generator(), link, log.clone());
        // a Batch whose launcher exits 0
        let (st, v) = send(&app, json_("POST", "/api/tasks/start", Some(json!({ "ocr_cap": 0 })), false)).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        let started = entry_named(&app, "Start a Batch").await;
        assert_eq!(field(&started, "outcome"), "done");
        let ended = entry_named(&app, "Batch ended").await;
        assert_eq!((field(&ended, "outcome"), field(&ended, "source")), ("done", "user"));
        assert_eq!(field(&ended, "reason"), "the launcher exited with code 0");
        // an Ingest run whose launcher fails and writes a failed final result
        let (st, v) =
            send(&app, json_("POST", "/api/ingest/start", Some(json!({ "pdfs": ["papers/loose.pdf"] })), false)).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(field(&entry_named(&app, "Start an Ingest run").await, "outcome"), "done");
        let ended = entry_named(&app, "Ingest run ended").await;
        let reason = field(&ended, "reason");
        assert_eq!(field(&ended, "outcome"), "failed", "{reason}");
        assert!(reason.contains("exited with code 3") && reason.contains("build broke"), "{reason}");
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Error is logged
    #[tokio::test]
    async fn a_failed_get_is_an_error_without_its_query_and_a_repeat_is_counted() {
        let root = base("log-error");
        let log = Arc::new(Log::new(None));
        let app = app_on(&root, &log);
        // a successful GET leaves none
        send(&app, get_("/api/search?q=flash")).await;
        assert!(entries(&app).await.is_empty());
        for _ in 0..3 {
            let (st, _) = send(&app, get_("/api/pdf/none?token=sekrit")).await;
            assert_eq!(st, StatusCode::NOT_FOUND);
        }
        let all = entries(&app).await;
        assert_eq!(all.len(), 1, "{all:#?}");
        let e = &all[0];
        assert_eq!((field(e, "kind"), field(e, "name")), ("error", "GET /api/pdf/none"));
        assert_eq!(e["count"], 3);
        assert!(e["outcome"].is_null());
        assert!(!field(e, "reason").contains("sekrit") && !field(e, "name").contains("sekrit"));
        assert!(field(e, "reason").starts_with("404"), "{e}");
        // another error starts a new entry; the two that come in turn after that are counted
        for _ in 0..2 {
            send(&app, get_("/api/papers/none")).await;
            send(&app, get_("/api/pdf/none")).await;
        }
        let all = entries(&app).await;
        let counts: Vec<_> = all.iter().map(|e| (field(e, "name"), e["count"].as_u64().unwrap())).collect();
        assert_eq!(counts, [("GET /api/papers/none", 2), ("GET /api/pdf/none", 5)]);
        // after an action it is a new entry
        send(&app, json_("POST", "/api/collections", Some(json!({ "name": "Mine" })), false)).await;
        send(&app, get_("/api/pdf/none")).await;
        assert_eq!(entries(&app).await.len(), 4);
        // a file the page asks for and is not there is no error of the API
        send(&app, get_("/missing.png")).await;
        assert_eq!(entries(&app).await.len(), 4);
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Error is logged
    #[tokio::test]
    async fn the_page_reports_details_and_errors_within_bounds() {
        let root = base("log-page");
        let log = Arc::new(Log::new(None));
        let app = app_on(&root, &log);
        let long = "x".repeat(2000);
        let body = json!({ "entries": [
            { "kind": "detail", "label": "Button: Add papers" },
            { "kind": "error", "label": "TypeError", "message": long },
            { "kind": "error", "label": "TypeError", "message": long },
        ] });
        let (st, _) = send(&app, json_("POST", "/api/log", Some(body), false)).await;
        assert_eq!(st, StatusCode::NO_CONTENT);
        let all = entries(&app).await;
        // the two errors are one; the detail comes before them
        assert_eq!(all.len(), 2, "{all:#?}");
        assert_eq!((field(&all[0], "kind"), all[0]["count"].as_u64()), ("error", Some(2)));
        assert!(field(&all[0], "reason").chars().count() <= REASON_MAX);
        assert_eq!((field(&all[1], "kind"), field(&all[1], "name")), ("detail", "Button: Add papers"));
        let too_many = json!({ "entries": (0..=PAGE_ENTRIES_MAX).map(|i| json!({ "kind": "detail", "label": format!("b{i}") })).collect::<Vec<_>>() });
        for bad in [
            too_many,
            json!({ "entries": [{ "kind": "action", "label": "x" }] }),
            json!({ "entries": [{ "kind": "detail", "label": " " }] }),
            json!({ "entries": [{ "kind": "detail", "label": "x", "outcome": "done" }] }),
            json!({ "entries": "x" }),
        ] {
            let (st, _) = send(&app, json_("POST", "/api/log", Some(bad.clone()), false)).await;
            assert!(st.is_client_error(), "{bad}: {st}");
        }
        let (st, _) = send(&app, raw_("POST", "/api/log", "application/json", "{", false)).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        assert_eq!(entries(&app).await.len(), 2, "a refused list leaves nothing");
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Log survives a restart
    #[test]
    fn the_log_is_read_back_with_its_limits_and_a_broken_line_is_skipped() {
        let dir = temp("restart");
        let path = dir.join("log/log.jsonl");
        let log = Log::new(Some(path.clone()));
        for i in 0..ACTIONS_MAX + 50 {
            log.action(format!("action {i}"), LogSource::User, LogOutcome::Done, "");
        }
        for i in 0..DETAILS_MAX + 50 {
            log.detail(format!("detail {i}"));
        }
        log.error("GET /api/x", LogSource::User, "boom");
        log.error("GET /api/x", LogSource::User, "boom");
        log.flush();
        let kept = log.entries();
        let count = |entries: &[LogEntry], kind: LogKind| entries.iter().filter(|e| e.kind == kind).count();
        assert_eq!(
            (count(&kept, LogKind::Action) + count(&kept, LogKind::Error), count(&kept, LogKind::Detail)),
            (ACTIONS_MAX, DETAILS_MAX)
        );
        drop(log);
        // a broken line, and a last line cut short
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(b"{not json\n{\"id\": 1").unwrap();
        drop(file);
        let again = Log::new(Some(path.clone()));
        assert_eq!(again.entries(), kept);
        assert_eq!(again.entries()[0].count, 2, "the later line of the error wins");
        assert_eq!(again.entries()[0].name, "GET /api/x");
        // the next entry starts a line of its own, after the line that was cut
        again.action("after", LogSource::Agent, LogOutcome::Refused, "why");
        again.flush();
        drop(again);
        let third = Log::new(Some(path));
        assert_eq!(third.entries()[0].name, "after");
        assert_eq!(third.entries().len(), kept.len(), "one entry in, the oldest out");
        let _ = fs::remove_dir_all(&dir);
    }

    // scenario: dashboard/Log survives a restart
    #[test]
    fn the_file_is_rewritten_when_it_holds_about_twice_what_is_kept() {
        let dir = temp("rewrite");
        let path = dir.join("log.jsonl");
        let log = Log::new(Some(path.clone()));
        for i in 0..2 * (ACTIONS_MAX + DETAILS_MAX) + 10 {
            log.action(format!("action {i}"), LogSource::User, LogOutcome::Done, "");
        }
        log.flush();
        let lines = fs::read_to_string(&path).unwrap().lines().count();
        assert!(lines < ACTIONS_MAX + 100, "{lines} lines");
        assert_eq!(Log::new(Some(path)).entries(), log.entries());
        let _ = fs::remove_dir_all(&dir);
    }

    // scenario: dashboard/Log keeps secrets and input out
    #[tokio::test]
    async fn a_key_the_contact_e_mail_and_a_search_leave_nothing_in_the_file() {
        let root = base("log-secrets");
        let dir = temp("secrets");
        let path = dir.join("log.jsonl");
        let log = Arc::new(Log::new(Some(path.clone())));
        let app = app_on(&root, &log);
        let key = "sk-secret-key-123456";
        let (st, _) = send(&app, json_("PUT", "/api/keys/openalex", Some(json!({ "value": key })), false)).await;
        let (st2, _) = send(&app, json_("PUT", "/api/keys/nope", Some(json!({ "value": key })), false)).await;
        assert!(st.is_success() || st.is_server_error(), "{st}");
        assert!(st2.is_client_error(), "{st2}");
        let mail = "someone@typed.example.org";
        let (st, _) = send(&app, json_("PUT", "/api/crossref/mailto", Some(json!({ "value": mail })), false)).await;
        assert!(st.is_success() || st.is_server_error(), "{st}");
        let bad_mail = "not an address @@ typed-text";
        let (st, _) = send(&app, json_("PUT", "/api/crossref/mailto", Some(json!({ "value": bad_mail })), false)).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        // a failing search: an unknown collection
        let typed = "private-search-words";
        let (st, _) = send(&app, get_(&format!("/api/search?q={typed}&collection=none"))).await;
        assert!(st.is_client_error(), "{st}");
        let (st, _) = send(&app, get_(&format!("/api/semantic?q={typed}&limit=x"))).await;
        assert!(st.is_client_error(), "{st}");
        log.flush();
        let bytes = fs::read(&path).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        for secret in [key, mail, bad_mail, typed, "typed-text"] {
            assert!(!text.contains(secret), "{secret} is in the Log: {text}");
        }
        // what was done is there: the key's name, not its value
        assert!(text.contains("Set API key openalex") && text.contains("Save the Contact e-mail"), "{text}");
        assert!(text.contains("GET /api/search"), "{text}");
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&dir);
    }

    // scenario: dashboard/Log that cannot be written stops nothing
    #[tokio::test]
    async fn a_log_that_cannot_be_written_stops_nothing() {
        let root = base("log-unwritable");
        let dir = temp("unwritable");
        // the folder of the file is a file
        fs::write(dir.join("log"), "in the way").unwrap();
        let path = dir.join("log/log.jsonl");
        let log = Arc::new(Log::new(Some(path)));
        let app = app_on(&root, &log);
        let (st, v) = send(&app, json_("POST", "/api/collections", Some(json!({ "name": "Mine" })), false)).await;
        assert_eq!(st, StatusCode::CREATED, "{v}");
        assert!(v["id"].is_string(), "{v}");
        log.flush();
        // the entry is in memory all the same
        assert_eq!(field(&entries(&app).await[0], "name"), "Create collection");
        assert!(fs::read_to_string(root.join("collections.toml")).unwrap().contains("Mine"));
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&dir);
    }

    // scenario: dashboard/Agent cannot read or write the Log
    #[tokio::test]
    async fn an_agent_cannot_read_or_write_the_log_and_its_refusal_is_logged() {
        let root = base("log-agent");
        let log = Arc::new(Log::new(None));
        let app = app_on(&root, &log);
        let (st, v) = send(&app, json_("GET", "/api/log", None, true)).await;
        assert_eq!((st, &v["error"]), (StatusCode::FORBIDDEN, &json!(LOG_REASON)));
        let body = json!({ "entries": [{ "kind": "detail", "label": "by an agent" }] });
        let (st, v) = send(&app, json_("POST", "/api/log", Some(body), true)).await;
        assert_eq!((st, &v["error"]), (StatusCode::FORBIDDEN, &json!(LOG_REASON)));
        let all = entries(&app).await;
        assert_eq!(all.len(), 2, "{all:#?}");
        for (e, name) in all.iter().zip(["POST /api/log", "GET /api/log"]) {
            assert_eq!((field(e, "name"), field(e, "source"), field(e, "outcome")), (name, "agent", "refused"));
            assert_eq!(field(e, "reason"), LOG_REASON);
        }
        assert!(!all.iter().any(|e| e["kind"] == "detail"));
        // any refused request of an agent, a read included
        send(&app, json_("GET", "/api/settings", None, true)).await;
        send(&app, json_("POST", "/api/nope", None, true)).await;
        let all = entries(&app).await;
        assert_eq!((field(&all[1], "name"), field(&all[1], "outcome")), ("GET /api/settings", "refused"));
        // the agent activity list is as before: the refusals are in it
        let status = crate::link::tests::status_of(&app).await;
        assert_eq!(status["activity"][0]["action"], "POST /api/nope");
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Agent cannot read or write the Log
    #[tokio::test]
    async fn a_foreign_page_cannot_fill_the_log() {
        let root = base("log-origin");
        let log = Arc::new(Log::new(None));
        let app = app_on(&root, &log);
        let req = Request::post("/api/tags")
            .header("origin", "http://evil.example")
            .header("content-type", "application/json")
            .body(Body::from(r#"{"name":"x"}"#))
            .unwrap();
        let (st, _) = send(&app, req).await;
        assert_eq!(st, StatusCode::FORBIDDEN);
        assert!(entries(&app).await.is_empty());
        let _ = fs::remove_dir_all(&root);
    }
}
