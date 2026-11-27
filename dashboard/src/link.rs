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
//! An agent marks its requests with the header `X-LiterArthur-Agent: 1` (any value counts). This
//! is not a security boundary: it only limits what the link's tools can do. Routes added to
//! `routes` go in one of two groups: agent-facing (refused while paused) or tab-only (refused to
//! agents).

use std::collections::VecDeque;
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::{
    extract::{Path as UrlPath, Query, Request, State},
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
use serde_json::json;
use tokio::sync::mpsc;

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

pub const PAUSED_REASON: &str =
    "the user paused the Dashboard link; it works again after they click Resume in the Dashboard";
pub const TAB_ONLY_REASON: &str = "only the Dashboard tab may do this; an agent request is refused";

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
// So far the server itself records refusals only; `Ok` and `Failed` are for the agent actions.
#[cfg_attr(not(test), allow(dead_code))]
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

#[derive(Default)]
struct Inner {
    tabs: Vec<Tab>,
    /// Tabs ever connected.
    connections: u64,
    paused: bool,
    agent_seen: Option<Instant>,
    /// Newest first.
    activity: VecDeque<Activity>,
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
            target: self.tabs.iter().max_by_key(|t| t.recency()).map(|t| t.id.clone()),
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
        self.tabs.retain(|tab| tab.send(state.clone()));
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
}

impl Link {
    pub fn new() -> Self {
        let run = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
        Link { inner: Mutex::default(), run }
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
            action: action.into(),
            outcome,
            detail: detail.into(),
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
        if inner.tabs.len() != before {
            inner.broadcast();
        }
    }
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

/// The `/api/link/*` routes. The caller adds the Host / Origin guard and `note_agent`.
pub fn routes(link: Arc<Link>) -> Router {
    let agent_facing = Router::new()
        .route("/api/link/status", get(status))
        .route_layer(from_fn_with_state(link.clone(), refuse_while_paused));
    let tab = Router::new()
        .route("/api/link/events", get(events))
        .route("/api/link/tabs/{id}/focus", post(focus))
        .route("/api/link/pause", post(pause))
        .route("/api/link/resume", post(resume))
        .route_layer(from_fn_with_state(link.clone(), tab_only));
    agent_facing.merge(tab).with_state(link)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{header, request::Builder, Method};
    use http_body_util::BodyExt;
    use serde_json::Value;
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
