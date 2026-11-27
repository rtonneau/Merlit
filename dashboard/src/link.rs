//! The Dashboard link (ADR 0008): the push channel to the open desktop tabs, the pause state and
//! the activity list. All of it is held in memory, so a restart un-pauses and empties the list.
//!
//! A tab opens `GET /api/link/events` (Server-Sent Events) and gets its own id in a `hello`
//! event, then `state` events (the `Status` below) when something changes. It reports when it has
//! focus; the **target** is the last focused tab that is still connected (among tabs that never
//! had focus, the newest). A tab is dropped when its connection closes.
//!
//! A browser opens at most 6 HTTP/1.1 connections to one origin, and a channel keeps one, so only
//! `MAX_CHANNELS` tabs hold a channel: the least recently focused one gets the current `state` and
//! a `release` event. It takes a channel again when it is focused, or when its periodic
//! `GET /api/link/status` shows one free (`freeChannels`). Without this limit, a few open tabs
//! would block every request of the Dashboard, Pause included.
//!
//! A tab that stops reading until its queue is full loses its channel: no event is dropped on a
//! channel that stays open, and the tab gets the current state when it connects again.
//!
//! **Screen commands.** An agent moves the target tab with `POST /api/link/command` and reads it
//! with `GET /api/link/screen`. The server sends the tab a `command` event
//! (`{id, name, args, expiresAt}`) on its channel and holds the agent's request until the tab
//! answers with `POST /api/link/tabs/{id}/result`, until `COMMAND_TIMEOUT`, or until the tab's
//! connection closes. What a command means, and when it is refused (unknown target, unsaved
//! input), is the tab's business (web/src/screen.js). Each is listed in the activity list, also
//! when the agent stops waiting for it.
//!
//! - Command body: `{"command": "<name>", "args": {...}}` (`args` may be absent). Success:
//!   `200 {"tab": "<tab id>", "result": ...}`. Screen read: `200 {"tab": ..., "screen": {...}}`.
//! - Otherwise `{"error": "<reason>"}` with 409 (refused: no tab, unknown target, unsaved input,
//!   bad arguments), 423 (paused), 502 (the tab failed or closed) or 504 (no answer in time). A
//!   body that is not of the shape above gets 400, 413, 415 or 422.
//!
//! An agent marks its requests with the header `X-LiterArthur-Agent: 1` (any value counts). This
//! is not a security boundary: it only limits what the link's tools can do. Routes added to
//! `routes` go in one of three groups: agent-facing (refused to agents while paused), the screen
//! routes (refused to everyone while paused, by `Link::dispatch`) or tab-only (refused to
//! agents).

use std::collections::{HashMap, VecDeque};
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::{
    extract::{rejection::JsonRejection, DefaultBodyLimit, Path as UrlPath, Query, Request, State},
    http::{HeaderMap, StatusCode},
    middleware::{from_fn_with_state, Next},
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot};

/// The header that marks a request as an agent's.
pub const AGENT_HEADER: &str = "x-literarthur-agent";
/// An agent counts as connected this long after its last request.
pub const AGENT_RECENT: Duration = Duration::from_secs(5 * 60);
/// Entries the activity list keeps; the oldest go first.
pub const ACTIVITY_MAX: usize = 50;
/// Tabs that hold a channel at the same time (see the module docs).
pub const MAX_CHANNELS: usize = 4;
/// Events that can wait for a tab that does not read them; one more closes its channel.
const CHANNEL_DEPTH: usize = 64;
/// Comment sent on a quiet channel, so a dead connection is noticed.
const KEEP_ALIVE: Duration = Duration::from_secs(15);
/// How long a screen command waits for the tab's answer.
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(20);
/// Largest body of `POST /api/link/command`.
const COMMAND_BODY_MAX: usize = 16 * 1024;
/// Longest action and detail of an activity entry, in characters: every `state` event carries
/// the whole list.
const ACTION_MAX: usize = 200;
const DETAIL_MAX: usize = 500;
/// The command that reads the screen (`GET /api/link/screen`).
const READ_SCREEN: &str = "state";

pub const NO_TAB_REASON: &str =
    "no Dashboard tab is connected; the user must open the Dashboard in a browser";
pub const TAB_STUCK_REASON: &str = "the Dashboard tab stopped reading its channel, which is now \
    closed; it reconnects by itself, so try again";
pub const TAB_CLOSED_REASON: &str =
    "the Dashboard tab closed before it answered; the command may or may not have run";
pub const PAUSED_MEANWHILE_REASON: &str = "the user paused the Dashboard link before the tab \
    answered; the command may or may not have run";
pub const PAUSED_REASON: &str =
    "the user paused the Dashboard link; it works again after they click Resume in the Dashboard";
pub const TAB_ONLY_REASON: &str = "only the Dashboard tab may do this; an agent request is refused";

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Ok,
    Refused,
    Failed,
}

/// One thing the agent did.
#[derive(Clone, Debug, Serialize)]
pub struct Activity {
    /// Local time, RFC 3339.
    pub time: String,
    pub action: String,
    pub outcome: Outcome,
    /// Why it was refused or failed; may be empty.
    pub detail: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TabInfo {
    pub id: String,
    /// When the tab last had focus (its clock, ms since 1970); 0 when it never had it.
    pub focused_at: u64,
}

/// What `GET /api/link/status` returns and what a `state` event carries.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub paused: bool,
    /// An agent called within `AGENT_RECENT`.
    pub agent_connected: bool,
    /// Time left until `agent_connected` turns false without another call.
    pub agent_recent_ms: u64,
    /// The connected tabs, in connection order.
    pub tabs: Vec<TabInfo>,
    /// Tabs that can still connect without another one giving up its channel.
    pub free_channels: usize,
    /// The tab the agent's screen actions go to, or null with no tab.
    pub target: Option<String>,
    /// Newest first.
    pub activity: Vec<Activity>,
}

struct Tab {
    id: String,
    /// Connection order.
    number: u64,
    focused_at: u64,
    tx: mpsc::Sender<Event>,
}

impl Tab {
    /// The larger, the more recently the tab was in use.
    fn recency(&self) -> (u64, u64) {
        (self.focused_at, self.number)
    }

    /// Queue an event. False when the tab is `CHANNEL_DEPTH` events behind (or gone): the event
    /// is lost, so the caller drops the tab, which ends its stream after the events queued.
    fn send(&self, event: Event) -> bool {
        self.tx.try_send(event).is_ok()
    }
}

/// The tab's answer to a command: the body of `POST /api/link/tabs/{id}/result`.
#[derive(Debug, Deserialize)]
struct TabReply {
    command: u64,
    ok: bool,
    #[serde(default)]
    result: Value,
    /// With `ok` false: the tab refused the command (else it tried and failed).
    #[serde(default)]
    refused: bool,
    #[serde(default)]
    error: String,
}

/// A command that waits for its tab's answer.
struct Pending {
    tab: String,
    reply: oneshot::Sender<TabReply>,
}

/// Why a command has no result.
#[derive(Debug)]
struct CommandError {
    status: StatusCode,
    outcome: Outcome,
    reason: String,
}

impl CommandError {
    fn refused(status: StatusCode, reason: impl Into<String>) -> Self {
        CommandError { status, outcome: Outcome::Refused, reason: reason.into() }
    }

    fn failed(status: StatusCode, reason: impl Into<String>) -> Self {
        CommandError { status, outcome: Outcome::Failed, reason: reason.into() }
    }
}

#[derive(Default)]
struct Inner {
    tabs: Vec<Tab>,
    /// Tabs ever connected.
    connections: u64,
    paused: bool,
    agent_seen: Option<Instant>,
    /// Newest first.
    activity: VecDeque<Activity>,
    /// Commands ever sent.
    commands: u64,
    /// By command id.
    pending: HashMap<u64, Pending>,
}

impl Inner {
    fn status(&self, now: Instant) -> Status {
        let left = self
            .agent_seen
            .and_then(|seen| AGENT_RECENT.checked_sub(now.saturating_duration_since(seen)))
            .map_or(0, |d| d.as_millis() as u64);
        Status {
            paused: self.paused,
            agent_connected: left > 0,
            agent_recent_ms: left,
            tabs: self
                .tabs
                .iter()
                .map(|t| TabInfo { id: t.id.clone(), focused_at: t.focused_at })
                .collect(),
            free_channels: MAX_CHANNELS.saturating_sub(self.tabs.len()),
            target: self.target().map(|t| t.id.clone()),
            activity: self.activity.iter().cloned().collect(),
        }
    }

    fn state_event(&self) -> Event {
        event("state", &json!(self.status(Instant::now())))
    }

    /// Send the current state to every connected tab, and drop those that cannot take it.
    fn broadcast(&mut self) {
        if self.tabs.is_empty() {
            return;
        }
        let state = self.state_event();
        let mut dropped = Vec::new();
        self.tabs.retain(|tab| {
            let kept = tab.send(state.clone());
            if !kept {
                dropped.push(tab.id.clone());
            }
            kept
        });
        for tab in dropped {
            self.drop_pending(&tab);
        }
    }

    /// The tab the commands go to: the last focused one that is connected.
    fn target(&self) -> Option<&Tab> {
        self.tabs.iter().max_by_key(|t| t.recency())
    }

    /// Stop waiting for a tab that is gone: its commands fail at once.
    fn drop_pending(&mut self, tab: &str) {
        self.pending.retain(|_, p| p.tab != tab);
    }
}

fn event(name: &str, data: &serde_json::Value) -> Event {
    // Compact JSON has no line break, which `data` does not accept.
    Event::default().event(name).data(data.to_string())
}

pub struct Link {
    inner: Mutex<Inner>,
    /// Differs between two runs of the server, so an id from before a restart names no tab.
    run: u128,
    /// How long a command waits for its answer.
    timeout: Duration,
}

impl Link {
    pub fn new() -> Self {
        let run = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
        Link { inner: Mutex::default(), run, timeout: COMMAND_TIMEOUT }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn status(&self) -> Status {
        self.lock().status(Instant::now())
    }

    pub fn paused(&self) -> bool {
        self.lock().paused
    }

    pub fn set_paused(&self, paused: bool) -> Status {
        let mut inner = self.lock();
        inner.paused = paused;
        if paused {
            // Nothing the tab answers from now on reaches the agent.
            for (command, pending) in inner.pending.drain() {
                let reply = TabReply {
                    command,
                    ok: false,
                    result: Value::Null,
                    refused: true,
                    error: PAUSED_MEANWHILE_REASON.into(),
                };
                // The agent may have stopped waiting.
                let _ = pending.reply.send(reply);
            }
        }
        inner.broadcast();
        inner.status(Instant::now())
    }

    /// An agent sent a request.
    pub fn agent_called(&self) {
        let mut inner = self.lock();
        inner.agent_seen = Some(Instant::now());
        inner.broadcast();
    }

    /// Add an entry to the activity list.
    pub fn record(&self, action: impl Into<String>, outcome: Outcome, detail: impl Into<String>) {
        let entry = Activity {
            time: chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
            action: bounded(action.into(), ACTION_MAX),
            outcome,
            detail: bounded(detail.into(), DETAIL_MAX),
        };
        let mut inner = self.lock();
        inner.activity.push_front(entry);
        inner.activity.truncate(ACTIVITY_MAX);
        inner.broadcast();
    }

    /// Register a new tab; the returned stream is its channel and dropping it drops the tab.
    /// With more than `MAX_CHANNELS` tabs the least recently focused one (which may be this one)
    /// gets the current state and is told to release its channel, and its stream ends.
    fn connect(self: &Arc<Self>, focused_at: u64) -> TabStream {
        let (tx, rx) = mpsc::channel(CHANNEL_DEPTH);
        let mut inner = self.lock();
        inner.connections += 1;
        let number = inner.connections;
        let id = format!("tab-{:x}-{number}", self.run);
        let tab = Tab { id: id.clone(), number, focused_at, tx };
        tab.send(event("hello", &json!({ "id": id })));
        inner.tabs.push(tab);
        while inner.tabs.len() > MAX_CHANNELS {
            let oldest = (0..inner.tabs.len()).min_by_key(|&i| inner.tabs[i].recency());
            let Some(oldest) = oldest else { break };
            let released = inner.tabs.remove(oldest);
            // A tab released as it connects has had no state yet.
            released.send(inner.state_event());
            released.send(event("release", &json!({})));
        }
        inner.broadcast();
        drop(inner);
        TabStream { rx, link: self.clone(), id }
    }

    /// The tab `id` had focus at `at`. False when no such tab is connected.
    fn focus(&self, id: &str, at: u64) -> bool {
        let mut inner = self.lock();
        match inner.tabs.iter_mut().find(|t| t.id == id) {
            Some(tab) => {
                // Two reports can arrive out of order.
                tab.focused_at = tab.focused_at.max(at);
                true
            }
            None => false,
        }
    }

    fn disconnect(&self, id: &str) {
        let mut inner = self.lock();
        let before = inner.tabs.len();
        inner.tabs.retain(|t| t.id != id);
        // A released tab is no longer listed here, and may still answer a command it got before
        // the release: only a listed tab's commands fail now.
        if inner.tabs.len() != before {
            inner.drop_pending(id);
            inner.broadcast();
        }
    }

    /// Send a command to the target tab. The pause check, the choice of the tab and the send are
    /// one step, so no command leaves after a pause.
    fn dispatch(
        &self,
        name: &str,
        args: &Value,
    ) -> Result<(String, u64, oneshot::Receiver<TabReply>), CommandError> {
        let mut inner = self.lock();
        if inner.paused {
            return Err(CommandError::refused(StatusCode::LOCKED, PAUSED_REASON));
        }
        let Some(tab) = inner.target().map(|t| t.id.clone()) else {
            return Err(CommandError::refused(StatusCode::CONFLICT, NO_TAB_REASON));
        };
        inner.commands += 1;
        let command = inner.commands;
        let (tx, rx) = oneshot::channel();
        inner.pending.insert(command, Pending { tab: tab.clone(), reply: tx });
        // The tab runs on this machine, so it reads the same clock: a command it reads late (its
        // page was blocked) has expired.
        let expires_at = epoch_ms() + self.timeout.as_millis() as u64;
        let sent = event(
            "command",
            &json!({ "id": command, "name": name, "args": args, "expiresAt": expires_at }),
        );
        if !inner.target().is_some_and(|t| t.send(sent)) {
            // The command is lost: end the channel, so the tab starts again.
            inner.tabs.retain(|t| t.id != tab);
            inner.drop_pending(&tab);
            inner.broadcast();
            return Err(CommandError::failed(StatusCode::BAD_GATEWAY, TAB_STUCK_REASON));
        }
        Ok((tab, command, rx))
    }

    /// Run a command in the target tab: the tab's id and what it answered.
    async fn command(&self, name: &str, args: &Value) -> Result<(String, Value), CommandError> {
        let (tab, command, rx) = self.dispatch(name, args)?;
        let answer = tokio::time::timeout(self.timeout, rx).await;
        self.lock().pending.remove(&command);
        match answer {
            Ok(Ok(reply)) if reply.ok => Ok((tab, reply.result)),
            Ok(Ok(reply)) if reply.refused => {
                // `set_paused` answers the commands that wait with this reason.
                let paused = reply.error == PAUSED_MEANWHILE_REASON;
                let status = if paused { StatusCode::LOCKED } else { StatusCode::CONFLICT };
                Err(CommandError::refused(status, reply.error))
            }
            Ok(Ok(reply)) => Err(CommandError::failed(StatusCode::BAD_GATEWAY, reply.error)),
            Ok(Err(_)) => Err(CommandError::failed(StatusCode::BAD_GATEWAY, TAB_CLOSED_REASON)),
            Err(_) => Err(CommandError::failed(
                StatusCode::GATEWAY_TIMEOUT,
                format!(
                    "the Dashboard tab did not answer within {} s; the command may or may not have run",
                    self.timeout.as_secs_f32()
                ),
            )),
        }
    }

    /// The tab `id` answers a command. False when no such command waits for this tab.
    fn answer(&self, id: &str, reply: TabReply) -> bool {
        let mut inner = self.lock();
        if inner.pending.get(&reply.command).is_none_or(|p| p.tab != id) {
            return false;
        }
        inner
            .pending
            .remove(&reply.command)
            .is_some_and(|pending| pending.reply.send(reply).is_ok())
    }
}

/// Milliseconds since 1970.
fn epoch_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// `text`, cut to `max` characters.
fn bounded(text: String, max: usize) -> String {
    if text.chars().nth(max).is_none() {
        return text;
    }
    let mut cut: String = text.chars().take(max - 3).collect();
    cut.push_str("...");
    cut
}

/// The events of one tab. The server drops the response body, and so this, when the connection
/// closes.
struct TabStream {
    rx: mpsc::Receiver<Event>,
    link: Arc<Link>,
    id: String,
}

impl futures_core::Stream for TabStream {
    type Item = Result<Event, Infallible>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.rx.poll_recv(cx).map(|e| e.map(Ok))
    }
}

impl Drop for TabStream {
    fn drop(&mut self) {
        self.link.disconnect(&self.id);
    }
}

/// Is this request an agent's?
pub fn is_agent(headers: &HeaderMap) -> bool {
    headers.contains_key(AGENT_HEADER)
}

/// Layer over every route: an agent's request, whatever it asks for, shows it is connected.
pub async fn note_agent(State(link): State<Arc<Link>>, req: Request, next: Next) -> Response {
    if is_agent(req.headers()) {
        link.agent_called();
    }
    next.run(req).await
}

/// Refuse an agent's request with a reason, and list it.
fn refuse(link: &Link, req: &Request, status: StatusCode, reason: &str) -> Response {
    link.record(format!("{} {}", req.method(), req.uri().path()), Outcome::Refused, reason);
    crate::error(status, reason)
}

/// Agent-facing link routes: closed to agents while paused.
async fn refuse_while_paused(State(link): State<Arc<Link>>, req: Request, next: Next) -> Response {
    if is_agent(req.headers()) && link.paused() {
        return refuse(&link, &req, StatusCode::LOCKED, PAUSED_REASON);
    }
    next.run(req).await
}

/// The tab's own routes: closed to agents.
async fn tab_only(State(link): State<Arc<Link>>, req: Request, next: Next) -> Response {
    if is_agent(req.headers()) {
        return refuse(&link, &req, StatusCode::FORBIDDEN, TAB_ONLY_REASON);
    }
    next.run(req).await
}

async fn status(State(link): State<Arc<Link>>) -> Json<Status> {
    Json(link.status())
}

#[derive(Deserialize)]
struct EventsParams {
    /// When the tab last had focus, kept by the tab across reconnections.
    #[serde(default, rename = "focusedAt")]
    focused_at: u64,
}

async fn events(State(link): State<Arc<Link>>, Query(p): Query<EventsParams>) -> impl IntoResponse {
    Sse::new(link.connect(p.focused_at)).keep_alive(KeepAlive::new().interval(KEEP_ALIVE))
}

#[derive(Deserialize)]
struct FocusBody {
    at: u64,
}

async fn focus(
    State(link): State<Arc<Link>>,
    UrlPath(id): UrlPath<String>,
    Json(body): Json<FocusBody>,
) -> Response {
    if link.focus(&id, body.at) {
        StatusCode::NO_CONTENT.into_response()
    } else {
        crate::error(StatusCode::NOT_FOUND, format!("no connected tab {id:?}"))
    }
}

async fn pause(State(link): State<Arc<Link>>) -> Json<Status> {
    Json(link.set_paused(true))
}

async fn resume(State(link): State<Arc<Link>>) -> Json<Status> {
    Json(link.set_paused(false))
}

/// Run a command and list it. In a task of its own: it is listed even when the agent stops
/// waiting for the answer.
async fn run_listed(
    link: Arc<Link>,
    action: String,
    name: String,
    args: Value,
) -> Result<(String, Value), CommandError> {
    let task = tokio::spawn(async move {
        let done = link.command(&name, &args).await;
        match &done {
            Ok(_) => link.record(action, Outcome::Ok, ""),
            Err(e) => link.record(action, e.outcome, e.reason.clone()),
        }
        done
    });
    task.await.unwrap_or_else(|e| {
        Err(CommandError::failed(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandBody {
    command: String,
    #[serde(default)]
    args: serde_json::Map<String, Value>,
}

async fn command(
    State(link): State<Arc<Link>>,
    body: Result<Json<CommandBody>, JsonRejection>,
) -> Response {
    let Json(body) = match body {
        Ok(body) => body,
        Err(e) => return crate::error(e.status(), e.body_text()),
    };
    let args = Value::Object(body.args);
    let action = if args.as_object().is_some_and(|a| a.is_empty()) {
        format!("screen: {}", body.command)
    } else {
        format!("screen: {} {args}", body.command)
    };
    match run_listed(link, action, body.command, args).await {
        Ok((tab, result)) => Json(json!({ "tab": tab, "result": result })).into_response(),
        Err(e) => crate::error(e.status, e.reason),
    }
}

async fn read_screen(State(link): State<Arc<Link>>) -> Response {
    match run_listed(link, "screen: read".into(), READ_SCREEN.into(), json!({})).await {
        Ok((tab, screen)) => Json(json!({ "tab": tab, "screen": screen })).into_response(),
        Err(e) => crate::error(e.status, e.reason),
    }
}

async fn command_result(
    State(link): State<Arc<Link>>,
    UrlPath(id): UrlPath<String>,
    Json(body): Json<TabReply>,
) -> Response {
    if link.answer(&id, body) {
        StatusCode::NO_CONTENT.into_response()
    } else {
        crate::error(StatusCode::NOT_FOUND, "no command of this tab waits for this answer")
    }
}

/// The `/api/link/*` routes. The caller adds the Host / Origin guard and `note_agent`.
pub fn routes(link: Arc<Link>) -> Router {
    let agent_facing = Router::new()
        .route("/api/link/status", get(status))
        .route_layer(from_fn_with_state(link.clone(), refuse_while_paused));
    let tab = Router::new()
        .route("/api/link/events", get(events))
        .route("/api/link/tabs/{id}/focus", post(focus))
        .route("/api/link/tabs/{id}/result", post(command_result))
        .route("/api/link/pause", post(pause))
        .route("/api/link/resume", post(resume))
        .route_layer(from_fn_with_state(link.clone(), tab_only));
    let screen = Router::new()
        .route("/api/link/command", post(command).layer(DefaultBodyLimit::max(COMMAND_BODY_MAX)))
        .route("/api/link/screen", get(read_screen));
    agent_facing.merge(tab).merge(screen).with_state(link)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{header, request::Builder, Method};
    use http_body_util::BodyExt;
    use std::io::{Read, Write};
    use std::path::PathBuf;
    use tower::ServiceExt;

    /// One app: clones of the router share its link.
    fn app() -> Router {
        crate::app(PathBuf::from("/no/such/root"))
    }

    async fn send(app: &Router, req: Request<Body>) -> (StatusCode, Value) {
        let res = app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    fn get_(uri: &str) -> Request<Body> {
        Request::get(uri).body(Body::empty()).unwrap()
    }

    fn post_(uri: &str) -> Request<Body> {
        Request::post(uri).body(Body::empty()).unwrap()
    }

    fn agent(builder: Builder) -> Request<Body> {
        builder.header("X-LiterArthur-Agent", "1").body(Body::empty()).unwrap()
    }

    fn focus_(id: &str, at: u64) -> Request<Body> {
        Request::post(format!("/api/link/tabs/{id}/focus"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({ "at": at }).to_string()))
            .unwrap()
    }

    async fn status_of(app: &Router) -> Value {
        let (st, v) = send(app, get_("/api/link/status")).await;
        assert_eq!(st, StatusCode::OK);
        v
    }

    fn tab_ids(status: &Value) -> Vec<String> {
        status["tabs"].as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap().to_string()).collect()
    }

    /// A tab's open channel, as the server serves it. Dropping it closes the tab.
    struct Channel {
        body: Body,
        buffered: String,
        id: String,
    }

    impl Channel {
        /// The next event as (name, data), or None when the server ended the stream.
        async fn next(&mut self) -> Option<(String, Value)> {
            loop {
                if let Some(end) = self.buffered.find("\n\n") {
                    let block: String = self.buffered.drain(..end + 2).collect();
                    let field = |f: &str| block.lines().find_map(|l| l.strip_prefix(f)).map(|v| v.trim().to_string());
                    let data = serde_json::from_str(&field("data:").unwrap_or_default()).unwrap_or(Value::Null);
                    return Some((field("event:").unwrap_or_default(), data));
                }
                let frame = self.body.frame().await?.unwrap();
                if let Ok(bytes) = frame.into_data() {
                    self.buffered.push_str(std::str::from_utf8(&bytes).unwrap());
                }
            }
        }

        /// Read up to the next event called `name`.
        async fn until(&mut self, name: &str) -> Value {
            loop {
                let (event, data) = self.next().await.unwrap_or_else(|| panic!("stream ended before {name}"));
                if event == name {
                    return data;
                }
            }
        }
    }

    /// Open a channel; its first event must be `hello`.
    async fn open_tab(app: &Router, focused_at: u64) -> Channel {
        let res = app.clone().oneshot(get_(&format!("/api/link/events?focusedAt={focused_at}"))).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers()[header::CONTENT_TYPE], "text/event-stream");
        let mut channel = Channel { body: res.into_body(), buffered: String::new(), id: String::new() };
        let (name, data) = channel.next().await.expect("an event");
        assert_eq!(name, "hello");
        channel.id = data["id"].as_str().unwrap().to_string();
        channel
    }

    #[tokio::test]
    async fn each_tab_has_its_own_id_and_the_last_focused_connected_one_is_targeted() {
        let app = app();
        assert_eq!(status_of(&app).await["target"], Value::Null);
        let a = open_tab(&app, 0).await;
        let b = open_tab(&app, 0).await;
        assert_ne!(a.id, b.id);
        let s = status_of(&app).await;
        assert_eq!(tab_ids(&s), [a.id.clone(), b.id.clone()]);
        // neither had focus: the newest
        assert_eq!(s["target"], b.id.as_str());

        assert_eq!(send(&app, focus_(&a.id, 100)).await.0, StatusCode::NO_CONTENT);
        assert_eq!(status_of(&app).await["target"], a.id.as_str());
        assert_eq!(send(&app, focus_(&b.id, 200)).await.0, StatusCode::NO_CONTENT);
        assert_eq!(status_of(&app).await["target"], b.id.as_str());
        // a report that arrives late does not move the tab back
        assert_eq!(send(&app, focus_(&b.id, 50)).await.0, StatusCode::NO_CONTENT);
        assert_eq!(status_of(&app).await["target"], b.id.as_str());
        // a newer tab that never had focus does not take over
        let c = open_tab(&app, 0).await;
        assert_eq!(status_of(&app).await["target"], b.id.as_str());

        // closing the target drops it: the target goes back to the one focused before
        let closed = b.id.clone();
        drop(b);
        let s = status_of(&app).await;
        assert_eq!(tab_ids(&s), [a.id.clone(), c.id.clone()]);
        assert_eq!(s["target"], a.id.as_str());
        assert_eq!(send(&app, focus_(&closed, 300)).await.0, StatusCode::NOT_FOUND);
        drop(a);
        drop(c);
        let s = status_of(&app).await;
        assert_eq!(tab_ids(&s), Vec::<String>::new());
        assert_eq!(s["target"], Value::Null);
    }

    #[tokio::test]
    async fn after_a_restart_the_focus_times_the_tabs_send_restore_the_target() {
        let before = app();
        let old = open_tab(&before, 0).await;
        // so the two runs get different ids even on a coarse clock
        std::thread::sleep(Duration::from_millis(20));
        let after = app();
        let last_focused = open_tab(&after, 500).await;
        let other = open_tab(&after, 400).await;
        assert_eq!(status_of(&after).await["target"], last_focused.id.as_str());
        assert_ne!(old.id, last_focused.id);
        assert_eq!(send(&after, focus_(&old.id, 900)).await.0, StatusCode::NOT_FOUND);
        drop(other);
    }

    #[tokio::test]
    async fn only_the_most_recently_focused_tabs_keep_a_channel() {
        let app = app();
        send(&app, post_("/api/link/pause")).await;
        let mut tabs = Vec::new();
        // tab 0 was focused least recently
        for at in 1..=MAX_CHANNELS as u64 {
            tabs.push(open_tab(&app, at).await);
        }
        let newest = open_tab(&app, 100).await;
        tabs[0].until("release").await;
        assert!(tabs[0].next().await.is_none(), "a released channel ends");
        let ids = tab_ids(&status_of(&app).await);
        assert_eq!(ids.len(), MAX_CHANNELS);
        assert!(!ids.contains(&tabs[0].id));
        assert_eq!(status_of(&app).await["target"], newest.id.as_str());
        assert_eq!(status_of(&app).await["freeChannels"], 0);
        // a tab less recent than all the others is itself the one released, and learns the
        // current state first
        let mut stale = open_tab(&app, 0).await;
        let (name, state) = stale.next().await.unwrap();
        assert_eq!(name, "state");
        assert_eq!(state["paused"], true);
        assert_eq!(state["freeChannels"], 0);
        assert_eq!(tab_ids(&state), ids);
        assert_eq!(stale.next().await.unwrap().0, "release");
        assert!(stale.next().await.is_none());
        assert_eq!(tab_ids(&status_of(&app).await), ids);
        // dropping the released stream leaves the others alone
        drop(stale);
        assert_eq!(tab_ids(&status_of(&app).await), ids);
    }

    /// What a released tab waits for (it asks for the status, link.js).
    #[tokio::test]
    async fn when_every_holder_disconnects_the_status_offers_the_released_tab_a_channel() {
        let app = app();
        let mut holders = Vec::new();
        for at in 1..=MAX_CHANNELS as u64 {
            holders.push(open_tab(&app, at + 10).await);
        }
        let mut released = open_tab(&app, 1).await;
        released.until("release").await;
        assert_eq!(status_of(&app).await["freeChannels"], 0);

        drop(holders);
        let s = status_of(&app).await;
        assert_eq!(s["freeChannels"], MAX_CHANNELS);
        assert!(tab_ids(&s).is_empty());
        assert_eq!(s["target"], Value::Null);
        // with its old focus time it now keeps the channel it takes
        let mut back = open_tab(&app, 1).await;
        let state = back.until("state").await;
        assert_eq!(tab_ids(&state), std::slice::from_ref(&back.id));
        let s = status_of(&app).await;
        assert_eq!(s["target"], back.id.as_str());
        assert_eq!(s["freeChannels"], MAX_CHANNELS - 1);
        drop(released);
        assert_eq!(tab_ids(&status_of(&app).await), std::slice::from_ref(&back.id));
    }

    #[tokio::test]
    async fn a_tab_that_stops_reading_loses_its_channel_instead_of_events() {
        let app = app();
        let mut stuck = open_tab(&app, 1).await; // hello read; one state queued
        for n in 1..CHANNEL_DEPTH {
            send(&app, post_(if n % 2 == 0 { "/api/link/resume" } else { "/api/link/pause" })).await;
        }
        assert_eq!(tab_ids(&status_of(&app).await), std::slice::from_ref(&stuck.id), "queue just full");
        send(&app, post_("/api/link/pause")).await;
        assert!(tab_ids(&status_of(&app).await).is_empty());
        // it still gets what was queued, then the end of the stream, which makes it reconnect
        let mut states = 0;
        while let Some((name, _)) = stuck.next().await {
            assert_eq!(name, "state");
            states += 1;
        }
        assert_eq!(states, CHANNEL_DEPTH);
        let mut again = open_tab(&app, 1).await;
        assert_eq!(again.until("state").await["paused"], true);
    }

    #[tokio::test]
    async fn pause_refuses_agents_with_a_reason_and_only_the_tab_can_change_it() {
        let app = app();
        let mut tab = open_tab(&app, 1).await;
        let (st, v) = send(&app, agent(Request::get("/api/link/status"))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(v["paused"], false);

        let (st, v) = send(&app, post_("/api/link/pause")).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(v["paused"], true);
        loop {
            if tab.until("state").await["paused"] == true {
                break;
            }
        }
        let (st, v) = send(&app, agent(Request::get("/api/link/status"))).await;
        assert_eq!(st, StatusCode::LOCKED);
        assert_eq!(v["error"], PAUSED_REASON);
        // the tab and a request without the header still read it
        assert_eq!(status_of(&app).await["paused"], true);

        for uri in ["/api/link/resume", "/api/link/pause"] {
            let (st, v) = send(&app, agent(Request::post(uri))).await;
            assert_eq!(st, StatusCode::FORBIDDEN, "{uri}");
            assert_eq!(v["error"], TAB_ONLY_REASON, "{uri}");
        }
        assert_eq!(status_of(&app).await["paused"], true, "an agent cannot resume");
        // any value of the header marks an agent
        let req = Request::post("/api/link/resume").header(AGENT_HEADER, "0").body(Body::empty()).unwrap();
        assert_eq!(send(&app, req).await.0, StatusCode::FORBIDDEN);

        let (st, v) = send(&app, post_("/api/link/resume")).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(v["paused"], false);
        assert_eq!(send(&app, agent(Request::get("/api/link/status"))).await.0, StatusCode::OK);
        // nor pause while it runs
        assert_eq!(send(&app, agent(Request::post("/api/link/pause"))).await.0, StatusCode::FORBIDDEN);
        assert_eq!(status_of(&app).await["paused"], false);
    }

    #[tokio::test]
    async fn agents_cannot_open_a_channel_or_report_focus() {
        let app = app();
        let tab = open_tab(&app, 1).await;
        let (st, _) = send(&app, agent(Request::get("/api/link/events"))).await;
        assert_eq!(st, StatusCode::FORBIDDEN);
        let req = Request::post(format!("/api/link/tabs/{}/focus", tab.id))
            .header(AGENT_HEADER, "1")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"at":999}"#))
            .unwrap();
        assert_eq!(send(&app, req).await.0, StatusCode::FORBIDDEN);
        let s = status_of(&app).await;
        assert_eq!(tab_ids(&s), std::slice::from_ref(&tab.id));
        assert_eq!(s["tabs"][0]["focusedAt"], 1);
    }

    #[tokio::test]
    async fn a_restart_resets_the_pause_and_the_activity_list() {
        let first = app();
        send(&first, post_("/api/link/pause")).await;
        send(&first, agent(Request::get("/api/link/status"))).await;
        assert_eq!(status_of(&first).await["activity"].as_array().unwrap().len(), 1);
        let s = status_of(&app()).await;
        assert_eq!(s["paused"], false);
        assert!(s["activity"].as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_activity_list_shows_a_refusal_and_reaches_the_tab() {
        let app = app();
        let mut tab = open_tab(&app, 1).await;
        send(&app, post_("/api/link/pause")).await;
        send(&app, agent(Request::get("/api/link/status"))).await;
        let entry = loop {
            let state = tab.until("state").await;
            if let Some(entry) = state["activity"].as_array().unwrap().first() {
                break entry.clone();
            }
        };
        assert_eq!(entry["action"], "GET /api/link/status");
        assert_eq!(entry["outcome"], "refused");
        assert_eq!(entry["detail"], PAUSED_REASON);
        assert!(chrono::DateTime::parse_from_rfc3339(entry["time"].as_str().unwrap()).is_ok());
        assert_eq!(status_of(&app).await["activity"][0], entry);
    }

    fn command_(command: &str, args: Value) -> Request<Body> {
        Request::post("/api/link/command")
            .header(AGENT_HEADER, "1")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({ "command": command, "args": args }).to_string()))
            .unwrap()
    }

    fn result_(tab: &str, body: Value) -> Request<Body> {
        Request::post(format!("/api/link/tabs/{tab}/result"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    }

    /// Send a request in the background, as an agent waiting for its command does.
    fn waiting(app: &Router, req: Request<Body>) -> tokio::task::JoinHandle<(StatusCode, Value)> {
        let app = app.clone();
        tokio::spawn(async move { send(&app, req).await })
    }

    /// The answer of a request that must not stay waiting.
    async fn soon(request: tokio::task::JoinHandle<(StatusCode, Value)>) -> (StatusCode, Value) {
        tokio::time::timeout(Duration::from_secs(5), request).await.expect("an answer").unwrap()
    }

    /// The link routes alone, with commands that wait only `timeout`.
    fn with_timeout(timeout: Duration) -> (Router, Arc<Link>) {
        let mut link = Link::new();
        link.timeout = timeout;
        let link = Arc::new(link);
        (routes(link.clone()), link)
    }

    /// Long enough that a test which gets an answer did not get it by timing out.
    const LONG: Duration = Duration::from_secs(600);

    fn listed(link: &Link) -> Vec<(String, Outcome, String)> {
        link.status().activity.into_iter().map(|a| (a.action, a.outcome, a.detail)).collect()
    }

    #[tokio::test]
    async fn a_command_goes_to_the_target_tab_and_its_answer_back_to_the_agent() {
        let app = app();
        let mut other = open_tab(&app, 1).await;
        let mut target = open_tab(&app, 2).await;
        let request = waiting(&app, command_("view", json!({ "view": "Issues" })));
        let sent = target.until("command").await;
        assert_eq!(sent["name"], "view");
        assert_eq!(sent["args"], json!({ "view": "Issues" }));
        let left = sent["expiresAt"].as_u64().unwrap() - epoch_ms();
        let full = COMMAND_TIMEOUT.as_millis() as u64;
        assert!(left <= full && left > full - 5000, "{left}");
        let answer = json!({ "command": sent["id"], "ok": true, "result": { "screen": { "view": "Issues" } } });
        // only the tab that got the command may answer it
        assert_eq!(send(&app, result_(&other.id, answer.clone())).await.0, StatusCode::NOT_FOUND);
        // and no agent
        let forged = Request::post(format!("/api/link/tabs/{}/result", target.id))
            .header(AGENT_HEADER, "1")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(answer.to_string()))
            .unwrap();
        assert_eq!(send(&app, forged).await.0, StatusCode::FORBIDDEN);
        assert!(!request.is_finished());
        assert_eq!(send(&app, result_(&target.id, answer.clone())).await.0, StatusCode::NO_CONTENT);
        let (st, v) = soon(request).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(v, json!({ "tab": target.id, "result": { "screen": { "view": "Issues" } } }));
        // once only
        assert_eq!(send(&app, result_(&target.id, answer)).await.0, StatusCode::NOT_FOUND);
        let s = status_of(&app).await;
        let entry = s["activity"].as_array().unwrap().iter().find(|a| a["outcome"] == "ok").unwrap();
        assert_eq!(entry["action"], r#"screen: view {"view":"Issues"}"#);
        // the other tab got no command
        drop(target);
        loop {
            let (name, state) = other.next().await.unwrap();
            assert_ne!(name, "command");
            if name == "state" && tab_ids(&state).len() == 1 {
                break;
            }
        }
    }

    #[tokio::test]
    async fn the_screen_is_read_from_the_target_tab() {
        let app = app();
        let mut tab = open_tab(&app, 1).await;
        let request = waiting(&app, agent(Request::get("/api/link/screen")));
        let sent = tab.until("command").await;
        assert_eq!(sent["name"], "state");
        let answer = json!({ "command": sent["id"], "ok": true, "result": { "view": "Library" } });
        assert_eq!(send(&app, result_(&tab.id, answer)).await.0, StatusCode::NO_CONTENT);
        let (st, v) = soon(request).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(v, json!({ "tab": tab.id, "screen": { "view": "Library" } }));
        assert_eq!(status_of(&app).await["activity"][0]["action"], "screen: read");
    }

    #[tokio::test]
    async fn the_tabs_refusal_or_failure_reaches_the_agent_and_the_list() {
        let app = app();
        let mut tab = open_tab(&app, 1).await;
        for (refused, status, outcome) in
            [(true, StatusCode::CONFLICT, "refused"), (false, StatusCode::BAD_GATEWAY, "failed")]
        {
            let request = waiting(&app, command_("open_issue", json!({ "issue": "nope" })));
            let id = tab.until("command").await["id"].clone();
            let answer = json!({ "command": id, "ok": false, "refused": refused, "error": "unknown issue" });
            assert_eq!(send(&app, result_(&tab.id, answer)).await.0, StatusCode::NO_CONTENT);
            let (st, v) = soon(request).await;
            assert_eq!(st, status);
            assert_eq!(v["error"], "unknown issue");
            let first = status_of(&app).await["activity"][0].clone();
            assert_eq!(first["outcome"], outcome);
            assert_eq!(first["detail"], "unknown issue");
            assert_eq!(first["action"], r#"screen: open_issue {"issue":"nope"}"#);
        }
    }

    #[tokio::test]
    async fn a_command_without_a_connected_tab_is_refused() {
        let app = app();
        for req in [command_("refresh", json!({})), agent(Request::get("/api/link/screen"))] {
            let (st, v) = send(&app, req).await;
            assert_eq!(st, StatusCode::CONFLICT);
            assert_eq!(v["error"], NO_TAB_REASON);
        }
        // nor once the only tab has closed
        drop(open_tab(&app, 1).await);
        assert_eq!(send(&app, command_("refresh", json!({}))).await.1["error"], NO_TAB_REASON);
        let s = status_of(&app).await;
        let entries: Vec<(&str, &str)> = s["activity"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| (a["action"].as_str().unwrap(), a["outcome"].as_str().unwrap()))
            .collect();
        assert_eq!(
            entries,
            [("screen: refresh", "refused"), ("screen: read", "refused"), ("screen: refresh", "refused")]
        );
    }

    #[tokio::test]
    async fn an_unanswered_command_times_out() {
        let (app, link) = with_timeout(Duration::from_millis(100));
        let mut tab = open_tab(&app, 1).await;
        let (st, v) = soon(waiting(&app, command_("refresh", json!({})))).await;
        assert_eq!(st, StatusCode::GATEWAY_TIMEOUT);
        assert!(v["error"].as_str().unwrap().contains("did not answer within 0.1 s"), "{v}");
        let sent = tab.until("command").await;
        assert!(sent["expiresAt"].as_u64().unwrap() <= epoch_ms(), "it has expired");
        // an answer that comes too late is turned away
        let late = json!({ "command": sent["id"], "ok": true, "result": {} });
        assert_eq!(send(&app, result_(&tab.id, late)).await.0, StatusCode::NOT_FOUND);
        assert!(link.lock().pending.is_empty());
        let entries = listed(&link);
        assert_eq!(entries.len(), 1);
        assert_eq!((entries[0].0.as_str(), entries[0].1), ("screen: refresh", Outcome::Failed));
    }

    #[tokio::test]
    async fn a_command_of_a_tab_that_closes_fails_at_once() {
        let (app, link) = with_timeout(LONG);
        let mut tab = open_tab(&app, 1).await;
        let request = waiting(&app, command_("refresh", json!({})));
        tab.until("command").await;
        drop(tab);
        let (st, v) = soon(request).await;
        assert_eq!(st, StatusCode::BAD_GATEWAY);
        assert_eq!(v["error"], TAB_CLOSED_REASON);
        assert_eq!(listed(&link)[0].1, Outcome::Failed);
    }

    #[tokio::test]
    async fn a_released_tab_can_still_answer_what_it_got() {
        let (app, _link) = with_timeout(LONG);
        let mut first = open_tab(&app, 1).await;
        let request = waiting(&app, command_("refresh", json!({})));
        let id = first.until("command").await["id"].clone();
        let mut newer = Vec::new();
        for at in 0..MAX_CHANNELS as u64 {
            newer.push(open_tab(&app, at + 10).await);
        }
        first.until("release").await;
        assert!(first.next().await.is_none());
        let tab = first.id.clone();
        drop(first); // the released stream ends
        assert!(!request.is_finished());
        let answer = json!({ "command": id, "ok": true, "result": 1 });
        assert_eq!(send(&app, result_(&tab, answer)).await.0, StatusCode::NO_CONTENT);
        assert_eq!(soon(request).await.0, StatusCode::OK);
    }

    #[tokio::test]
    async fn a_command_to_a_tab_that_stopped_reading_closes_its_channel() {
        let (app, link) = with_timeout(LONG);
        let stuck = open_tab(&app, 1).await; // hello read; one state queued
        for _ in 1..CHANNEL_DEPTH {
            link.set_paused(false);
        }
        assert_eq!(link.status().tabs.len(), 1, "queue just full");
        // these routes have no `note_agent` layer: the command is what finds the queue full
        let (st, v) = soon(waiting(&app, command_("refresh", json!({})))).await;
        assert_eq!(st, StatusCode::BAD_GATEWAY);
        assert_eq!(v["error"], TAB_STUCK_REASON);
        assert!(link.status().tabs.is_empty());
        assert!(link.lock().pending.is_empty());
        assert_eq!(listed(&link)[0].1, Outcome::Failed);
        drop(stuck);
    }

    #[tokio::test]
    async fn a_broadcast_that_drops_a_tab_fails_its_command() {
        let (app, link) = with_timeout(LONG);
        let mut stuck = open_tab(&app, 1).await;
        stuck.until("state").await;
        let request = waiting(&app, command_("refresh", json!({})));
        while link.lock().pending.is_empty() {
            tokio::task::yield_now().await;
        }
        for _ in 0..CHANNEL_DEPTH {
            link.set_paused(false);
        }
        assert!(link.status().tabs.is_empty());
        let (st, v) = soon(request).await;
        assert_eq!(st, StatusCode::BAD_GATEWAY);
        assert_eq!(v["error"], TAB_CLOSED_REASON);
    }

    #[tokio::test]
    async fn pause_refuses_commands_and_ends_the_ones_that_wait() {
        let (app, link) = with_timeout(LONG);
        let mut tab = open_tab(&app, 1).await;
        let request = waiting(&app, agent(Request::get("/api/link/screen")));
        let id = tab.until("command").await["id"].clone();
        send(&app, post_("/api/link/pause")).await;
        let (st, v) = soon(request).await;
        assert_eq!(st, StatusCode::LOCKED);
        assert_eq!(v["error"], PAUSED_MEANWHILE_REASON);
        // the screen the tab answers with afterwards goes nowhere
        let late = json!({ "command": id, "ok": true, "result": { "view": "Library" } });
        assert_eq!(send(&app, result_(&tab.id, late)).await.0, StatusCode::NOT_FOUND);
        // while paused nothing is sent, with or without the agent header
        let unmarked = Request::post("/api/link/command")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"command":"refresh"}"#))
            .unwrap();
        for req in [
            command_("refresh", json!({})),
            agent(Request::get("/api/link/screen")),
            unmarked,
            get_("/api/link/screen"),
        ] {
            let (st, v) = send(&app, req).await;
            assert_eq!(st, StatusCode::LOCKED);
            assert_eq!(v["error"], PAUSED_REASON);
        }
        assert_eq!(link.lock().commands, 1);
        let entries = listed(&link);
        assert_eq!(entries.len(), 5);
        assert!(entries.iter().all(|a| a.1 == Outcome::Refused && a.0.starts_with("screen: ")), "{entries:?}");
    }

    #[tokio::test]
    async fn a_command_is_listed_when_the_agent_stops_waiting() {
        let (app, link) = with_timeout(LONG);
        let mut tab = open_tab(&app, 1).await;
        let request = waiting(&app, command_("refresh", json!({})));
        let id = tab.until("command").await["id"].clone();
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());
        let answer = json!({ "command": id, "ok": true, "result": {} });
        assert_eq!(send(&app, result_(&tab.id, answer)).await.0, StatusCode::NO_CONTENT);
        let deadline = Instant::now() + Duration::from_secs(5);
        while listed(&link).is_empty() {
            assert!(Instant::now() < deadline, "not listed");
            tokio::task::yield_now().await;
        }
        assert_eq!(listed(&link)[0], ("screen: refresh".to_string(), Outcome::Ok, String::new()));
    }

    #[tokio::test]
    async fn a_malformed_command_is_answered_with_a_json_error() {
        let app = app();
        let _tab = open_tab(&app, 1).await;
        let huge = json!({ "command": "search", "args": { "text": "x".repeat(COMMAND_BODY_MAX) } }).to_string();
        for (body, status) in [
            ("{".to_string(), StatusCode::BAD_REQUEST),
            (r#"{"cmd":"refresh"}"#.to_string(), StatusCode::UNPROCESSABLE_ENTITY),
            (r#"{"command":"refresh","args":[1]}"#.to_string(), StatusCode::UNPROCESSABLE_ENTITY),
            (huge, StatusCode::PAYLOAD_TOO_LARGE),
        ] {
            let req = Request::post("/api/link/command")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body))
                .unwrap();
            let (st, v) = send(&app, req).await;
            assert_eq!(st, status);
            assert!(v["error"].is_string(), "{v}");
        }
    }

    #[test]
    fn long_activity_texts_are_cut_between_characters() {
        let link = Link::new();
        link.record("é".repeat(ACTION_MAX + 5), Outcome::Ok, "µ".repeat(DETAIL_MAX + 5));
        link.record("é".repeat(ACTION_MAX), Outcome::Ok, "");
        let entries = listed(&link);
        assert_eq!(entries[0].0, "é".repeat(ACTION_MAX));
        assert_eq!(entries[1].0.chars().count(), ACTION_MAX);
        assert!(entries[1].0.ends_with("é..."));
        assert_eq!(entries[1].2.chars().count(), DETAIL_MAX);
    }

    #[test]
    fn the_activity_list_is_bounded_and_newest_first() {
        let link = Link::new();
        for n in 0..ACTIVITY_MAX + 10 {
            let outcome = if n % 2 == 0 { Outcome::Ok } else { Outcome::Failed };
            link.record(format!("action {n}"), outcome, "");
        }
        let activity = link.status().activity;
        assert_eq!(activity.len(), ACTIVITY_MAX);
        assert_eq!(activity[0].action, format!("action {}", ACTIVITY_MAX + 9));
        assert_eq!(activity[0].outcome, Outcome::Failed);
        assert_eq!(activity[ACTIVITY_MAX - 1].action, "action 10");
    }

    #[tokio::test]
    async fn any_agent_request_shows_the_agent_as_connected() {
        let app = app();
        let mut tab = open_tab(&app, 1).await;
        let s = status_of(&app).await;
        assert_eq!(s["agentConnected"], false);
        assert_eq!(s["agentRecentMs"], 0);
        // a route outside the link
        assert_eq!(send(&app, agent(Request::get("/api/health"))).await.0, StatusCode::OK);
        loop {
            if tab.until("state").await["agentConnected"] == true {
                break;
            }
        }
        let s = status_of(&app).await;
        assert_eq!(s["agentConnected"], true);
        assert!(s["agentRecentMs"].as_u64().unwrap() > 0);
        assert!(s["activity"].as_array().unwrap().is_empty());
    }

    #[test]
    fn the_agent_stops_counting_as_connected_after_a_while() {
        let link = Link::new();
        link.agent_called();
        let inner = link.lock();
        let seen = inner.agent_seen.unwrap();
        let almost = inner.status(seen + AGENT_RECENT - Duration::from_secs(1));
        assert!(almost.agent_connected);
        assert_eq!(almost.agent_recent_ms, 1000);
        let later = inner.status(seen + AGENT_RECENT + Duration::from_secs(1));
        assert!(!later.agent_connected);
        assert_eq!(later.agent_recent_ms, 0);
    }

    #[tokio::test]
    async fn the_host_and_origin_guard_covers_every_link_route() {
        let app = app();
        let routes = [
            (Method::GET, "/api/link/status"),
            (Method::GET, "/api/link/events"),
            (Method::POST, "/api/link/tabs/x/focus"),
            (Method::POST, "/api/link/pause"),
            (Method::POST, "/api/link/resume"),
            (Method::POST, "/api/link/command"),
            (Method::GET, "/api/link/screen"),
            (Method::POST, "/api/link/tabs/x/result"),
        ];
        for (method, uri) in routes {
            for (name, value) in [
                (header::HOST, "evil.example:7878"),
                (header::HOST, "127.0.0.1:9999"),
                (header::ORIGIN, "http://evil.example"),
                (header::ORIGIN, "null"),
            ] {
                let req = Request::builder()
                    .method(method.clone())
                    .uri(uri)
                    .header(name.clone(), value)
                    .header(AGENT_HEADER, "1")
                    .body(Body::empty())
                    .unwrap();
                let res = app.clone().oneshot(req).await.unwrap();
                assert_eq!(res.status(), StatusCode::FORBIDDEN, "{method} {uri} {name}: {value}");
                let body = res.into_body().collect().await.unwrap().to_bytes();
                assert!(String::from_utf8_lossy(&body).contains("is not this dashboard"));
            }
        }
        // the guard runs first: a refused request is neither an agent call nor an activity
        let s = status_of(&app).await;
        assert_eq!(s["agentConnected"], false);
        assert_eq!(s["paused"], false);
        assert!(s["activity"].as_array().unwrap().is_empty());
        assert!(tab_ids(&s).is_empty());
        // its own Origin passes
        let req = Request::post("/api/link/pause")
            .header(header::HOST, "127.0.0.1:7878")
            .header(header::ORIGIN, "http://127.0.0.1:7878")
            .body(Body::empty())
            .unwrap();
        assert_eq!(send(&app, req).await.0, StatusCode::OK);
    }

    /// Over a real connection: the server must notice a closed tab by itself, well before the
    /// next keep-alive.
    #[tokio::test]
    async fn closing_the_connection_drops_the_tab() {
        let app = app();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = app.clone();
        let serving = tokio::spawn(async move { axum::serve(listener, server).await });
        let socket = tokio::task::spawn_blocking(move || {
            let mut socket = std::net::TcpStream::connect(addr).unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            write!(socket, "GET /api/link/events HTTP/1.1\r\nHost: 127.0.0.1:7878\r\n\r\n").unwrap();
            let mut seen = Vec::new();
            let mut chunk = [0u8; 1024];
            while !String::from_utf8_lossy(&seen).contains("event: hello") {
                let n = socket.read(&mut chunk).unwrap();
                assert!(n > 0, "the server closed the channel");
                seen.extend_from_slice(&chunk[..n]);
            }
            socket
        })
        .await
        .unwrap();
        assert_eq!(tab_ids(&status_of(&app).await).len(), 1);
        drop(socket);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !tab_ids(&status_of(&app).await).is_empty() {
            assert!(Instant::now() < deadline, "the closed tab is still connected");
            tokio::task::spawn_blocking(|| std::thread::sleep(Duration::from_millis(20))).await.unwrap();
        }
        serving.abort();
    }
}
