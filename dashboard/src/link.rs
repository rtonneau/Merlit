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
//! **Agent requests.** An agent marks its requests with the header `X-Merlit-Agent: 1` (any
//! value counts). This is not a security boundary: it only limits what the link's tools can do.
//! `agent_gate` covers every route of the app and denies by default: `agent_rule` lists what is
//! open, by method and by the route the router matched, so a route added later is closed to agents
//! until it is listed there. While paused an agent is refused everything, reads included (423;
//! the tab-only routes stay 403). The writes that apply at once are listed in the activity list,
//! done or not, and after a successful one the state tells every tab what changed (`changes`), so
//! it can load that again. Anything else is refused (403), naming the Confirm request where one
//! applies. Some of the open routes also do what is closed: their handlers refuse that form to
//! agents, from the body as they themselves read it (a rename: `TAG_RENAME_REASON`,
//! `AUTHOR_RENAME_REASON`; a Collection's place and filters: `COLLECTION_MOVE_REASON`,
//! `COLLECTION_FILTERS_REASON`).
//!
//! Routes added to `routes` go in one of three groups: agent-facing (refused to agents while
//! paused), the screen routes (refused to everyone while paused, by `Link::dispatch`) or tab-only
//! (refused to agents). Those three apply their own rules (`AgentRule::OwnRules`).
//!
//! **Confirm requests** (`confirm.rs` says what each kind shows and does). An agent asks for a
//! protected action with `POST /api/link/confirm`; the target tab gets a `confirm` event with what
//! it will do and shows it. Only that tab's accept (`POST /api/link/confirm/{id}/accept`, tab-only)
//! runs it, once: the step from `pending` to `running` is taken under this module's lock. One
//! request waits at a time. It ends without running when the user rejects it, when it expires
//! (`CONFIRM_TIMEOUT`), when the link is paused, when its tab closes or loses its channel, or
//! (confirm.rs) when what it showed has changed. The state carries the one that waits or runs
//! (`confirm`), and `GET /api/link/confirm/{id}` gives any of the last `CONFIRMS_KEPT`.

use std::collections::{HashMap, VecDeque};
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::{
    body::Body,
    extract::{
        rejection::JsonRejection, DefaultBodyLimit, FromRequestParts, MatchedPath, Path as UrlPath, Query,
        RawPathParams, Request, State,
    },
    http::{HeaderMap, Method, StatusCode},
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
pub const AGENT_HEADER: &str = "x-merlit-agent";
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
/// Longest summary of a Confirm request: its activity entry (`confirm: <summary>`) is never cut.
pub const SUMMARY_MAX: usize = ACTION_MAX - "confirm: ".len();
/// The command that reads the screen (`GET /api/link/screen`).
const READ_SCREEN: &str = "state";
/// Agent changes the state carries for the tabs; the oldest go first.
const CHANGES_MAX: usize = 20;
/// How long a Confirm request waits for the user's answer.
pub const CONFIRM_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// Ended Confirm requests kept, so that the agent can read their outcome.
const CONFIRMS_KEPT: usize = 20;

pub const NO_TAB_REASON: &str =
    "no Dashboard tab is connected; the user must open Merlit (`merlit app`) or the Dashboard in a browser";
pub const TAB_STUCK_REASON: &str = "the Dashboard tab stopped reading its channel, which is now \
    closed; it reconnects by itself, so try again";
pub const TAB_CLOSED_REASON: &str = "the Dashboard tab closed before it answered; the command may or may not have run";
pub const PAUSED_MEANWHILE_REASON: &str = "the user paused the Dashboard link before the tab \
    answered; the command may or may not have run";
pub const PAUSED_REASON: &str =
    "the user paused the Dashboard link; it works again after they click Resume in the Dashboard";
pub const TAB_ONLY_REASON: &str = "only the Dashboard tab may do this; an agent request is refused";
pub const NOT_OPEN_REASON: &str = "this is not open to agents; the user can do it in the Dashboard";
pub const SETTINGS_REASON: &str = "settings and API keys are not open to agents, to read or to \
    change; the user uses the Dashboard's Settings view";
pub const PDF_FILES_REASON: &str =
    "agents cannot add or remove PDFs; the user does it in the Library's Add papers panel";
pub const AUTHOR_REMOVAL_REASON: &str =
    "an agent cannot delete an Author entry; the user can do it in the Dashboard's Authors view";
pub const FIGURE_BUTTON_REASON: &str = "opening digiplot and importing a Digitisation are the user's buttons in \
    the Figures tab (an import is signed by the user); agents digitise only in their figure tasks, with method auto";
pub const VERIFY_REASON: &str = "Mark verified is the user's click: it says a human compared the Overlay with the \
    PDF page, so it is closed to agents and has no Confirm request";
pub const MAINTENANCE_REASON: &str =
    "a Maintenance command is the user's button in the Dashboard; an agent request is refused";
pub const BULK_TASKS_REASON: &str = "an agent makes the task of one decided issue at a time \
    (POST /api/issues/{id}/task); only the user makes those of all decided issues";
pub const COLLECTION_MOVE_REASON: &str =
    "an agent cannot move a Collection; the user can do it in the Dashboard's side bar";
pub const COLLECTION_FILTERS_REASON: &str = "an agent cannot change the saved filters of a Smart collection; \
    the user can do it in the Dashboard's Library (Edit filters)";
pub const CONFIRM_BUSY_REASON: &str = "another Confirm request waits for the user's answer or \
    runs; read its outcome (GET /api/link/confirm/<id>) and ask again when it has ended";
pub const CONFIRM_TAB_GONE_REASON: &str = "the Dashboard tab that showed it closed or lost its channel; nothing ran";
pub const CONFIRM_PAUSED_REASON: &str = "the user paused the Dashboard link; nothing ran";
pub const CONFIRM_REJECTED_REASON: &str = "the user rejected it; nothing ran";
pub const CONFIRM_RUNNING_REASON: &str = "the user has accepted it already and it runs";
pub const CONFIRM_OTHER_TAB_REASON: &str =
    "this Confirm request is shown in another Dashboard tab; only that tab can answer it";
pub const CONFIRM_UNKNOWN_REASON: &str = "no such Confirm request";

/// The refusal of an action that a Confirm request is for.
macro_rules! needs_confirm {
    ($what:literal) => {
        concat!($what, " needs a Confirm request: it runs only after the user confirms it in the Dashboard")
    };
}
pub const INGEST_REASON: &str = needs_confirm!("starting an Ingest run");
pub const BATCH_REASON: &str = needs_confirm!("starting a Batch");
pub const RULING_REASON: &str = needs_confirm!("a Ruling");
pub const MARK_DONE_REASON: &str = needs_confirm!("Mark done");
pub const TAG_RENAME_REASON: &str = needs_confirm!("a tag rename");
pub const TAG_REMOVAL_REASON: &str = needs_confirm!("a tag removal");
pub const AUTHOR_RENAME_REASON: &str = needs_confirm!("an author rename or merge");
/// Listed references are the user's in this version: an agent neither looks works up nor changes them.
pub const REFERENCES_REASON: &str =
    "Listed references are not open to agents in this version; the user adds and edits them in the References view";
pub const COLLECTION_REMOVAL_REASON: &str = needs_confirm!("deleting a Collection");

#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Ok,
    Refused,
    Failed,
}

/// One thing the agent did.
#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Clone, Debug, Serialize)]
pub struct Activity {
    /// Local time, RFC 3339.
    pub time: String,
    pub action: String,
    pub outcome: Outcome,
    /// Why it was refused or failed; may be empty.
    pub detail: String,
}

/// A change an agent made, for the tabs to show and to load again what it changed.
#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Clone, Debug, Serialize)]
pub struct Change {
    /// When, in ms since 1970 on the clock the tabs read too; each later than the one before, so
    /// a tab knows which ones it has not taken.
    pub at: u64,
    /// What the agent did.
    pub what: String,
    /// The views that show what changed ("Ingest": the run status of the Library's Add papers
    /// panel, after a confirmed Ingest run).
    pub views: &'static [&'static str],
    /// The folder of the one paper that changed.
    pub paper: Option<String>,
    /// The folders of several papers that changed (a confirmed tag or author change).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, tsify(optional))]
    pub papers: Vec<String>,
    /// The viewer "Open with" starts with may have changed.
    pub viewers: bool,
}

/// Where a Confirm request is.
#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ConfirmState {
    /// Shown in its tab; waits for the user's answer.
    Pending,
    /// The user accepted it; it is checked again and runs.
    Running,
    /// It ran; `result` is what the action answered.
    Done,
    /// It ran and failed; `reason` is the error.
    Failed,
    Rejected,
    Expired,
    /// What it showed has changed since it was asked: it did not run.
    Stale,
    /// Paused, or its tab closed or lost its channel: it did not run.
    Cancelled,
}

impl ConfirmState {
    fn word(self) -> &'static str {
        match self {
            ConfirmState::Pending => "pending",
            ConfirmState::Running => "running",
            ConfirmState::Done => "done",
            ConfirmState::Failed => "failed",
            ConfirmState::Rejected => "rejected",
            ConfirmState::Expired => "expired",
            ConfirmState::Stale => "stale",
            ConfirmState::Cancelled => "cancelled",
        }
    }
}

/// One Confirm request, as the agent reads it and its tab shows it.
#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Confirm {
    pub id: String,
    /// The kind (`confirm::Request::action`).
    pub action: &'static str,
    /// One line: what it does.
    pub summary: String,
    /// The tab it is shown in: the only one that may answer it.
    pub tab: String,
    pub state: ConfirmState,
    /// Why it ended without running, or the error it failed with; empty otherwise.
    pub reason: String,
    /// What the action answered, once done; null otherwise.
    #[cfg_attr(
        test,
        tsify(
            type = "IngestStarted | BatchStarted | IssueWritten | TagsWritten | AuthorsWritten | CollectionSaved | null"
        )
    )]
    pub result: Value,
    /// Ms since 1970.
    pub created_at: u64,
    pub expires_at: u64,
    /// 0 until it ends.
    pub ended_at: u64,
    /// What the tab shows (confirm.rs).
    #[cfg_attr(
        test,
        tsify(
            type = "IngestPreview | BatchPreview | RulingPreview | DonePreview | TagRenamePreview | TagRemovePreview | AuthorRenamePreview | CollectionRemovePreview"
        )
    )]
    pub preview: Value,
    /// What runs, fixed when it was asked, and the fingerprint of what it showed.
    #[serde(skip)]
    pub plan: Arc<crate::confirm::Plan>,
}

/// The Confirm request that waits or runs, as the state carries it (without what it shows).
#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmSummary {
    pub id: String,
    pub action: &'static str,
    pub summary: String,
    pub tab: String,
    pub state: ConfirmState,
    pub expires_at: u64,
}

/// What a confirmed action changed, for the tabs (`Change`).
pub struct Changed {
    pub what: String,
    pub views: &'static [&'static str],
    pub papers: Vec<String>,
}

#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TabInfo {
    pub id: String,
    /// When the tab last had focus (its clock, ms since 1970); 0 when it never had it.
    pub focused_at: u64,
}

/// What `GET /api/link/status` returns and what a `state` event carries.
#[cfg_attr(test, derive(tsify::Tsify))]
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
    /// The agent's latest changes, oldest first.
    pub changes: Vec<Change>,
    /// `at` of the newest change no longer in `changes`; 0 when none was dropped.
    pub changes_dropped_at: u64,
    /// The Confirm request that waits for the user or runs; null when none.
    pub confirm: Option<ConfirmSummary>,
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

/// Why a command (or a Confirm request) has no result.
#[derive(Debug)]
pub(crate) struct CommandError {
    pub(crate) status: StatusCode,
    outcome: Outcome,
    pub(crate) reason: String,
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
    /// Oldest first.
    changes: VecDeque<Change>,
    /// `at` of the latest change.
    changed_at: u64,
    changes_dropped_at: u64,
    /// Commands ever sent.
    commands: u64,
    /// By command id.
    pending: HashMap<u64, Pending>,
    /// Confirm requests ever made.
    confirms: u64,
    /// The Confirm request that waits or runs.
    confirm: Option<Confirm>,
    /// The latest ended ones, newest first.
    ended: VecDeque<Confirm>,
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
            tabs: self.tabs.iter().map(|t| TabInfo { id: t.id.clone(), focused_at: t.focused_at }).collect(),
            free_channels: MAX_CHANNELS.saturating_sub(self.tabs.len()),
            target: self.target().map(|t| t.id.clone()),
            activity: self.activity.iter().cloned().collect(),
            changes: self.changes.iter().cloned().collect(),
            changes_dropped_at: self.changes_dropped_at,
            confirm: self.confirm.as_ref().map(|c| ConfirmSummary {
                id: c.id.clone(),
                action: c.action,
                summary: c.summary.clone(),
                tab: c.tab.clone(),
                state: c.state,
                expires_at: c.expires_at,
            }),
        }
    }

    fn list(&mut self, entry: Activity) {
        self.activity.push_front(entry);
        self.activity.truncate(ACTIVITY_MAX);
    }

    fn state_event(&self) -> Event {
        event("state", &json!(self.status(Instant::now())))
    }

    /// Send the current state to every connected tab, and drop those that cannot take it. A tab
    /// dropped this way ends its Confirm request, which the others are told of too.
    fn broadcast(&mut self) {
        loop {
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
            let mut ended = false;
            for tab in dropped {
                ended |= self.tab_gone(&tab);
            }
            if !ended {
                return;
            }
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

    /// A tab is no longer listed: its commands fail, its Confirm request ends. True when one ended.
    fn tab_gone(&mut self, tab: &str) -> bool {
        self.drop_pending(tab);
        self.cancel_confirm_of(tab)
    }

    /// The tab lost its channel: a Confirm request it shows and the user has not accepted ends.
    fn cancel_confirm_of(&mut self, tab: &str) -> bool {
        let shown = self.confirm.as_ref().is_some_and(|c| c.tab == tab && c.state == ConfirmState::Pending);
        if shown {
            self.end_confirm(ConfirmState::Cancelled, CONFIRM_TAB_GONE_REASON.into(), Value::Null);
        }
        shown
    }

    /// End the Confirm request that waits or runs, list it, and keep it for the agent to read.
    fn end_confirm(&mut self, state: ConfirmState, reason: String, result: Value) -> Option<Confirm> {
        let mut c = self.confirm.take()?;
        c.state = state;
        c.reason = reason;
        c.result = result;
        c.ended_at = epoch_ms();
        let outcome = match state {
            ConfirmState::Done => Outcome::Ok,
            ConfirmState::Failed => Outcome::Failed,
            _ => Outcome::Refused,
        };
        let detail =
            if c.reason.is_empty() { state.word().to_string() } else { format!("{}: {}", state.word(), c.reason) };
        self.list(activity(format!("confirm: {}", c.summary), outcome, detail));
        self.ended.push_front(c.clone());
        self.ended.truncate(CONFIRMS_KEPT);
        Some(c)
    }

    /// The waiting Confirm request expires once its time has passed. True when it did.
    fn expire_due(&mut self, now: u64, minutes: f32) -> bool {
        let due = self.confirm.as_ref().is_some_and(|c| c.state == ConfirmState::Pending && now >= c.expires_at);
        if due {
            let reason = format!("the user did not answer within {minutes} min; nothing ran");
            self.end_confirm(ConfirmState::Expired, reason, Value::Null);
        }
        due
    }

    /// Why the Confirm request `id` cannot be answered now: it has ended, or there is none.
    fn not_waiting(&self, id: &str) -> (StatusCode, String) {
        if let Some(c) = self.confirm.as_ref().filter(|c| c.id == id) {
            return match c.state {
                ConfirmState::Running => (StatusCode::CONFLICT, CONFIRM_RUNNING_REASON.into()),
                _ => (StatusCode::CONFLICT, format!("this Confirm request is {}", c.state.word())),
            };
        }
        match self.ended.iter().find(|c| c.id == id) {
            Some(c) => (StatusCode::CONFLICT, format!("this Confirm request has ended: {}", c.state.word())),
            None => (StatusCode::NOT_FOUND, CONFIRM_UNKNOWN_REASON.into()),
        }
    }

    /// Add an agent change to the state, for the tabs.
    #[allow(clippy::too_many_arguments)]
    fn change(
        &mut self,
        what: String,
        views: &'static [&'static str],
        paper: Option<String>,
        papers: Vec<String>,
        viewers: bool,
    ) {
        self.changed_at = epoch_ms().max(self.changed_at + 1);
        let change = Change { at: self.changed_at, what: bounded(what, DETAIL_MAX), views, paper, papers, viewers };
        self.changes.push_back(change);
        while self.changes.len() > CHANGES_MAX {
            if let Some(dropped) = self.changes.pop_front() {
                self.changes_dropped_at = dropped.at;
            }
        }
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
    /// How long a Confirm request waits for the user.
    confirm_timeout: Duration,
}

impl Link {
    pub fn new() -> Self {
        let run = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
        Link { inner: Mutex::default(), run, timeout: COMMAND_TIMEOUT, confirm_timeout: CONFIRM_TIMEOUT }
    }

    /// A link whose Confirm requests wait only `wait` (tests).
    #[cfg(test)]
    pub fn with_confirm_timeout(wait: Duration) -> Self {
        Link { confirm_timeout: wait, ..Link::new() }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The lock, with a waiting Confirm request whose time has passed ended (and told).
    fn lock_current(&self) -> MutexGuard<'_, Inner> {
        let mut inner = self.lock();
        if inner.expire_due(epoch_ms(), self.confirm_minutes()) {
            inner.broadcast();
        }
        inner
    }

    fn confirm_minutes(&self) -> f32 {
        self.confirm_timeout.as_secs_f32() / 60.0
    }

    pub fn status(&self) -> Status {
        self.lock_current().status(Instant::now())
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
            // A request the user has accepted runs on: the click was the user's.
            if inner.confirm.as_ref().is_some_and(|c| c.state == ConfirmState::Pending) {
                inner.end_confirm(ConfirmState::Cancelled, CONFIRM_PAUSED_REASON.into(), Value::Null);
            }
        }
        inner.broadcast();
        inner.status(Instant::now())
    }

    // ---- Confirm requests ----

    /// Why no Confirm request can be made now (paused, one waits or runs, no tab), or None.
    fn confirm_refusal(inner: &Inner) -> Option<CommandError> {
        if inner.paused {
            Some(CommandError::refused(StatusCode::LOCKED, PAUSED_REASON))
        } else if inner.confirm.is_some() {
            Some(CommandError::refused(StatusCode::CONFLICT, CONFIRM_BUSY_REASON))
        } else if inner.tabs.is_empty() {
            Some(CommandError::refused(StatusCode::CONFLICT, NO_TAB_REASON))
        } else {
            None
        }
    }

    /// Ok when a Confirm request could be made now (checked again when it is made).
    pub(crate) fn can_confirm(&self) -> Result<(), CommandError> {
        Self::confirm_refusal(&self.lock_current()).map_or(Ok(()), Err)
    }

    /// Show a Confirm request in the target tab. The checks, the choice of the tab and the send
    /// are one step, as for a command.
    pub(crate) fn open_confirm(
        &self,
        plan: Arc<crate::confirm::Plan>,
        action: &'static str,
        summary: String,
        preview: Value,
    ) -> Result<Confirm, CommandError> {
        let mut inner = self.lock_current();
        if let Some(refusal) = Self::confirm_refusal(&inner) {
            return Err(refusal);
        }
        let Some(tab) = inner.target().map(|t| t.id.clone()) else {
            return Err(CommandError::refused(StatusCode::CONFLICT, NO_TAB_REASON));
        };
        inner.confirms += 1;
        let now = epoch_ms();
        let confirm = Confirm {
            id: format!("confirm-{:x}-{}", self.run, inner.confirms),
            action,
            summary: bounded(summary, SUMMARY_MAX),
            tab: tab.clone(),
            state: ConfirmState::Pending,
            reason: String::new(),
            result: Value::Null,
            created_at: now,
            expires_at: now + self.confirm_timeout.as_millis() as u64,
            ended_at: 0,
            preview,
            plan,
        };
        if !inner.target().is_some_and(|t| t.send(event("confirm", &json!(confirm)))) {
            inner.tabs.retain(|t| t.id != tab);
            inner.tab_gone(&tab);
            inner.broadcast();
            return Err(CommandError::failed(StatusCode::BAD_GATEWAY, TAB_STUCK_REASON));
        }
        let entry = activity(
            format!("confirm: {}", confirm.summary),
            Outcome::Ok,
            "asked; it runs only when the user accepts it in the Dashboard".into(),
        );
        inner.list(entry);
        inner.confirm = Some(confirm.clone());
        inner.broadcast();
        Ok(confirm)
    }

    pub(crate) fn confirm_timeout(&self) -> Duration {
        self.confirm_timeout
    }

    /// The Confirm request `id`, waiting, running or one of the last that ended.
    pub fn confirm(&self, id: &str) -> Option<Confirm> {
        let inner = self.lock_current();
        inner.confirm.iter().chain(inner.ended.iter()).find(|c| c.id == id).cloned()
    }

    /// The user accepted the Confirm request `id` in the tab `tab`: it goes from pending to
    /// running, once. Err: why it cannot (it is not pending, or another tab shows it).
    pub(crate) fn take_confirm(&self, id: &str, tab: &str) -> Result<Confirm, (StatusCode, String)> {
        let mut inner = self.lock_current();
        let waiting = inner.confirm.as_ref().is_some_and(|c| c.id == id && c.state == ConfirmState::Pending);
        if !waiting {
            return Err(inner.not_waiting(id));
        }
        // A pause or a lost channel would have ended it: the tab is still connected, unpaused.
        let confirm = inner.confirm.as_mut().filter(|c| c.tab == tab);
        let Some(confirm) = confirm else {
            return Err((StatusCode::CONFLICT, CONFIRM_OTHER_TAB_REASON.into()));
        };
        confirm.state = ConfirmState::Running;
        let taken = confirm.clone();
        inner.broadcast();
        Ok(taken)
    }

    /// The user rejected the Confirm request `id` in the tab `tab`.
    pub(crate) fn reject_confirm(&self, id: &str, tab: &str) -> Result<Confirm, (StatusCode, String)> {
        let mut inner = self.lock_current();
        let waiting = inner.confirm.as_ref().is_some_and(|c| c.id == id && c.state == ConfirmState::Pending);
        if !waiting {
            return Err(inner.not_waiting(id));
        }
        if inner.confirm.as_ref().is_some_and(|c| c.tab != tab) {
            return Err((StatusCode::CONFLICT, CONFIRM_OTHER_TAB_REASON.into()));
        }
        let ended = inner.end_confirm(ConfirmState::Rejected, CONFIRM_REJECTED_REASON.into(), Value::Null);
        inner.broadcast();
        ended.ok_or((StatusCode::INTERNAL_SERVER_ERROR, "the request vanished".into()))
    }

    /// The running Confirm request `id` has ended; with `changed`, the tabs learn what changed.
    pub(crate) fn finish_confirm(
        &self,
        id: &str,
        state: ConfirmState,
        reason: String,
        result: Value,
        changed: Option<Changed>,
    ) -> Option<Confirm> {
        let mut inner = self.lock();
        if !inner.confirm.as_ref().is_some_and(|c| c.id == id && c.state == ConfirmState::Running) {
            return None;
        }
        let ended = inner.end_confirm(state, reason, result);
        if let Some(c) = changed {
            inner.change(c.what, c.views, None, c.papers, false);
        }
        inner.broadcast();
        ended
    }

    /// The time of the Confirm request `id` is up: it expires if it still waits.
    pub(crate) fn expire_confirm(&self, id: &str) {
        let mut inner = self.lock();
        if inner.confirm.as_ref().is_some_and(|c| c.id == id && c.state == ConfirmState::Pending) {
            let reason = format!("the user did not answer within {} min; nothing ran", self.confirm_minutes());
            inner.end_confirm(ConfirmState::Expired, reason, Value::Null);
            inner.broadcast();
        }
    }

    /// An agent sent a request.
    pub fn agent_called(&self) {
        let mut inner = self.lock();
        inner.agent_seen = Some(Instant::now());
        inner.broadcast();
    }

    /// Add an entry to the activity list.
    pub fn record(&self, action: impl Into<String>, outcome: Outcome, detail: impl Into<String>) {
        let entry = activity(action.into(), outcome, detail.into());
        let mut inner = self.lock();
        inner.list(entry);
        inner.broadcast();
    }

    /// List a write the agent made, and tell the tabs what it changed, in one state.
    fn wrote(&self, write: &AgentWrite, action: String, note: String, paper: Option<String>) {
        let what = if note.is_empty() { action.clone() } else { format!("{action}: {note}") };
        let entry = activity(action, Outcome::Ok, note);
        let mut inner = self.lock();
        inner.list(entry);
        inner.change(what, write.views, paper, Vec::new(), write.viewers);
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
            // It may still answer the commands it holds, but no Confirm request: none can be
            // accepted in a tab the server cannot reach.
            inner.cancel_confirm_of(&released.id);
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
            inner.tab_gone(id);
            inner.broadcast();
        }
    }

    /// Send a command to the target tab. The pause check, the choice of the tab and the send are
    /// one step, so no command leaves after a pause.
    fn dispatch(&self, name: &str, args: &Value) -> Result<(String, u64, oneshot::Receiver<TabReply>), CommandError> {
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
        let sent = event("command", &json!({ "id": command, "name": name, "args": args, "expiresAt": expires_at }));
        if !inner.target().is_some_and(|t| t.send(sent)) {
            // The command is lost: end the channel, so the tab starts again.
            inner.tabs.retain(|t| t.id != tab);
            inner.tab_gone(&tab);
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
        inner.pending.remove(&reply.command).is_some_and(|pending| pending.reply.send(reply).is_ok())
    }
}

/// An activity entry of now.
fn activity(action: String, outcome: Outcome, detail: String) -> Activity {
    Activity {
        time: chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
        action: bounded(action, ACTION_MAX),
        outcome,
        detail: bounded(detail, DETAIL_MAX),
    }
}

/// Milliseconds since 1970.
fn epoch_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// `text`, cut to `max` characters.
pub(crate) fn bounded(text: String, max: usize) -> String {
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
pub(crate) async fn refuse_while_paused(State(link): State<Arc<Link>>, req: Request, next: Next) -> Response {
    if is_agent(req.headers()) && link.paused() {
        return refuse(&link, &req, StatusCode::LOCKED, PAUSED_REASON);
    }
    next.run(req).await
}

/// The tab's own routes: closed to agents.
pub(crate) async fn tab_only(State(link): State<Arc<Link>>, req: Request, next: Next) -> Response {
    if is_agent(req.headers()) {
        return refuse(&link, &req, StatusCode::FORBIDDEN, TAB_ONLY_REASON);
    }
    next.run(req).await
}

// ---- What an agent may do ----

/// A write an agent may make at once.
#[derive(Debug, PartialEq)]
struct AgentWrite {
    /// What the activity list calls it, before the route's first parameter (when it has one).
    action: &'static str,
    /// The views that show what it changes.
    views: &'static [&'static str],
    /// The route's first parameter is the folder of the one paper whose data it changes.
    paper: bool,
    /// It may change the viewer "Open with" starts with.
    viewers: bool,
}

impl AgentWrite {
    const fn of(action: &'static str, views: &'static [&'static str]) -> Self {
        AgentWrite { action, views, paper: false, viewers: false }
    }
}

const SAVE_CARD: AgentWrite =
    AgentWrite { paper: true, ..AgentWrite::of("save card", &["Library", "Tags", "Authors"]) };
const OPEN_PDF: AgentWrite = AgentWrite { viewers: true, ..AgentWrite::of("open PDF", &[]) };
const EDIT_AUTHOR: AgentWrite = AgentWrite::of("edit author", &["Authors"]);
const ACCEPT_PROPOSALS: AgentWrite = AgentWrite::of("accept author proposals", &["Authors"]);
/// It writes nothing in the base.
const FETCH_AUTHORS: AgentWrite = AgentWrite::of("author fetch", &[]);
const ADD_TAG: AgentWrite = AgentWrite::of("add tag", &["Tags"]);
const DESCRIBE_TAG: AgentWrite = AgentWrite::of("edit tag", &["Tags"]);
const MAKE_TASK: AgentWrite = AgentWrite::of("make task for issue", &["Issues", "Tasks"]);
const SAVE_SELECTION: AgentWrite = AgentWrite::of("save task selection", &["Tasks"]);
// The tabs load the Collections again after every change; the Library also its search of the open one.
const CREATE_COLLECTION: AgentWrite = AgentWrite::of("create collection", &["Library"]);
const RENAME_COLLECTION: AgentWrite = AgentWrite::of("rename collection", &["Library"]);
const ADD_TO_COLLECTION: AgentWrite = AgentWrite::of("add papers to collection", &["Library"]);
const REMOVE_FROM_COLLECTION: AgentWrite = AgentWrite::of("remove papers from collection", &["Library"]);

#[derive(Debug, PartialEq)]
enum AgentRule {
    /// A read that changes nothing.
    Read,
    /// A change that applies at once: listed, and the open tabs are told.
    Write(&'static AgentWrite),
    /// A route of the link, which applies its own rules (see `routes`).
    OwnRules,
    /// Closed to agents, with the reason.
    Closed(&'static str),
}

/// Routes, with all below them, that hold settings or API keys.
const SETTINGS_ROUTES: [&str; 4] = ["/api/settings", "/api/keys", "/api/crossref", "/api/openalex"];

/// What an agent may do with `method` on `route`, the template the router matched (None: no
/// route, so the front end's files or a 404). Whatever is not listed is closed. A GET listed here
/// must change nothing when an agent sends it (the ingest scan removes no old upload then).
fn agent_rule(method: &Method, route: Option<&str>) -> AgentRule {
    use AgentRule::{Closed, OwnRules, Read, Write};
    // HEAD runs the GET handler.
    let method = if method == Method::HEAD { "GET" } else { method.as_str() };
    let Some(route) = route else {
        return if method == "GET" { Read } else { Closed(NOT_OPEN_REASON) };
    };
    let under = |top: &str| route.strip_prefix(top).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
    if SETTINGS_ROUTES.iter().any(|top| under(top)) {
        return Closed(SETTINGS_REASON);
    }
    match (method, route) {
        (
            "GET",
            "/api/health"
            | "/api/papers"
            | "/api/papers/{folder}"
            | "/api/papers/{folder}/meta"
            | "/api/papers/{folder}/page"
            | "/api/papers/{folder}/text"
            | "/api/papers/{folder}/assets/{file}"
            | "/api/papers/{folder}/digitised/{file}"
            | "/api/papers/{folder}/figures"
            | "/api/pdf/{folder}"
            | "/api/search"
            | "/api/semantic"
            | "/api/related"
            | "/api/authors"
            | "/api/tags"
            | "/api/collections"
            | "/api/references"
            | "/api/viewers"
            | "/api/issues"
            | "/api/issues/{id}"
            | "/api/tasks"
            | "/api/tasks/log"
            | "/api/ingest/scan"
            | "/api/ingest/status",
        ) => Read,

        ("PUT", "/api/papers/{folder}/meta") => Write(&SAVE_CARD),
        // The viewer is one of the configured ones, and agents cannot change the settings.
        ("POST", "/api/papers/{folder}/open" | "/api/papers/{folder}/pdfcraft") => Write(&OPEN_PDF),
        ("PUT", "/api/authors/{name}") => Write(&EDIT_AUTHOR),
        ("POST", "/api/authors/accept") => Write(&ACCEPT_PROPOSALS),
        ("POST", "/api/authors/fetch") => Write(&FETCH_AUTHORS),
        ("POST", "/api/tags") => Write(&ADD_TAG),
        ("PUT", "/api/tags/{name}") => Write(&DESCRIBE_TAG),
        ("POST", "/api/issues/{id}/task") => Write(&MAKE_TASK),
        ("PUT", "/api/tasks/selection") => Write(&SAVE_SELECTION),
        ("POST", "/api/collections") => Write(&CREATE_COLLECTION),
        ("PUT", "/api/collections/{id}") => Write(&RENAME_COLLECTION),
        ("POST", "/api/collections/{id}/papers/add") => Write(&ADD_TO_COLLECTION),
        ("POST", "/api/collections/{id}/papers/remove") => Write(&REMOVE_FROM_COLLECTION),

        // A Confirm request is asked and read by the agent (agent-facing), and answered by the tab
        // only (confirm.rs).
        ("GET", "/api/link/status" | "/api/link/screen" | "/api/link/events" | "/api/link/confirm/{id}")
        | (
            "POST",
            "/api/link/command"
            | "/api/link/pause"
            | "/api/link/resume"
            | "/api/link/tabs/{id}/focus"
            | "/api/link/tabs/{id}/result"
            | "/api/link/confirm"
            | "/api/link/confirm/{id}/accept"
            | "/api/link/confirm/{id}/reject",
        ) => OwnRules,

        ("POST", "/api/papers/{folder}/figures/open" | "/api/papers/{folder}/figures/import") => {
            Closed(FIGURE_BUTTON_REASON)
        }
        ("POST", "/api/papers/{folder}/figures/verify") => Closed(VERIFY_REASON),
        ("POST", "/api/ingest/start") => Closed(INGEST_REASON),
        ("POST", "/api/tasks/start") => Closed(BATCH_REASON),
        ("POST", "/api/issues/{id}/ruling") => Closed(RULING_REASON),
        ("POST", "/api/issues/{id}/done") => Closed(MARK_DONE_REASON),
        ("DELETE", "/api/tags/{name}") => Closed(TAG_REMOVAL_REASON),
        ("DELETE", "/api/authors/{name}") => Closed(AUTHOR_REMOVAL_REASON),
        ("DELETE", "/api/collections/{id}") => Closed(COLLECTION_REMOVAL_REASON),
        ("GET", "/api/references/lookup" | "/api/references/search")
        | ("POST", "/api/references" | "/api/references/import" | "/api/references/import/preview")
        | ("PUT" | "DELETE", "/api/references/{key}") => Closed(REFERENCES_REASON),
        ("POST", "/api/tasks/from-issues") => Closed(BULK_TASKS_REASON),
        ("POST", "/api/ingest/upload" | "/api/ingest/remove") => Closed(PDF_FILES_REASON),
        ("POST", "/api/maintenance/{command}") => Closed(MAINTENANCE_REASON),
        ("GET" | "POST", "/api/log") => Closed(crate::log::LOG_REASON),
        _ => Closed(NOT_OPEN_REASON),
    }
}

/// Layer over every route, inside `note_agent`: applies `agent_rule` to an agent's request.
/// Other requests pass as they are.
pub async fn agent_gate(State(link): State<Arc<Link>>, req: Request, next: Next) -> Response {
    if !is_agent(req.headers()) {
        return next.run(req).await;
    }
    let rule = agent_rule(req.method(), req.extensions().get::<MatchedPath>().map(MatchedPath::as_str));
    if rule == AgentRule::OwnRules {
        return next.run(req).await;
    }
    if link.paused() {
        return refuse(&link, &req, StatusCode::LOCKED, PAUSED_REASON);
    }
    match rule {
        AgentRule::Closed(reason) => refuse(&link, &req, StatusCode::FORBIDDEN, reason),
        AgentRule::Write(write) => run_write(link, write, req, next).await,
        AgentRule::Read | AgentRule::OwnRules => next.run(req).await,
    }
}

/// Run an agent's write and list it. In a task of its own: it runs to its end, is listed and
/// reaches the tabs also when the agent stops waiting for the answer.
async fn run_write(link: Arc<Link>, write: &'static AgentWrite, req: Request, next: Next) -> Response {
    let (mut parts, body) = req.into_parts();
    // The path as the router read it (percent-decoded), as the handler gets it.
    let target = RawPathParams::from_request_parts(&mut parts, &())
        .await
        .ok()
        .and_then(|params| params.iter().next().map(|(_, value)| value.to_string()));
    let req = Request::from_parts(parts, body);
    let action = match &target {
        Some(target) => format!("{} {target}", write.action),
        None => write.action.to_string(),
    };
    let task = tokio::spawn({
        let (link, action) = (link.clone(), action.clone());
        async move {
            let res = next.run(req).await;
            list_write(&link, write, action, target, res).await
        }
    });
    task.await.unwrap_or_else(|e| {
        link.record(action, Outcome::Failed, e.to_string());
        crate::error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
    })
}

/// List the write that was answered with `res`; the answer goes on unchanged.
async fn list_write(
    link: &Link,
    write: &AgentWrite,
    action: String,
    target: Option<String>,
    res: Response,
) -> Response {
    let status = res.status();
    if status.is_success() {
        let note = note_of(&res).unwrap_or_default();
        link.wrote(write, action, note, target.filter(|_| write.paper));
        return res;
    }
    let (parts, body) = res.into_parts();
    // An error answer is held in memory already.
    let bytes = axum::body::to_bytes(body, usize::MAX).await.unwrap_or_default();
    // A handler answers 403 to refuse this form of the write to an agent (a rename, a merge, a hidden character).
    let outcome = if status == StatusCode::FORBIDDEN { Outcome::Refused } else { Outcome::Failed };
    link.record(action, outcome, error_text(&bytes));
    Response::from_parts(parts, Body::from(bytes))
}

/// `res` with the reason it gives when it is an error answer (empty for a success).
pub(crate) async fn with_reason(res: Response) -> (Response, String) {
    if res.status().is_success() {
        return (res, String::new());
    }
    let (parts, body) = res.into_parts();
    // An error answer is held in memory already.
    let bytes = axum::body::to_bytes(body, usize::MAX).await.unwrap_or_default();
    let reason = error_text(&bytes);
    (Response::from_parts(parts, Body::from(bytes)), reason)
}

/// The reason an error answer gives: its `error` with the per-field `problems`, else its text.
pub(crate) fn error_text(body: &[u8]) -> String {
    let Ok(answer) = serde_json::from_slice::<Value>(body) else {
        return String::from_utf8_lossy(body).into_owned();
    };
    let mut text = answer["error"].as_str().unwrap_or_default().to_string();
    for (field, why) in answer["problems"].as_object().into_iter().flatten() {
        text.push_str(&format!("; {field}: {}", why.as_str().unwrap_or_default()));
    }
    text
}

#[derive(Clone)]
struct WriteNote(String);

/// `res` with a line about what its handler did, for the activity entry and the tabs' notice when
/// an agent made the write. It is not sent to the client.
pub fn noted(mut res: Response, note: impl Into<String>) -> Response {
    res.extensions_mut().insert(WriteNote(note.into()));
    res
}

/// The line [`noted`] put on `res`.
pub(crate) fn note_of(res: &Response) -> Option<String> {
    res.extensions().get::<WriteNote>().map(|n| n.0.clone())
}

// ---- The link's routes ----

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

async fn focus(State(link): State<Arc<Link>>, UrlPath(id): UrlPath<String>, Json(body): Json<FocusBody>) -> Response {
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
    task.await.unwrap_or_else(|e| Err(CommandError::failed(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandBody {
    command: String,
    #[serde(default)]
    args: serde_json::Map<String, Value>,
}

async fn command(State(link): State<Arc<Link>>, body: Result<Json<CommandBody>, JsonRejection>) -> Response {
    let Json(body) = match body {
        Ok(body) => body,
        // While paused the answer to any command is the pause.
        Err(_) if link.paused() => return crate::error(StatusCode::LOCKED, PAUSED_REASON),
        Err(e) => return crate::error(e.status(), e.body_text()),
    };
    let args = Value::Object(body.args);
    let action = if args.as_object().is_some_and(|a| a.is_empty()) {
        format!("screen: {}", body.command)
    } else {
        format!("screen: {} {args}", body.command)
    };
    // The Log names the command, never its arguments.
    let note = crate::log::Note {
        name: Some(format!("Screen command {}", bounded(body.command.clone(), 60))),
        ..Default::default()
    };
    let res = match run_listed(link, action, body.command, args).await {
        Ok((tab, result)) => Json(json!({ "tab": tab, "result": result })).into_response(),
        Err(e) => crate::error(e.status, e.reason),
    };
    crate::log::noted(res, note)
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

/// The `/api/link/*` routes. The caller adds the Host / Origin guard, `note_agent` and
/// `agent_gate`.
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
pub(crate) mod tests {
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

    pub(crate) async fn send(app: &Router, req: Request<Body>) -> (StatusCode, Value) {
        let res = app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    pub(crate) fn get_(uri: &str) -> Request<Body> {
        Request::get(uri).body(Body::empty()).unwrap()
    }

    pub(crate) fn post_(uri: &str) -> Request<Body> {
        Request::post(uri).body(Body::empty()).unwrap()
    }

    fn agent(builder: Builder) -> Request<Body> {
        builder.header("X-Merlit-Agent", "1").body(Body::empty()).unwrap()
    }

    fn focus_(id: &str, at: u64) -> Request<Body> {
        Request::post(format!("/api/link/tabs/{id}/focus"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({ "at": at }).to_string()))
            .unwrap()
    }

    pub(crate) async fn status_of(app: &Router) -> Value {
        let (st, v) = send(app, get_("/api/link/status")).await;
        assert_eq!(st, StatusCode::OK);
        v
    }

    fn tab_ids(status: &Value) -> Vec<String> {
        status["tabs"].as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap().to_string()).collect()
    }

    /// A tab's open channel, as the server serves it. Dropping it closes the tab.
    pub(crate) struct Channel {
        body: Body,
        buffered: String,
        pub(crate) id: String,
    }

    impl Channel {
        /// The next event as (name, data), or None when the server ended the stream.
        pub(crate) async fn next(&mut self) -> Option<(String, Value)> {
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
        pub(crate) async fn until(&mut self, name: &str) -> Value {
            loop {
                let (event, data) = self.next().await.unwrap_or_else(|| panic!("stream ended before {name}"));
                if event == name {
                    return data;
                }
            }
        }
    }

    /// Open a channel; its first event must be `hello`.
    pub(crate) async fn open_tab(app: &Router, focused_at: u64) -> Channel {
        let res = app.clone().oneshot(get_(&format!("/api/link/events?focusedAt={focused_at}"))).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers()[header::CONTENT_TYPE], "text/event-stream");
        let mut channel = Channel { body: res.into_body(), buffered: String::new(), id: String::new() };
        let (name, data) = channel.next().await.expect("an event");
        assert_eq!(name, "hello");
        channel.id = data["id"].as_str().unwrap().to_string();
        channel
    }

    // scenario: agent-link/Window used last is the one moved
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

    // scenario: agent-link/Only the user pauses and resumes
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

    // scenario: agent-link/Restart clears pause and list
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

    // scenario: agent-link/Activity lists actions and refusals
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
    pub(crate) fn waiting(app: &Router, req: Request<Body>) -> tokio::task::JoinHandle<(StatusCode, Value)> {
        let app = app.clone();
        tokio::spawn(async move { send(&app, req).await })
    }

    /// The answer of a request that must not stay waiting.
    pub(crate) async fn soon(request: tokio::task::JoinHandle<(StatusCode, Value)>) -> (StatusCode, Value) {
        tokio::time::timeout(Duration::from_secs(30), request).await.expect("an answer").unwrap()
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

    // scenario: agent-link/Window used last is the one moved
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

    // scenario: agent-link/No open Dashboard refuses the command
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

    // scenario: agent-link/Unanswered command fails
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

    // scenario: agent-link/Unanswered command fails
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

    // scenario: agent-link/Pause ends what waits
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

    // ---- What an agent may do ----

    /// A `merlit build` step that writes `tools/base/started`, then waits (at most 30 s) for
    /// `tools/base/go` and does nothing.
    pub(crate) fn waiting_build(root: &std::path::Path, _: &[String], _: &mut dyn std::io::Write) -> u8 {
        let here = root.join("tools/base");
        std::fs::create_dir_all(&here).unwrap();
        std::fs::write(here.join("started"), "x").unwrap();
        let end = Instant::now() + Duration::from_secs(30);
        while !here.join("go").exists() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        0
    }

    /// A base on which the Dashboard's writes work, in git, with a stand-in for every script the
    /// server runs (those that would reach the OS keyring or an outside service only leave a `.ran`
    /// file) and for the `merlit build` steps index and bib, which do nothing.
    pub(crate) fn base(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("merlit-link-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let put = |rel: &str, text: &str| {
            let path = root.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        let card = |key: &str, year: u32, authors: &str, tags: &str| {
            format!(
                "---\nkey: {key}\ntitle: A paper\nauthors: [{authors}]\nyear: {year}\nadded: 2026-11-20\ndoi: 10.0000/{key}\ntags: [{tags}]\ntype: article\n---\n\nBody.\n"
            )
        };
        put("papers/2099_T_p/card.md", &card("T_2099", 2099, "Author A., Other B.", "flash, pfas"));
        put("papers/2099_T_p/2099_T_p.lite.md", "<!-- page 1 -->\n\nFirst.\n");
        put("papers/2099_T_p/assets/a.txt", "a");
        put("papers/2098_U_q/card.md", &card("U_2098", 2098, "Author A.", "flash"));
        put("papers/loose.pdf", "%PDF-1.7 x");
        put("tags.toml", "[tags]\nflash = \"\"\npfas = \"\"\nspare = \"\"\n");
        put("authors.toml", "[\"Gone G.\"]\nemail = \"g@example.org\"\n");
        put("collections.toml", "[[collections]]\nid = \"one\"\nname = \"One\"\npapers = [\"2099_T_p\"]\n");
        put("issues/open.md", "---\nstatus: open\npaper: 2099_T_p\n---\n# Open\n\nSee PDF p. 1.\n");
        put("issues/decided.md", "---\nstatus: decided\npaper: 2099_T_p\n---\n# Decided\n\n## Decision\n\nDo it.\n");
        put("tasks/t1.md", "---\nstatus: done\npaper: 2099_T_p\n---\nbody\n");
        std::fs::create_dir_all(merlit_cli::ingest::state_dir(&root)).unwrap();
        std::fs::write(merlit_cli::ingest::state_file(&root, "selection.json"), "{\"tasks\": [\"t1\"]}\n").unwrap();
        for script in ["apikeys", "crossref", "openalex"] {
            put(
                &format!("tools/base/{script}.py"),
                "import pathlib\npathlib.Path(__file__).with_suffix('.ran').write_text('x')\nprint('{}')\n",
            );
        }
        put("tools/generate.py", "print('exists t1')\n");
        crate::cardmeta::stub_build(&root, |_, _, _| 0);
        root
    }

    /// The app on `base`, whose generator is a stub. Start's launcher is no program at all.
    fn app_on(root: &std::path::Path) -> Router {
        let launcher = crate::tasks::Launcher { program: "no-such-batch-launcher".into(), args: vec![] };
        let generator = crate::tasks::Launcher {
            program: "python".into(),
            args: vec![root.join("tools/generate.py").display().to_string()],
        };
        crate::app_with_generator(root.to_path_buf(), launcher, generator)
    }

    /// Every file of the base, but git's and Python's own.
    pub(crate) fn snapshot(root: &std::path::Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
        let mut files = std::collections::BTreeMap::new();
        let mut dirs = vec![root.to_path_buf()];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if entry.path().is_dir() {
                    if name != ".git" && name != "__pycache__" {
                        dirs.push(entry.path());
                    }
                } else {
                    files.insert(entry.path(), std::fs::read(entry.path()).unwrap());
                }
            }
        }
        files
    }

    pub(crate) fn raw_(method: &str, uri: &str, content_type: &str, body: &str, by_agent: bool) -> Request<Body> {
        let mut builder = Request::builder().method(method).uri(uri);
        if !content_type.is_empty() {
            builder = builder.header(header::CONTENT_TYPE, content_type);
        }
        if by_agent {
            builder = builder.header("X-Merlit-Agent", "1");
        }
        builder.body(Body::from(body.to_string())).unwrap()
    }

    pub(crate) fn json_(method: &str, uri: &str, body: Option<Value>, by_agent: bool) -> Request<Body> {
        match body {
            Some(body) => raw_(method, uri, "application/json", &body.to_string(), by_agent),
            None => raw_(method, uri, "", "", by_agent),
        }
    }

    #[derive(Clone, Copy, Debug)]
    enum Open {
        /// A read: the handler answers with this status.
        Read(u16),
        /// A write that applies at once: the handler answers with this status.
        Write(u16),
        /// A route of the link open to agents; with no tab it answers with this status.
        Link(u16),
        TabOnly,
        Closed(&'static str),
    }

    struct Row {
        method: &'static str,
        /// The route as the app registers it; "" for a request no route takes.
        route: &'static str,
        uri: &'static str,
        body: Option<Value>,
        open: Open,
    }

    impl Row {
        fn request(&self, by_agent: bool) -> Request<Body> {
            if self.route == "/api/ingest/upload" {
                let form = "--XX\r\nContent-Disposition: form-data; name=\"file\"; filename=\"new.pdf\"\r\n\r\n%PDF-1.7 y\r\n--XX--\r\n";
                return raw_(self.method, self.uri, "multipart/form-data; boundary=XX", form, by_agent);
            }
            json_(self.method, self.uri, self.body.clone(), by_agent)
        }
    }

    fn row(method: &'static str, route: &'static str, uri: &'static str, body: Option<Value>, open: Open) -> Row {
        Row { method, route, uri, body, open }
    }

    /// Every route of the app, with a request that would work if let through.
    fn every_route() -> Vec<Row> {
        use Open::{Closed, Link as OfLink, Read, TabOnly, Write};
        let get = |route, uri, open| row("GET", route, uri, None, open);
        let accept = json!({ "proposals": [{ "name": "Author A.", "field": "affiliation", "proposed": "X", "source": "manual" }] });
        vec![
            get("/api/health", "/api/health", Read(200)),
            get("/api/papers", "/api/papers", Read(200)),
            get("/api/papers/{folder}", "/api/papers/2099_T_p", Read(200)),
            get("/api/papers/{folder}/meta", "/api/papers/2099_T_p/meta", Read(200)),
            row(
                "PUT",
                "/api/papers/{folder}/meta",
                "/api/papers/2099_T_p/meta",
                Some(json!({ "title": "Saved" })),
                Write(200),
            ),
            get("/api/papers/{folder}/page", "/api/papers/2099_T_p/page?page=1", Read(200)),
            get("/api/papers/{folder}/text", "/api/papers/2099_T_p/text", Read(200)),
            get("/api/papers/{folder}/assets/{file}", "/api/papers/2099_T_p/assets/a.txt", Read(200)),
            // no figures.yaml: not screened; no such Overlay
            get("/api/papers/{folder}/figures", "/api/papers/2099_T_p/figures", Read(200)),
            get("/api/papers/{folder}/digitised/{file}", "/api/papers/2099_T_p/digitised/x.overlay.png", Read(404)),
            // the Figures tab's buttons are the user's; Mark verified has no Confirm request either
            row(
                "POST",
                "/api/papers/{folder}/figures/open",
                "/api/papers/2099_T_p/figures/open",
                Some(json!({ "id": "img-0" })),
                Closed(FIGURE_BUTTON_REASON),
            ),
            row(
                "POST",
                "/api/papers/{folder}/figures/import",
                "/api/papers/2099_T_p/figures/import",
                Some(json!({ "id": "img-0" })),
                Closed(FIGURE_BUTTON_REASON),
            ),
            row(
                "POST",
                "/api/papers/{folder}/figures/verify",
                "/api/papers/2099_T_p/figures/verify",
                Some(json!({ "id": "img-0" })),
                Closed(VERIFY_REASON),
            ),
            // no PdfCraft is set up, and a viewer must be a configured one: nothing is started
            row("POST", "/api/papers/{folder}/pdfcraft", "/api/papers/2099_T_p/pdfcraft", Some(json!({})), Write(503)),
            row(
                "POST",
                "/api/papers/{folder}/open",
                "/api/papers/2099_T_p/open",
                Some(json!({ "viewer": "calc.exe" })),
                Write(404),
            ),
            // opens a folder on the user's desktop: not open to agents
            row("POST", "/api/papers/{folder}/reveal", "/api/papers/2099_T_p/reveal", None, Closed(NOT_OPEN_REASON)),
            get("/api/authors", "/api/authors", Read(200)),
            row("POST", "/api/authors/fetch", "/api/authors/fetch", None, Write(200)),
            row("POST", "/api/authors/accept", "/api/authors/accept", Some(accept), Write(200)),
            row(
                "PUT",
                "/api/authors/{name}",
                "/api/authors/Author%20A.",
                Some(json!({ "email": "a@example.org" })),
                Write(200),
            ),
            row("DELETE", "/api/authors/{name}", "/api/authors/Gone%20G.", None, Closed(AUTHOR_REMOVAL_REASON)),
            get("/api/tags", "/api/tags", Read(200)),
            row("POST", "/api/tags", "/api/tags", Some(json!({ "name": "new-tag" })), Write(201)),
            row("PUT", "/api/tags/{name}", "/api/tags/pfas", Some(json!({ "description": "d" })), Write(200)),
            row("DELETE", "/api/tags/{name}", "/api/tags/spare", None, Closed(TAG_REMOVAL_REASON)),
            get("/api/collections", "/api/collections", Read(200)),
            row("POST", "/api/collections", "/api/collections", Some(json!({ "name": "New" })), Write(201)),
            row("PUT", "/api/collections/{id}", "/api/collections/one", Some(json!({ "name": "Renamed" })), Write(200)),
            row(
                "POST",
                "/api/collections/{id}/papers/add",
                "/api/collections/one/papers/add",
                Some(json!({ "papers": ["2098_U_q"] })),
                Write(200),
            ),
            row(
                "POST",
                "/api/collections/{id}/papers/remove",
                "/api/collections/one/papers/remove",
                Some(json!({ "papers": ["2099_T_p"] })),
                Write(200),
            ),
            // not open to agents
            row("DELETE", "/api/collections/{id}", "/api/collections/one", None, Closed(COLLECTION_REMOVAL_REASON)),
            get("/api/references", "/api/references", Read(200)),
            get("/api/references/lookup", "/api/references/lookup?doi=10.0000%2Fx", Closed(REFERENCES_REASON)),
            get("/api/references/search", "/api/references/search?q=x", Closed(REFERENCES_REASON)),
            row(
                "POST",
                "/api/references",
                "/api/references",
                Some(json!({ "version": "", "kind": "misc", "fields": [] })),
                Closed(REFERENCES_REASON),
            ),
            row(
                "POST",
                "/api/references/import/preview",
                "/api/references/import/preview",
                Some(json!({})),
                Closed(REFERENCES_REASON),
            ),
            row(
                "POST",
                "/api/references/import",
                "/api/references/import",
                Some(json!({ "version": "", "entries": [] })),
                Closed(REFERENCES_REASON),
            ),
            row(
                "PUT",
                "/api/references/{key}",
                "/api/references/Doe_2020",
                Some(json!({ "version": "", "kind": "misc", "fields": [] })),
                Closed(REFERENCES_REASON),
            ),
            row(
                "DELETE",
                "/api/references/{key}",
                "/api/references/Doe_2020?version=",
                None,
                Closed(REFERENCES_REASON),
            ),
            get("/api/viewers", "/api/viewers", Read(200)),
            get("/api/search", "/api/search?q=First", Read(200)),
            // no q / key: the 400 comes before any model load
            get("/api/semantic", "/api/semantic", Read(400)),
            get("/api/related", "/api/related", Read(400)),
            get("/api/issues", "/api/issues", Read(200)),
            get("/api/issues/{id}", "/api/issues/open", Read(200)),
            row(
                "POST",
                "/api/issues/{id}/ruling",
                "/api/issues/open/ruling",
                Some(json!({ "text": "yes" })),
                Closed(RULING_REASON),
            ),
            row("POST", "/api/issues/{id}/task", "/api/issues/decided/task", None, Write(200)),
            row("POST", "/api/issues/{id}/done", "/api/issues/decided/done", None, Closed(MARK_DONE_REASON)),
            row("POST", "/api/tasks/from-issues", "/api/tasks/from-issues", None, Closed(BULK_TASKS_REASON)),
            get("/api/tasks", "/api/tasks", Read(200)),
            row("PUT", "/api/tasks/selection", "/api/tasks/selection", Some(json!({ "tasks": [] })), Write(200)),
            row("POST", "/api/tasks/start", "/api/tasks/start", Some(json!({ "ocr_cap": 0 })), Closed(BATCH_REASON)),
            get("/api/tasks/log", "/api/tasks/log", Read(200)),
            // the Batch review is the user's own: an agent neither reads nor settles Change sets
            get("/api/tasks/review", "/api/tasks/review", Closed(NOT_OPEN_REASON)),
            get(
                "/api/tasks/review/file",
                "/api/tasks/review/file?date=2020-01-01&task=a&path=x",
                Closed(NOT_OPEN_REASON),
            ),
            row(
                "POST",
                "/api/tasks/review/accept",
                "/api/tasks/review/accept",
                Some(json!({ "date": "2020-01-01" })),
                Closed(NOT_OPEN_REASON),
            ),
            row(
                "POST",
                "/api/tasks/review/reject",
                "/api/tasks/review/reject",
                Some(json!({ "date": "2020-01-01" })),
                Closed(NOT_OPEN_REASON),
            ),
            get("/api/ingest/scan", "/api/ingest/scan", Read(200)),
            row("POST", "/api/ingest/upload", "/api/ingest/upload", None, Closed(PDF_FILES_REASON)),
            row(
                "POST",
                "/api/ingest/remove",
                "/api/ingest/remove",
                Some(json!({ "pdf": "papers/loose.pdf" })),
                Closed(PDF_FILES_REASON),
            ),
            row(
                "POST",
                "/api/ingest/start",
                "/api/ingest/start",
                Some(json!({ "pdfs": ["papers/loose.pdf"] })),
                Closed(INGEST_REASON),
            ),
            get("/api/ingest/status", "/api/ingest/status", Read(200)),
            // the fixture paper has no PDF
            get("/api/pdf/{folder}", "/api/pdf/2099_T_p", Read(404)),
            get("/api/settings", "/api/settings", Closed(SETTINGS_REASON)),
            row("PUT", "/api/settings", "/api/settings", Some(json!({ "theme": "dark" })), Closed(SETTINGS_REASON)),
            row(
                "PUT",
                "/api/settings/data-root",
                "/api/settings/data-root",
                Some(json!({ "path": "x" })),
                Closed(SETTINGS_REASON),
            ),
            // turning the Word pane on or off is the user's
            get("/api/settings/word", "/api/settings/word", Closed(SETTINGS_REASON)),
            row(
                "PUT",
                "/api/settings/word",
                "/api/settings/word",
                Some(json!({ "on": true })),
                Closed(SETTINGS_REASON),
            ),
            get("/api/keys", "/api/keys", Closed(SETTINGS_REASON)),
            row(
                "PUT",
                "/api/keys/{name}",
                "/api/keys/openalex",
                Some(json!({ "value": "k" })),
                Closed(SETTINGS_REASON),
            ),
            row("DELETE", "/api/keys/{name}", "/api/keys/crossref", None, Closed(SETTINGS_REASON)),
            get("/api/crossref", "/api/crossref", Closed(SETTINGS_REASON)),
            row(
                "PUT",
                "/api/crossref/mailto",
                "/api/crossref/mailto",
                Some(json!({ "value": "a@example.org" })),
                Closed(SETTINGS_REASON),
            ),
            row("POST", "/api/crossref/test", "/api/crossref/test", None, Closed(SETTINGS_REASON)),
            row("POST", "/api/openalex/test", "/api/openalex/test", None, Closed(SETTINGS_REASON)),
            // not read by agents either: it holds the check's errors with their papers, the user's to run
            get("/api/maintenance", "/api/maintenance", Closed(NOT_OPEN_REASON)),
            get("/api/log", "/api/log", Closed(crate::log::LOG_REASON)),
            row("POST", "/api/log", "/api/log", Some(json!({ "entries": [] })), Closed(crate::log::LOG_REASON)),
            row("POST", "/api/maintenance/{command}", "/api/maintenance/check", None, Closed(MAINTENANCE_REASON)),
            get("/api/link/status", "/api/link/status", OfLink(200)),
            get("/api/link/screen", "/api/link/screen", OfLink(409)),
            row("POST", "/api/link/command", "/api/link/command", Some(json!({ "command": "refresh" })), OfLink(409)),
            get("/api/link/events", "/api/link/events", TabOnly),
            row("POST", "/api/link/tabs/{id}/focus", "/api/link/tabs/x/focus", Some(json!({ "at": 1 })), TabOnly),
            row(
                "POST",
                "/api/link/tabs/{id}/result",
                "/api/link/tabs/x/result",
                Some(json!({ "command": 1, "ok": true })),
                TabOnly,
            ),
            row("POST", "/api/link/pause", "/api/link/pause", None, TabOnly),
            row("POST", "/api/link/resume", "/api/link/resume", None, TabOnly),
            // with no tab, a Confirm request is refused before anything is read
            row("POST", "/api/link/confirm", "/api/link/confirm", Some(json!({ "action": "batch" })), OfLink(409)),
            get("/api/link/confirm/{id}", "/api/link/confirm/none", OfLink(404)),
            row(
                "POST",
                "/api/link/confirm/{id}/accept",
                "/api/link/confirm/x/accept",
                Some(json!({ "tab": "x" })),
                TabOnly,
            ),
            row(
                "POST",
                "/api/link/confirm/{id}/reject",
                "/api/link/confirm/x/reject",
                Some(json!({ "tab": "x" })),
                TabOnly,
            ),
        ]
    }

    /// Other ways to ask: paths no route takes, and methods a route does not have.
    fn other_requests() -> Vec<Row> {
        use Open::{Closed, Read};
        let other = |method, uri, open| row(method, "", uri, None, open);
        vec![
            other("GET", "/", Read(200)),
            other("GET", "/api/nope", Read(404)),
            // not the settings route, so not the settings either
            other("GET", "/api/settings/", Read(404)),
            other("GET", "/api/%73ettings", Read(404)),
            other("POST", "/api/publish/", Closed(NOT_OPEN_REASON)),
            other("PUT", "/api/tags/pfas/", Closed(NOT_OPEN_REASON)),
            other("PUT", "/api/%73ettings", Closed(NOT_OPEN_REASON)),
            other("DELETE", "/api/later", Closed(NOT_OPEN_REASON)),
            other("PATCH", "/api/settings", Closed(SETTINGS_REASON)),
            other("DELETE", "/api/papers/2099_T_p", Closed(NOT_OPEN_REASON)),
            other("GET", "/api/authors/Author%20A.", Closed(NOT_OPEN_REASON)),
            other("OPTIONS", "/api/papers", Closed(NOT_OPEN_REASON)),
            other("POST", "/api/link/status", Closed(NOT_OPEN_REASON)),
        ]
    }

    /// Every `(method, route)` the app registers, as its source says: `.route("..", get(..)..)`.
    pub(crate) fn registered() -> std::collections::BTreeSet<(String, String)> {
        let mut found = std::collections::BTreeSet::new();
        for source in [include_str!("lib.rs"), include_str!("link.rs"), include_str!("confirm.rs")] {
            let code = &source[..source.find("mod tests {").expect("the tests module")];
            for call in code.split(".route(").skip(1) {
                let mut depth = 1;
                let (end, _) = call
                    .char_indices()
                    .find(|&(_, c)| {
                        depth += match c {
                            '(' => 1,
                            ')' => -1,
                            _ => 0,
                        };
                        depth == 0
                    })
                    .unwrap();
                let (path, handlers) = call[..end].split_once(',').unwrap();
                for method in ["get", "post", "put", "patch", "delete"] {
                    let opens = format!("{method}(");
                    let word = |c: char| c.is_alphanumeric() || c == '_';
                    if handlers.match_indices(&opens).any(|(at, _)| !handlers[..at].ends_with(word)) {
                        found.insert((method.to_uppercase(), path.trim().trim_matches('"').to_string()));
                    }
                }
            }
        }
        found
    }

    #[test]
    fn the_route_table_names_every_registered_route() {
        let table: std::collections::BTreeSet<(String, String)> =
            every_route().iter().map(|r| (r.method.to_string(), r.route.to_string())).collect();
        assert_eq!(table.len(), every_route().len(), "no route twice");
        assert!(table.len() > 50);
        assert_eq!(registered(), table);
    }

    // scenario: agent-link/Closed action is refused and listed
    // scenario: agent-link/Activity lists actions and refusals
    #[tokio::test]
    async fn an_agent_request_to_every_route_is_allowed_or_refused_as_listed() {
        // the refused ones first, on a base on which each would change or run something
        let root = base("closed");
        let app = app_on(&root);
        let before = snapshot(&root);
        let rows = every_route().into_iter().chain(other_requests());
        let (closed, open): (Vec<Row>, Vec<Row>) =
            rows.partition(|r| matches!(r.open, Open::Closed(_) | Open::TabOnly));
        for r in &closed {
            let reason = match r.open {
                Open::Closed(reason) => reason,
                _ => TAB_ONLY_REASON,
            };
            let (st, v) = send(&app, r.request(true)).await;
            assert_eq!(st, StatusCode::FORBIDDEN, "{} {}: {v}", r.method, r.uri);
            assert_eq!(v["error"], reason, "{} {}", r.method, r.uri);
            let listed = status_of(&app).await["activity"][0].clone();
            assert_eq!(listed["action"], format!("{} {}", r.method, r.uri.split('?').next().unwrap()));
            assert_eq!((&listed["outcome"], &listed["detail"]), (&json!("refused"), &json!(reason)));
        }
        // HEAD runs the GET handler, so it follows the GET rule (its answer has no body)
        let (st, _) = send(&app, raw_("HEAD", "/api/settings", "", "", true)).await;
        assert_eq!(st, StatusCode::FORBIDDEN);
        assert_eq!(snapshot(&root), before, "a refused request changed or ran something");
        assert_eq!(status_of(&app).await["paused"], false);
        assert!(status_of(&app).await["changes"].as_array().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&root);

        let root = base("open");
        let app = app_on(&root);
        for r in &open {
            let (status, listed_writes) = match r.open {
                Open::Read(status) | Open::Link(status) => (status, false),
                Open::Write(status) => (status, true),
                Open::Closed(_) | Open::TabOnly => unreachable!(),
            };
            let before = status_of(&app).await["activity"].as_array().unwrap().len();
            let (st, v) = send(&app, r.request(true)).await;
            assert_eq!(st.as_u16(), status, "{} {}: {v}", r.method, r.uri);
            let after = status_of(&app).await["activity"].as_array().unwrap().len();
            if listed_writes {
                assert_eq!(after, before + 1, "{} {} is listed", r.method, r.uri);
            } else if matches!(r.open, Open::Read(_)) {
                assert_eq!(after, before, "{} {} is a read", r.method, r.uri);
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: agent-link/Paused agent is refused
    #[tokio::test]
    async fn while_paused_every_agent_request_is_refused_reads_included() {
        let root = base("paused");
        let app = app_on(&root);
        send(&app, post_("/api/link/pause")).await;
        let before = snapshot(&root);
        for r in every_route().into_iter().chain(other_requests()) {
            let (status, reason) = match r.open {
                Open::TabOnly => (StatusCode::FORBIDDEN, TAB_ONLY_REASON),
                _ => (StatusCode::LOCKED, PAUSED_REASON),
            };
            let (st, v) = send(&app, r.request(true)).await;
            assert_eq!(st, status, "{} {}: {v}", r.method, r.uri);
            assert_eq!(v["error"], reason, "{} {}", r.method, r.uri);
            assert_eq!(status_of(&app).await["activity"][0]["outcome"], "refused", "{} {}", r.method, r.uri);
        }
        let (st, _) = send(&app, raw_("HEAD", "/api/papers", "", "", true)).await;
        assert_eq!(st, StatusCode::LOCKED);
        // also a command the server cannot read
        let (st, v) = send(&app, raw_("POST", "/api/link/command", "application/json", "{", true)).await;
        assert_eq!((st, &v["error"]), (StatusCode::LOCKED, &json!(PAUSED_REASON)));
        assert_eq!(snapshot(&root), before);
        // the pause is for agents: the user's own requests go on
        let (st, _) = send(&app, json_("POST", "/api/tags", Some(json!({ "name": "by-user" })), false)).await;
        assert_eq!(st, StatusCode::CREATED);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn without_the_header_no_agent_rule_applies() {
        let root = base("unmarked");
        let app = app_on(&root);
        let refusals = [
            NOT_OPEN_REASON,
            SETTINGS_REASON,
            PDF_FILES_REASON,
            AUTHOR_REMOVAL_REASON,
            BULK_TASKS_REASON,
            FIGURE_BUTTON_REASON,
            VERIFY_REASON,
            MAINTENANCE_REASON,
            INGEST_REASON,
            BATCH_REASON,
            RULING_REASON,
            MARK_DONE_REASON,
            TAG_RENAME_REASON,
            TAG_REMOVAL_REASON,
            AUTHOR_RENAME_REASON,
            COLLECTION_MOVE_REASON,
            COLLECTION_FILTERS_REASON,
            COLLECTION_REMOVAL_REASON,
            TAB_ONLY_REASON,
        ];
        for r in every_route() {
            // the channel never ends, and these two wait for a tab that is not there
            if r.route == "/api/link/events" {
                continue;
            }
            let (st, v) = send(&app, r.request(false)).await;
            assert_ne!(st, StatusCode::LOCKED, "{} {}: {v}", r.method, r.uri);
            let error = v["error"].as_str().unwrap_or_default();
            assert!(!refusals.contains(&error), "{} {}: {error}", r.method, r.uri);
        }
        let s = status_of(&app).await;
        assert!(s["changes"].as_array().unwrap().is_empty());
        assert_eq!(s["agentConnected"], false);
        // the link's own routes list what they refuse, whoever asks
        let own = |a: &Value| ["screen: ", "confirm: "].iter().any(|p| a["action"].as_str().unwrap().starts_with(p));
        assert!(s["activity"].as_array().unwrap().iter().all(own));
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: agent-link/Closed action is refused and listed
    #[test]
    fn a_route_that_is_not_listed_is_closed_to_agents() {
        let methods = [Method::GET, Method::HEAD, Method::POST, Method::PUT, Method::PATCH, Method::DELETE];
        for method in &methods {
            for route in ["/api/later", "/api/link/later", "/api/papers/{folder}/later", "/api/settings-later"] {
                assert_eq!(agent_rule(method, Some(route)), AgentRule::Closed(NOT_OPEN_REASON), "{method} {route}");
            }
            for route in ["/api/settings/later", "/api/keys/{name}/later", "/api/crossref/later"] {
                assert_eq!(agent_rule(method, Some(route)), AgentRule::Closed(SETTINGS_REASON), "{method} {route}");
            }
        }
        for reason in [
            INGEST_REASON,
            BATCH_REASON,
            RULING_REASON,
            MARK_DONE_REASON,
            TAG_RENAME_REASON,
            TAG_REMOVAL_REASON,
            AUTHOR_RENAME_REASON,
            COLLECTION_REMOVAL_REASON,
        ] {
            assert!(reason.contains("Confirm request"), "{reason}");
        }
    }

    #[tokio::test]
    async fn the_gate_covers_a_route_added_later() {
        let link = Arc::new(Link::new());
        let app = Router::new()
            .route("/api/later", get(|| async { "ran" }).post(|| async { "ran" }))
            .layer(from_fn_with_state(link, agent_gate));
        for method in ["GET", "POST"] {
            let (st, v) = send(&app, raw_(method, "/api/later", "", "", true)).await;
            assert_eq!((st, &v["error"]), (StatusCode::FORBIDDEN, &json!(NOT_OPEN_REASON)), "{method}");
            assert_eq!(send(&app, raw_(method, "/api/later", "", "", false)).await.0, StatusCode::OK);
        }
    }

    // scenario: agent-link/Rename is not a small edit
    #[tokio::test]
    async fn an_agent_cannot_rename_or_merge_however_the_request_is_written() {
        const JSON: &str = "application/json";
        let root = base("renames");
        let app = app_on(&root);
        let before = snapshot(&root);
        let (tag, author) = ("/api/tags/pfas", "/api/authors/Author%20A.");
        for (uri, body) in [
            (tag, r#"{"name":"renamed"}"#),
            (tag, r#"{"description":"d","name":"renamed"}"#),
            // the handlers also read their body from an array of the fields
            (tag, r#"["renamed",null]"#),
            ("/api/tags/pf%61s", r#"{"name":"pf%61s"}"#),
            (tag, r#"{"name":""}"#),
            (author, r#"{"name":"New N."}"#),
            (author, r#"{"name":"Other B.","merge":true}"#),
            (author, r#"{"merge":true}"#),
            (author, r#"["New N.",null,null,null,null,false]"#),
            (author, r#"{"name":""}"#),
        ] {
            let (reason, action) = match uri {
                u if u == author => (AUTHOR_RENAME_REASON, "edit author Author A."),
                _ => (TAG_RENAME_REASON, "edit tag pfas"),
            };
            let (st, v) = send(&app, raw_("PUT", uri, JSON, body, true)).await;
            assert_eq!((st, &v["error"]), (StatusCode::FORBIDDEN, &json!(reason)), "{uri} {body}");
            let listed = status_of(&app).await["activity"][0].clone();
            assert_eq!(
                (&listed["action"], &listed["outcome"], &listed["detail"]),
                (&json!(action), &json!("refused"), &json!(reason)),
                "{uri} {body}"
            );
        }
        // what the handlers cannot read changes nothing either
        for (uri, content_type, body, status) in [
            (tag, JSON, r#"{"name":"pfas","name":"renamed"}"#, 422),
            (author, JSON, r#"{"name":"Author A.","name":"New N."}"#, 422),
            (tag, JSON, r#"{"name":"renamed","other":1}"#, 422),
            (tag, "text/plain", r#"{"name":"renamed"}"#, 415),
            (author, JSON, "{", 400),
        ] {
            let (st, _) = send(&app, raw_("PUT", uri, content_type, body, true)).await;
            assert_eq!(st.as_u16(), status, "{uri} {body}");
            assert_eq!(status_of(&app).await["activity"][0]["outcome"], "failed", "{uri} {body}");
        }
        assert_eq!(snapshot(&root), before);
        assert!(status_of(&app).await["changes"].as_array().unwrap().is_empty());

        // the same name, as the handlers read it, is no rename
        let same_tag = json!({ "name": " pfas ", "description": "d" });
        let (st, v) = send(&app, json_("PUT", "/api/tags/pf%61s", Some(same_tag), true)).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        let same_author = json!({ "name": " Author   A. ", "email": "a@example.org" });
        let (st, v) = send(&app, json_("PUT", author, Some(same_author), true)).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert!(v["changed"].as_array().unwrap().is_empty(), "no card rewritten: {v}");

        // without the header the array forms rename, so they were real forms of a rename
        let (st, v) = send(&app, raw_("PUT", tag, JSON, r#"["renamed",null]"#, false)).await;
        assert_eq!((st, v["changed"].as_array().map(Vec::len)), (StatusCode::OK, Some(1)), "{v}");
        let (st, v) = send(&app, raw_("PUT", author, JSON, r#"["New N.",null,null,null,null,false]"#, false)).await;
        assert_eq!((st, v["changed"].as_array().map(Vec::len)), (StatusCode::OK, Some(2)), "{v}");
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: agent-link/Agent edits a collection
    // scenario: agent-link/Edit is checked, listed and announced
    #[tokio::test]
    async fn an_agents_edit_of_a_collection_is_listed_and_told_to_every_tab() {
        let root = base("collections");
        let app = app_on(&root);
        let mut tabs = [open_tab(&app, 1).await, open_tab(&app, 2).await];
        let papers = |folder: &str| json!({ "papers": [folder] });
        let smart = json!({ "name": "Recent", "parent": "one", "filters": { "year": 2099 } });
        for (n, (method, uri, body, action, detail)) in [
            ("POST", "/api/collections", smart, "create collection", "'Recent'"),
            ("PUT", "/api/collections/one", json!({ "name": "Two" }), "rename collection one", "'One' is now 'Two'"),
            (
                "POST",
                "/api/collections/one/papers/add",
                papers("2098_U_q"),
                "add papers to collection one",
                "'Two' (2098_U_q)",
            ),
            (
                "POST",
                "/api/collections/one/papers/remove",
                papers("2099_T_p"),
                "remove papers from collection one",
                "'Two' (2099_T_p)",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let (st, v) = send(&app, json_(method, uri, Some(body), true)).await;
            assert!(st.is_success(), "{uri}: {v}");
            for tab in &mut tabs {
                let state = loop {
                    let state = tab.until("state").await;
                    if state["changes"].as_array().unwrap().len() == n + 1 {
                        break state;
                    }
                };
                let entry = &state["activity"][0];
                assert_eq!(
                    (&entry["action"], &entry["outcome"], &entry["detail"]),
                    (&json!(action), &json!("ok"), &json!(detail))
                );
                let change = &state["changes"][n];
                assert_eq!(
                    (&change["what"], &change["views"]),
                    (&json!(format!("{action}: {detail}")), &json!(["Library"]))
                );
            }
        }
        let (_, list) = send(&app, json_("GET", "/api/collections", None, true)).await;
        let one = &list["collections"][0];
        assert_eq!((&one["name"], &one["papers"]), (&json!("Two"), &json!(["2098_U_q"])));
        assert_eq!(list["collections"][1]["filters"]["year"], 2099);

        // what the user's edit is refused for, with the same reason
        let before = snapshot(&root);
        for (method, uri, body) in [
            ("POST", "/api/collections", json!({ "name": " " })),
            ("PUT", "/api/collections/nope", json!({ "name": "x" })),
            ("POST", "/api/collections/one/papers/add", papers("nope")),
            ("POST", "/api/collections/one/papers/remove", papers("2099_T_p")),
        ] {
            let (st, v) = send(&app, json_(method, uri, Some(body.clone()), true)).await;
            assert!(st.is_client_error(), "{uri}: {v}");
            assert_eq!(status_of(&app).await["activity"][0]["detail"], v["error"], "{uri}");
            assert_eq!(send(&app, json_(method, uri, Some(body), false)).await, (st, v), "{uri}");
        }
        assert_eq!(snapshot(&root), before);
        assert_eq!(status_of(&app).await["changes"].as_array().unwrap().len(), 4);
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: agent-link/Closed action is refused and listed
    // scenario: agent-link/Hidden characters cannot mislead
    #[tokio::test]
    async fn an_agent_cannot_move_a_collection_change_its_filters_or_hide_characters_in_it() {
        let root = base("collections-closed");
        let app = app_on(&root);
        let (_, smart) = send(
            &app,
            json_("POST", "/api/collections", Some(json!({ "name": "S", "filters": { "year": 2099 } })), false),
        )
        .await;
        let smart = format!("/api/collections/{}", smart["id"].as_str().unwrap());
        let (one, new) = ("/api/collections/one", "/api/collections");
        let before = snapshot(&root);
        for (method, uri, body, why) in [
            ("PUT", one, json!({ "move": { "position": 1 } }), COLLECTION_MOVE_REASON),
            // the handler also reads its body from an array of the fields
            ("PUT", one, json!(["x", { "parent": null }, null]), COLLECTION_MOVE_REASON),
            ("PUT", smart.as_str(), json!({ "name": "T", "filters": { "year": 2098 } }), COLLECTION_FILTERS_REASON),
            ("PUT", one, json!({ "name": "a\u{202e}b" }), "\"name\" holds U+202E"),
            ("POST", new, json!({ "name": "a\nb" }), "\"name\" holds U+000A"),
            ("POST", new, json!({ "name": "x", "filters": { "text": "a\u{200b}b" } }), "\"text\" holds U+200B"),
        ] {
            let (st, v) = send(&app, json_(method, uri, Some(body.clone()), true)).await;
            assert_eq!(st, StatusCode::FORBIDDEN, "{body}: {v}");
            assert!(v["error"].as_str().unwrap().starts_with(why), "{body}: {v}");
            let listed = status_of(&app).await["activity"][0].clone();
            assert_eq!((&listed["outcome"], &listed["detail"]), (&json!("refused"), &v["error"]), "{body}");
        }
        assert_eq!(snapshot(&root), before);
        assert!(status_of(&app).await["changes"].as_array().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: agent-link/Edit is checked, listed and announced
    #[tokio::test]
    async fn an_agents_write_is_listed_and_told_to_the_tabs_which_may_be_none() {
        let root = base("writes");
        let app = app_on(&root);
        // no tab: the write works all the same
        let add = || json_("POST", "/api/tags", Some(json!({ "name": "from-agent" })), true);
        assert_eq!(send(&app, add()).await.0, StatusCode::CREATED);
        assert!(std::fs::read_to_string(root.join("tags.toml")).unwrap().contains("from-agent"));
        let s = status_of(&app).await;
        let entry = &s["activity"][0];
        assert_eq!(
            (&entry["action"], &entry["outcome"], &entry["detail"]),
            (&json!("add tag"), &json!("ok"), &json!("from-agent"))
        );
        let first = s["changes"][0].clone();
        assert_eq!(
            first,
            json!({ "at": first["at"], "what": "add tag: from-agent", "views": ["Tags"], "paper": null, "viewers": false })
        );
        assert_eq!(s["changesDroppedAt"], 0);

        // each write: what it lists, and what it tells the tabs
        let mut tabs = [open_tab(&app, 1).await, open_tab(&app, 2).await];
        let accept = json!({ "proposals": [{ "name": "Author A.", "field": "affiliation", "proposed": "X", "source": "manual" }] });
        /// Method, URI, body; the listed action and detail; the views and paper the tabs are told.
        type Told = (&'static str, &'static str, Option<Value>, &'static str, &'static str, Value, Value);
        let writes: [Told; 7] = [
            (
                "PUT",
                "/api/papers/2099_T_p/meta",
                Some(json!({ "title": "Saved" })),
                "save card 2099_T_p",
                "changed title",
                json!(["Library", "Tags", "Authors"]),
                json!("2099_T_p"),
            ),
            (
                "PUT",
                "/api/authors/Author%20A.",
                Some(json!({ "email": "a@example.org" })),
                "edit author Author A.",
                "",
                json!(["Authors"]),
                Value::Null,
            ),
            (
                "POST",
                "/api/authors/accept",
                Some(accept),
                "accept author proposals",
                "affiliation of Author A.",
                json!(["Authors"]),
                Value::Null,
            ),
            (
                "POST",
                "/api/authors/fetch",
                Some(json!({ "author": "Author A." })),
                "author fetch",
                "Author A., nothing written",
                json!([]),
                Value::Null,
            ),
            (
                "PUT",
                "/api/tags/pfas",
                Some(json!({ "description": "d" })),
                "edit tag pfas",
                "",
                json!(["Tags"]),
                Value::Null,
            ),
            (
                "POST",
                "/api/issues/decided/task",
                None,
                "make task for issue decided",
                "t1: exists",
                json!(["Issues", "Tasks"]),
                Value::Null,
            ),
            (
                "PUT",
                "/api/tasks/selection",
                Some(json!({ "tasks": ["t1"] })),
                "save task selection",
                "t1",
                json!(["Tasks"]),
                Value::Null,
            ),
        ];
        let mut last = first["at"].as_u64().unwrap();
        for (n, (method, uri, body, action, detail, views, paper)) in writes.into_iter().enumerate() {
            let (st, v) = send(&app, json_(method, uri, body, true)).await;
            assert_eq!(st, StatusCode::OK, "{uri}: {v}");
            for tab in &mut tabs {
                // the state that lists the write is the one that tells of the change
                let state = loop {
                    let state = tab.until("state").await;
                    if state["changes"].as_array().unwrap().len() == n + 2 {
                        break state;
                    }
                };
                let entry = &state["activity"][0];
                assert_eq!(
                    (&entry["action"], &entry["outcome"], &entry["detail"]),
                    (&json!(action), &json!("ok"), &json!(detail))
                );
                let change = &state["changes"][n + 1];
                let what = if detail.is_empty() { action.to_string() } else { format!("{action}: {detail}") };
                assert_eq!(
                    *change,
                    json!({ "at": change["at"], "what": what, "views": views, "paper": paper, "viewers": false })
                );
                assert!(change["at"].as_u64().unwrap() > last);
            }
            last = status_of(&app).await["changes"][n + 1]["at"].as_u64().unwrap();
        }

        // a failed write is listed with its reason, tells of no change, and is answered as ever
        for (method, uri, body, action, reason) in [
            ("POST", "/api/tags", json!({ "name": "from-agent" }), "add tag", "exists already"),
            ("PUT", "/api/papers/2099_T_p/meta", json!({ "year": "x" }), "save card 2099_T_p", "not valid; year: "),
            (
                "POST",
                "/api/papers/2099_T_p/open",
                json!({ "viewer": "nope" }),
                "open PDF 2099_T_p",
                "no viewer named nope",
            ),
            ("PUT", "/api/authors/Nobody%20N.", json!({}), "edit author Nobody N.", "no such author"),
            ("POST", "/api/issues/nope/task", json!({}), "make task for issue nope", "no such issue"),
            // the extractor's own answer is not JSON
            ("PUT", "/api/tasks/selection", json!({ "task": [] }), "save task selection", "missing field `tasks`"),
        ] {
            let (st, v) = send(&app, json_(method, uri, Some(body.clone()), true)).await;
            assert!(st.is_client_error(), "{uri}: {st}");
            assert_eq!(send(&app, json_(method, uri, Some(body), false)).await, (st, v), "{uri}");
            let s = status_of(&app).await;
            let entry = &s["activity"][0];
            assert_eq!((&entry["action"], &entry["outcome"]), (&json!(action), &json!("failed")), "{uri}");
            assert!(entry["detail"].as_str().unwrap().contains(reason), "{uri}: {entry}");
            assert_eq!(s["changes"].as_array().unwrap().len(), 8);
        }

        // the user's own writes are neither listed nor told
        let listed = status_of(&app).await["activity"].clone();
        let by_user = json_("POST", "/api/tags", Some(json!({ "name": "by-user" })), false);
        assert_eq!(send(&app, by_user).await.0, StatusCode::CREATED);
        let s = status_of(&app).await;
        assert_eq!(s["activity"], listed);
        assert_eq!(s["changes"].as_array().unwrap().len(), 8);
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: agent-link/PDF opens only in a viewer the user set
    #[tokio::test]
    async fn an_agent_opens_a_pdf_with_a_configured_viewer_and_the_tabs_learn_the_default() {
        let root = base("open-pdf");
        let dir = root.join("papers/2099_T_p/not_to_use");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("2099_T_p.pdf"), b"%PDF-1.7").unwrap();
        // a viewer that does nothing
        let viewer = if cfg!(windows) {
            let stub = root.join("viewer.cmd");
            std::fs::write(&stub, "@exit /b 0\r\n").unwrap();
            stub
        } else {
            PathBuf::from("/usr/bin/true") // macOS has no /bin/true
        };
        let settings = crate::settings::Settings {
            viewers: vec![crate::settings::Viewer { name: "Stub".into(), exe: viewer.display().to_string() }],
            ..Default::default()
        };
        crate::settings::save(&root, crate::TEST_MACHINE, &settings).unwrap();
        let app = app_on(&root);
        // only a configured viewer's name is taken: no path, and no other field
        let by_path = json!({ "viewer": viewer.display().to_string(), "exe": viewer.display().to_string() });
        let (st, _) = send(&app, json_("POST", "/api/papers/2099_T_p/open", Some(by_path), true)).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let (st, v) =
            send(&app, json_("POST", "/api/papers/2099_T_p/open", Some(json!({ "viewer": "Stub" })), true)).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        // the viewer start is recorded, never run
        let log = std::fs::read_to_string(crate::figures::test_launch_log()).unwrap_or_default();
        assert!(log.lines().any(|l| l.starts_with(&format!("{}\t", viewer.display()))), "{log}");
        let s = status_of(&app).await;
        assert_eq!(s["activity"][0]["detail"], "with Stub");
        let change = &s["changes"][0];
        assert_eq!(
            *change,
            json!({ "at": change["at"], "what": "open PDF 2099_T_p: with Stub", "views": [], "paper": null, "viewers": true })
        );
        // the settings hold the viewer used last, and nothing else changed
        let after = crate::settings::load(&root, crate::TEST_MACHINE).unwrap();
        assert_eq!(after, crate::settings::Settings { last_viewer: Some("Stub".into()), ..settings });
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn a_write_is_listed_and_told_when_the_agent_stops_waiting() {
        let root = base("abandoned");
        // a rebuild that says it has started, then waits for the test
        crate::cardmeta::stub_build(&root, waiting_build);
        let app = app_on(&root);
        let request = waiting(&app, json_("POST", "/api/tags", Some(json!({ "name": "left-alone" })), true));
        let until = |what: &'static str, done: Box<dyn Fn() -> bool + Send>| {
            tokio::task::spawn_blocking(move || {
                let deadline = Instant::now() + Duration::from_secs(20);
                while !done() {
                    assert!(Instant::now() < deadline, "{what}");
                    std::thread::sleep(Duration::from_millis(20));
                }
            })
        };
        let started = root.join("tools/base/started");
        until("the rebuild did not start", Box::new(move || started.exists())).await.unwrap();
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());
        assert!(status_of(&app).await["activity"].as_array().unwrap().is_empty());
        std::fs::write(root.join("tools/base/go"), "x").unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        while status_of(&app).await["changes"].as_array().unwrap().is_empty() {
            assert!(Instant::now() < deadline, "not told");
            tokio::task::spawn_blocking(|| std::thread::sleep(Duration::from_millis(20))).await.unwrap();
        }
        let s = status_of(&app).await;
        assert_eq!(s["activity"][0]["action"], "add tag");
        assert_eq!(s["activity"][0]["outcome"], "ok");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_state_keeps_the_latest_changes_and_says_what_it_dropped() {
        let link = Link::new();
        for n in 0..CHANGES_MAX + 3 {
            link.wrote(&ADD_TAG, "add tag".into(), n.to_string(), None);
        }
        let status = link.status();
        assert_eq!(status.changes.len(), CHANGES_MAX);
        assert_eq!(status.changes[0].what, "add tag: 3");
        assert!(status.changes.windows(2).all(|w| w[0].at < w[1].at));
        assert!(status.changes_dropped_at > 0 && status.changes_dropped_at < status.changes[0].at);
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

    // scenario: agent-link/Activity lists actions and refusals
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

    // scenario: agent-link/Agent in use is shown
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

    // scenario: agent-link/Agent in use is shown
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
            (Method::POST, "/api/link/confirm"),
            (Method::GET, "/api/link/confirm/x"),
            (Method::POST, "/api/link/confirm/x/accept"),
            (Method::POST, "/api/link/confirm/x/reject"),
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
