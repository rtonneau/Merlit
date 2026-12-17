//! Tests of `merlit mcp`, the Dashboard link's MCP bridge (formerly tests/test_dashboard_mcp.py).
//!
//! The bridge runs as a subprocess (`CARGO_BIN_EXE_merlit mcp`) driven over stdio, against a fake
//! Dashboard server (a `TcpListener` on a free loopback port). The smoke test against a real Dashboard
//! server is `mcp_smoke.rs` (it runs `merlit dashboard`). No test reaches the
//! user's Dashboard on port 7878, the network, a viewer, a Batch or an Ingest run.
//!
//! Mapping (test_dashboard_mcp.py → here; same names without `test_`):
//! - initialize_negotiates_the_protocol_and_answers_ping, the_tool_list_is_the_agreed_one_and_says_what_needs_a_click,
//!   one_bad_line_or_failure_never_ends_the_bridge, a_bug_while_handling_a_line_does_not_end_the_loop (in process,
//!   `Server::run_with`), every_tool_calls_its_route_with_the_agent_header_and_nothing_forbidden,
//!   request_bodies_are_those_the_server_routes_take, reads_are_shaped_and_filtered,
//!   issues_of_a_paper_are_found_whether_they_name_its_folder_or_its_key,
//!   an_unknown_paper_or_broken_card_is_refused_before_any_paper_route: one-for-one.
//! - loopback_urls_are_accepted, other_urls_are_refused (parametrised): one test each, looping over the cases;
//!   ipv6_loopback_is_refused_because_the_server_listens_on_127_0_0_1_only,
//!   the_default_url_is_the_local_dashboard_and_is_not_called_here: one-for-one (in process, `parse_url`).
//!   New: urls_are_parsed_as_dashboard_mcp_py_parsed_them (golden answers of the Python, tests/mcp_urls.json).
//! - a_bad_url_is_reported_by_every_tool_and_nothing_is_called, localhost_is_connected_as_127_0_0_1_with_the_host_the_guard_wants,
//!   path_parameters_are_encoded_and_traversal_is_refused, with_the_server_down_every_tool_says_how_to_start_it,
//!   refusals_pass_the_servers_reason_through, a_redirect_is_reported_and_not_followed,
//!   no_proxy_from_the_environment_is_used, invalid_arguments_are_refused_before_any_request,
//!   answers_are_bounded_with_an_explicit_notice, a_whole_text_is_read_in_slices,
//!   server_error_texts_are_bounded_with_a_note, utf8_both_ways_whatever_the_code_page,
//!   a_confirm_request_returns_at_once_and_its_outcome_can_be_waited_for, a_wait_ends_at_its_bound,
//!   timeouts_fit_the_server_and_the_hub: one-for-one.
//! - a_slow_answer_says_the_action_may_have_run, an_answer_over_the_byte_limit_is_not_read: in process (`Client`;
//!   the byte limit is the client's `body_max` field where the Python monkeypatched BODY_MAX).
//! - render_keeps_small_answers_whole_and_cuts_big_ones: the unit test of the same name in `src/mcp/render.rs`.
//! - smoke_against_a_real_dashboard_server: `mcp_smoke.rs`.
//! - following_next_offset_through_a_list_gives_every_row_once (5 parametrised cases): one test looping over them.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use merlit_cli::mcp::http::{parse_url, Client};
use merlit_cli::mcp::render::char_len;
use merlit_cli::mcp::tools::{AT_ONCE, CLICK, DATA_NOTE, READ, SCREEN};
use merlit_cli::mcp::{self, Bridge, Fail, Server};
use merlit_cli::pyjson::Value as V;

const FOLDER: &str = "2099_Testauthor_synthetic_paper";
const KEY: &str = "Testauthor_2099";
const USER_PORT: u16 = 7878; // the user's Dashboard: never called

fn j(text: &str) -> V {
    V::parse(text).unwrap_or_else(|e| panic!("bad test JSON {text}: {e}"))
}

fn js(v: serde_json::Value) -> V {
    j(&v.to_string())
}

fn free_port() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    assert_ne!(port, USER_PORT);
    port
}

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

// ------------------------------------------------------------------ fake Dashboard server
#[derive(Clone, Debug)]
struct Req {
    method: String,
    raw: String,
    path: String,
    query: Vec<(String, String)>,
    headers: HashMap<String, String>,
    json: Option<V>,
}

impl Req {
    fn query(&self, k: &str) -> Vec<String> {
        self.query.iter().filter(|(q, _)| q == k).map(|(_, v)| v.clone()).collect()
    }
}

enum Body {
    Json(V),
    Text(String),
}

struct Resp {
    status: u16,
    body: Body,
    headers: Vec<(String, String)>,
}

type Handler = Arc<dyn Fn(&Req) -> Resp + Send + Sync>;
/// (method, path) to handler.
type Routes = HashMap<(String, String), Handler>;
/// (method, path prefix) and handler, tried in order.
type Prefixes = Vec<((String, String), Handler)>;

fn constant(status: u16, value: V) -> Handler {
    let value = Arc::new(value);
    Arc::new(move |_| Resp { status, body: Body::Json((*value).clone()), headers: Vec::new() })
}

fn text_answer(status: u16, text: String) -> Handler {
    Arc::new(move |_| Resp { status, body: Body::Text(text.clone()), headers: Vec::new() })
}

fn unquote_plus(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
                i += 2;
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8(out).unwrap()
}

/// An HTTP server on a free loopback port that records every request and answers from `routes`
/// (method, path without query) or `prefixes` (method, path prefix).
struct Fake {
    port: u16,
    url: String,
    routes: Arc<Mutex<Routes>>,
    prefixes: Arc<Mutex<Prefixes>>,
    requests: Arc<Mutex<Vec<Req>>>,
}

impl Fake {
    fn new(routes: Vec<(&str, String, Handler)>, prefixes: Vec<(&str, &str, Handler)>) -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert_ne!(port, USER_PORT);
        let fake = Fake {
            port,
            url: format!("http://127.0.0.1:{port}"),
            routes: Arc::new(Mutex::new(routes.into_iter().map(|(m, p, h)| ((m.to_string(), p), h)).collect())),
            prefixes: Arc::new(Mutex::new(
                prefixes.into_iter().map(|(m, p, h)| ((m.to_string(), p.to_string()), h)).collect(),
            )),
            requests: Arc::new(Mutex::new(Vec::new())),
        };
        let (routes, prefixes, requests) = (fake.routes.clone(), fake.prefixes.clone(), fake.requests.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (routes, prefixes, requests) = (routes.clone(), prefixes.clone(), requests.clone());
                std::thread::spawn(move || serve_one(stream, &routes, &prefixes, &requests));
            }
        });
        fake
    }

    fn set(&self, method: &str, path: &str, h: Handler) {
        self.routes.lock().unwrap().insert((method.into(), path.into()), h);
    }

    fn requests(&self) -> Vec<Req> {
        self.requests.lock().unwrap().clone()
    }

    fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }

    fn last(&self) -> Req {
        self.requests.lock().unwrap().last().cloned().expect("a request")
    }
}

fn serve_one(stream: TcpStream, routes: &Mutex<Routes>, prefixes: &Mutex<Prefixes>, requests: &Mutex<Vec<Req>>) {
    let mut r = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    if r.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    let mut words = line.split_whitespace();
    let method = words.next().unwrap_or("").to_string();
    let raw = words.next().unwrap_or("").to_string();
    let mut headers = HashMap::new();
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.insert(k.trim().to_lowercase(), v.trim().to_string());
        }
    }
    let n: usize = headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut body = vec![0; n];
    let _ = r.read_exact(&mut body);
    let (path, q) = raw.split_once('?').map_or((raw.clone(), String::new()), |(p, q)| (p.to_string(), q.to_string()));
    let query = q
        .split('&')
        .filter(|s| !s.is_empty())
        .map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            (unquote_plus(k), unquote_plus(v))
        })
        .collect();
    let json = (!body.is_empty()).then(|| V::parse(&String::from_utf8_lossy(&body)).unwrap());
    let req = Req { method: method.clone(), raw, path: path.clone(), query, headers, json };
    requests.lock().unwrap().push(req.clone());
    let handler = routes.lock().unwrap().get(&(method.clone(), path.clone())).cloned().or_else(|| {
        prefixes
            .lock()
            .unwrap()
            .iter()
            .find(|((m, p), _)| *m == method && path.starts_with(p.as_str()))
            .map(|(_, h)| h.clone())
    });
    let resp = match handler {
        Some(h) => h(&req),
        None => Resp {
            status: 404,
            body: Body::Json(js(serde_json::json!({"error": format!("fake: no route {method} {path}")}))),
            headers: Vec::new(),
        },
    };
    let (data, kind) = match resp.body {
        Body::Json(v) => (v.dumps().into_bytes(), "application/json"),
        Body::Text(t) => (t.into_bytes(), "text/plain"),
    };
    let mut head = format!("HTTP/1.1 {} X\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n", resp.status, data.len());
    for (k, v) in resp.headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("Connection: close\r\n\r\n");
    let mut stream = stream;
    let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&data)); // the client may stop reading
                                                                                      // A graceful close: end the response, then wait for the client's end. Windows resets a socket
                                                                                      // closed with unread input, and the client could see the reset before the whole response.
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
    let _ = std::io::copy(&mut r, &mut std::io::sink());
}

fn paper_row() -> V {
    js(serde_json::json!({"folder": FOLDER, "key": KEY, "title": "A synthetic paper", "year": 2099, "tags": ["flash"],
                          "authors": ["Testauthor A."], "added": "2026-11-23"}))
}

fn p() -> String {
    format!("/api/papers/{FOLDER}")
}

/// Plausible answers for every route the tools use.
fn standard_routes() -> Vec<(&'static str, String, Handler)> {
    let confirm: Handler = Arc::new(|req: &Req| {
        let action = req.json.as_ref().and_then(|b| b.get("action")).cloned().unwrap_or(V::Null);
        let mut v = js(
            serde_json::json!({"id": "c1", "summary": "do it", "tab": "t1", "state": "pending", "reason": "",
                                           "result": null, "createdAt": 1, "expiresAt": 2, "endedAt": 0, "preview": {"x": 1}}),
        );
        v.set("action", action);
        Resp { status: 200, body: Body::Json(v), headers: Vec::new() }
    });
    let selection: Handler = Arc::new(|req: &Req| {
        let tasks = req.json.as_ref().and_then(|b| b.get("tasks")).cloned().unwrap_or(V::Null);
        Resp { status: 200, body: Body::Json(V::obj([("selection", tasks)])), headers: Vec::new() }
    });
    let activity: Vec<serde_json::Value> = (0..30).map(|i| serde_json::json!({"action": format!("a{i}")})).collect();
    let pp = p();
    let mut papers = V::obj([("papers", V::Arr(vec![paper_row()])), ("errors", V::Arr(vec![]))]);
    papers.set("errors", V::Arr(vec![]));
    let mut card =
        js(serde_json::json!({"card": "card body", "lite_file": format!("{FOLDER}.lite.md"), "pages": [1, 2],
                                          "si_file": null, "si_pages": [], "references": "refs", "citations": {}}));
    card.set("paper", paper_row());
    vec![
        ("GET", "/api/papers".into(), constant(200, papers)),
        (
            "GET",
            "/api/link/status".into(),
            constant(
                200,
                js(serde_json::json!({"paused": false, "agentConnected": true, "agentRecentMs": 1,
                                      "tabs": [{"id": "t1", "focused_at": 1}], "freeChannels": 3, "target": "t1",
                                      "activity": activity, "changes": [], "changesDroppedAt": 0, "confirm": null})),
            ),
        ),
        (
            "GET",
            "/api/link/screen".into(),
            constant(200, js(serde_json::json!({"tab": "t1", "screen": {"view": "Library"}}))),
        ),
        (
            "POST",
            "/api/link/command".into(),
            constant(200, js(serde_json::json!({"tab": "t1", "result": {"screen": {"view": "Library"}}}))),
        ),
        (
            "GET",
            "/api/search".into(),
            constant(
                200,
                js(serde_json::json!({"query": "q", "total": 1, "indexedFiles": 1, "hits": [
                    {"file": "f", "paper": FOLDER, "kind": "text", "page": 1, "offset": 5, "before": "b", "matched": "m", "after": "a"}]})),
            ),
        ),
        ("GET", pp.clone(), constant(200, card)),
        (
            "GET",
            format!("{pp}/meta"),
            constant(
                200,
                js(serde_json::json!({"folder": FOLDER, "key": KEY, "fields": {"title": "T"}, "tags": ["flash"]})),
            ),
        ),
        (
            "GET",
            format!("{pp}/page"),
            constant(200, js(serde_json::json!({"page": 1, "si": false, "text": "page text"}))),
        ),
        (
            "GET",
            format!("{pp}/text"),
            constant(
                200,
                js(serde_json::json!({"si": false, "file": format!("{FOLDER}.lite.md"), "text": "whole text"})),
            ),
        ),
        (
            "GET",
            "/api/issues".into(),
            constant(
                200,
                js(serde_json::json!({"issues": [{"id": "i1", "status": "open", "paper": FOLDER, "severity": "error",
                                                  "title": "t", "body": "long body", "raised_by": null, "task": null}], "errors": []})),
            ),
        ),
        (
            "GET",
            "/api/issues/i1".into(),
            constant(200, js(serde_json::json!({"issue": {"id": "i1"}, "context": {"passage": "p"}}))),
        ),
        (
            "GET",
            "/api/tasks".into(),
            constant(200, js(serde_json::json!({"tasks": [], "errors": [], "selection": []}))),
        ),
        ("GET", "/api/tasks/log".into(), constant(200, js(serde_json::json!({"log": null})))),
        (
            "GET",
            "/api/tags".into(),
            constant(200, js(serde_json::json!({"tags": [{"name": "flash", "description": "", "cards": []}]}))),
        ),
        (
            "GET",
            "/api/authors".into(),
            constant(
                200,
                j(
                    r#"{"authors": [{"name": "Testauthor A.", "full_name": "Ann Testauthor"}, {"name": "Example B.", "full_name": null}]}"#,
                ),
            ),
        ),
        (
            "GET",
            "/api/collections".into(),
            constant(
                200,
                js(serde_json::json!({"all": [FOLDER], "recent": [], "uncollected": [], "collections": [
                    {"id": "c1", "name": "One", "parent": null, "kind": "picked", "filters": null, "own": [FOLDER], "papers": [FOLDER], "tag_missing": false}]})),
            ),
        ),
        ("POST", "/api/collections".into(), constant(201, j(r#"{"id": "c2"}"#))),
        ("PUT", "/api/collections/c1".into(), constant(200, j(r#"{"id": "c1"}"#))),
        ("POST", "/api/collections/c1/papers/add".into(), constant(200, j(r#"{"id": "c1"}"#))),
        ("POST", "/api/collections/c1/papers/remove".into(), constant(200, j(r#"{"id": "c1"}"#))),
        (
            "GET",
            "/api/viewers".into(),
            constant(200, js(serde_json::json!({"viewers": [{"id": "pdfcraft"}], "last": "pdfcraft"}))),
        ),
        (
            "GET",
            "/api/ingest/scan".into(),
            constant(200, js(serde_json::json!({"papers": [], "supplements": [], "budget": 3}))),
        ),
        ("GET", "/api/ingest/status".into(), constant(200, js(serde_json::json!({"run": null})))),
        (
            "PUT",
            format!("{pp}/meta"),
            constant(200, js(serde_json::json!({"meta": {}, "changed": ["title"], "key_warning": null}))),
        ),
        (
            "POST",
            "/api/authors/fetch".into(),
            constant(200, js(serde_json::json!({"proposals": [], "conflicts": [], "errors": []}))),
        ),
        (
            "POST",
            "/api/authors/accept".into(),
            constant(200, js(serde_json::json!({"authors": [], "author": null, "changed": []}))),
        ),
        ("POST", "/api/tags".into(), constant(201, js(serde_json::json!({"tags": [], "changed": ["new-tag"]})))),
        ("PUT", "/api/tags/flash".into(), constant(200, js(serde_json::json!({"tags": [], "changed": []})))),
        ("POST", "/api/issues/i1/task".into(), constant(200, js(serde_json::json!({"results": []})))),
        ("PUT", "/api/tasks/selection".into(), selection),
        (
            "POST",
            format!("{pp}/open"),
            constant(200, js(serde_json::json!({"opened": "x.pdf", "viewer": "pdfcraft", "label": "PdfCraft"}))),
        ),
        ("POST", "/api/link/confirm".into(), confirm),
        (
            "GET",
            "/api/link/confirm/c1".into(),
            constant(
                200,
                j(
                    r#"{"id": "c1", "action": "ingest", "summary": "s", "state": "done", "reason": "", "result": {"commit": "abc"},
                     "createdAt": 1, "expiresAt": 2, "endedAt": 3, "preview": {"files": []}}"#,
                ),
            ),
        ),
    ]
}

fn fake() -> Fake {
    Fake::new(
        standard_routes(),
        vec![(
            "PUT",
            "/api/authors/",
            constant(200, js(serde_json::json!({"authors": [], "author": {}, "changed": []}))),
        )],
    )
}

// ------------------------------------------------------------------ the bridge over stdio
struct Proc {
    child: Child,
    stdin: Option<ChildStdin>,
    rx: Receiver<V>,
    bad: Arc<Mutex<Vec<Vec<u8>>>>,
    next: i128,
    pending: HashMap<String, V>,
}

impl Proc {
    fn start(url: Option<&std::ffi::OsStr>, extra_env: &[(&str, &str)]) -> Proc {
        Proc::start_in(url, extra_env, None)
    }

    /// `merlit [--root <root>] mcp`.
    fn start_in(url: Option<&std::ffi::OsStr>, extra_env: &[(&str, &str)], root: Option<&std::path::Path>) -> Proc {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_merlit"));
        if let Some(root) = root {
            cmd.arg("--root").arg(root);
        }
        cmd.arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        cmd.current_dir(std::env::temp_dir());
        // never the user's real Data root from the shell
        cmd.env_remove("MERLIT_DATA");
        for k in
            ["HTTP_PROXY", "http_proxy", "HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy", "NO_PROXY", "no_proxy"]
        {
            cmd.env_remove(k);
        }
        match url {
            Some(u) => cmd.env(mcp::URL_ENV, u),
            None => cmd.env_remove(mcp::URL_ENV),
        };
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        let mut child = cmd.spawn().unwrap();
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = channel();
        let bad = Arc::new(Mutex::new(Vec::new()));
        let bad2 = bad.clone();
        std::thread::spawn(move || {
            let mut r = BufReader::new(stdout);
            loop {
                let mut raw = Vec::new();
                if r.read_until(b'\n', &mut raw).unwrap_or(0) == 0 {
                    return;
                }
                match std::str::from_utf8(&raw).ok().and_then(|s| V::parse(s).ok()) {
                    Some(msg) if msg.get("jsonrpc").and_then(V::as_str) == Some("2.0") => {
                        let _ = tx.send(msg);
                    }
                    _ => bad2.lock().unwrap().push(raw),
                }
            }
        });
        Proc { child, stdin, rx, bad, next: 0, pending: HashMap::new() }
    }

    fn started(url: &str) -> Proc {
        let mut b = Proc::start(Some(url.as_ref()), &[]);
        b.init("2025-06-18");
        b
    }

    fn write(&mut self, data: &[u8]) {
        let stdin = self.stdin.as_mut().unwrap();
        stdin.write_all(data).unwrap();
        stdin.flush().unwrap();
    }

    fn send(&mut self, method: &str, params: Option<V>, rid: bool) -> V {
        let mut msg = V::obj([("jsonrpc", V::str("2.0")), ("method", V::str(method))]);
        let mut id = V::Null;
        if rid {
            self.next += 1;
            id = V::Int(self.next);
            msg.set("id", id.clone());
        }
        if let Some(p) = params {
            msg.set("params", p);
        }
        let line = format!("{}\n", msg.dumps());
        self.write(line.as_bytes());
        id
    }

    fn next_line(&self, timeout: Duration) -> V {
        self.rx.recv_timeout(timeout).expect("a line from the bridge")
    }

    fn wait(&mut self, rid: &V, timeout: Duration) -> V {
        let end = Instant::now() + timeout;
        let key = rid.dumps();
        while !self.pending.contains_key(&key) {
            let left = end.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "no answer to request {key}");
            if let Ok(msg) = self.rx.recv_timeout(left) {
                self.pending.insert(msg.get("id").cloned().unwrap_or(V::Null).dumps(), msg);
            }
        }
        self.pending.remove(&key).unwrap()
    }

    fn rpc(&mut self, method: &str, params: Option<V>) -> V {
        let id = self.send(method, params, true);
        self.wait(&id, Duration::from_secs(30))
    }

    fn init(&mut self, version: &str) -> V {
        let r = self.rpc(
            "initialize",
            Some(js(serde_json::json!({"protocolVersion": version, "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}))),
        );
        self.send("notifications/initialized", None, false);
        r.get("result").cloned().expect("an initialize result")
    }

    fn call_timeout(&mut self, tool: &str, args: V, timeout: Duration) -> V {
        let id = self.send("tools/call", Some(V::obj([("name", V::str(tool)), ("arguments", args)])), true);
        let r = self.wait(&id, timeout);
        r.get("result").cloned().unwrap_or_else(|| panic!("no result: {}", r.dumps()))
    }

    fn call(&mut self, tool: &str, args: V) -> V {
        self.call_timeout(tool, args, Duration::from_secs(30))
    }

    fn alive(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        drop(self.stdin.take());
        let end = Instant::now() + Duration::from_secs(10);
        while self.child.try_wait().ok().flatten().is_none() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let bad = self.bad.lock().unwrap();
        if !std::thread::panicking() {
            assert!(bad.is_empty(), "stdout held non-protocol output: {bad:?}");
        }
    }
}

fn text(result: &V) -> String {
    result
        .get("content")
        .and_then(V::as_arr)
        .unwrap()
        .iter()
        .map(|c| c.get("text").and_then(V::as_str).unwrap().to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

fn texts(result: &V) -> Vec<String> {
    result
        .get("content")
        .and_then(V::as_arr)
        .unwrap()
        .iter()
        .map(|c| c.get("text").and_then(V::as_str).unwrap().to_string())
        .collect()
}

fn is_error(result: &V) -> bool {
    matches!(result.get("isError"), Some(V::Bool(true)))
}

fn body(result: &V) -> V {
    assert!(!is_error(result), "{}", text(result));
    V::parse(&texts(result)[0]).unwrap()
}

fn total_len(result: &V) -> usize {
    texts(result).iter().map(|t| char_len(t)).sum()
}

fn empty() -> V {
    V::Obj(Vec::new())
}

/// Valid arguments for every tool, and the request it must end with.
fn samples() -> Vec<(&'static str, V, &'static str, String)> {
    let pp = p();
    vec![
        ("link_status", empty(), "GET", "/api/link/status".into()),
        ("screen_read", empty(), "GET", "/api/link/screen".into()),
        ("screen_view", j(r#"{"view": "Semantic"}"#), "POST", "/api/link/command".into()),
        ("screen_filter", j(r#"{"tag": "flash"}"#), "POST", "/api/link/command".into()),
        ("screen_search", j(r#"{"text": "radiolysis"}"#), "POST", "/api/link/command".into()),
        ("screen_open_collection", j(r#"{"collection": "c1"}"#), "POST", "/api/link/command".into()),
        (
            "screen_open_paper",
            js(serde_json::json!({"paper": KEY, "page": 2, "tab": "text", "part": "main"})),
            "POST",
            "/api/link/command".into(),
        ),
        ("screen_open_issue", j(r#"{"issue": "i1"}"#), "POST", "/api/link/command".into()),
        ("screen_refresh", empty(), "POST", "/api/link/command".into()),
        ("search", j(r#"{"query": "flash"}"#), "GET", "/api/search".into()),
        ("list_papers", j(r#"{"tag": "flash"}"#), "GET", "/api/papers".into()),
        ("list_collections", empty(), "GET", "/api/collections".into()),
        ("read_card", js(serde_json::json!({"paper": KEY, "fields": true})), "GET", format!("{pp}/meta")),
        ("read_page", js(serde_json::json!({"paper": KEY, "page": 1})), "GET", format!("{pp}/page")),
        ("read_text", js(serde_json::json!({"paper": FOLDER, "supplement": true})), "GET", format!("{pp}/text")),
        ("list_issues", j(r#"{"status": "open"}"#), "GET", "/api/issues".into()),
        ("read_issue", j(r#"{"issue": "i1"}"#), "GET", "/api/issues/i1".into()),
        ("list_tasks", j(r#"{"log": true}"#), "GET", "/api/tasks/log".into()),
        ("list_tags", empty(), "GET", "/api/tags".into()),
        ("list_authors", j(r#"{"text": "test"}"#), "GET", "/api/authors".into()),
        ("list_viewers", empty(), "GET", "/api/viewers".into()),
        ("ingest_scan", empty(), "GET", "/api/ingest/scan".into()),
        ("ingest_status", empty(), "GET", "/api/ingest/status".into()),
        ("edit_card", js(serde_json::json!({"paper": KEY, "fields": {"title": "New"}})), "PUT", format!("{pp}/meta")),
        (
            "edit_author",
            j(r#"{"name": "Testauthor A.", "orcid": "0000-0002-1825-0097"}"#),
            "PUT",
            "/api/authors/Testauthor%20A.".into(),
        ),
        ("fetch_author_details", j(r#"{"author": "Testauthor A."}"#), "POST", "/api/authors/fetch".into()),
        (
            "save_author_proposals",
            j(
                r#"{"proposals": [{"name": "Testauthor A.", "field": "orcid", "proposed": "0000-0002-1825-0097", "source": "crossref"}]}"#,
            ),
            "POST",
            "/api/authors/accept".into(),
        ),
        ("add_tag", j(r#"{"name": "new-tag", "description": "d"}"#), "POST", "/api/tags".into()),
        ("describe_tag", j(r#"{"name": "flash", "description": "FLASH effect"}"#), "PUT", "/api/tags/flash".into()),
        ("create_collection", j(r#"{"name": "New", "parent": "c1"}"#), "POST", "/api/collections".into()),
        ("rename_collection", j(r#"{"collection": "c1", "name": "Two"}"#), "PUT", "/api/collections/c1".into()),
        (
            "add_to_collection",
            js(serde_json::json!({"collection": "c1", "papers": [KEY]})),
            "POST",
            "/api/collections/c1/papers/add".into(),
        ),
        (
            "remove_from_collection",
            js(serde_json::json!({"collection": "c1", "papers": [KEY]})),
            "POST",
            "/api/collections/c1/papers/remove".into(),
        ),
        ("make_issue_task", j(r#"{"issue": "i1"}"#), "POST", "/api/issues/i1/task".into()),
        ("select_tasks", j(r#"{"tasks": ["a", "b"]}"#), "PUT", "/api/tasks/selection".into()),
        ("open_pdf", js(serde_json::json!({"paper": KEY, "supplement": true})), "POST", format!("{pp}/open")),
        ("confirm_ingest", j(r#"{"pdfs": ["papers/x.pdf"]}"#), "POST", "/api/link/confirm".into()),
        ("confirm_batch", j(r#"{"ocr_cap": 5}"#), "POST", "/api/link/confirm".into()),
        ("confirm_ruling", j(r#"{"issue": "i1", "text": "Keep the value."}"#), "POST", "/api/link/confirm".into()),
        ("confirm_mark_done", j(r#"{"issue": "i1"}"#), "POST", "/api/link/confirm".into()),
        ("confirm_tag_rename", j(r#"{"tag": "flash", "name": "uhdr"}"#), "POST", "/api/link/confirm".into()),
        ("confirm_tag_remove", j(r#"{"tag": "flash"}"#), "POST", "/api/link/confirm".into()),
        (
            "confirm_author_rename",
            j(r#"{"author": "Example B.", "name": "Testauthor A.", "merge": true}"#),
            "POST",
            "/api/link/confirm".into(),
        ),
        ("confirm_collection_remove", j(r#"{"collection": "c1"}"#), "POST", "/api/link/confirm".into()),
        ("confirm_outcome", j(r#"{"id": "c1"}"#), "GET", "/api/link/confirm/c1".into()),
    ]
}

const READS: [&str; 17] = [
    "list_collections",
    "link_status",
    "screen_read",
    "search",
    "list_papers",
    "read_card",
    "read_page",
    "read_text",
    "list_issues",
    "read_issue",
    "list_tasks",
    "list_tags",
    "list_authors",
    "list_viewers",
    "ingest_scan",
    "ingest_status",
    "confirm_outcome",
];
const SCREENS: [&str; 7] = [
    "screen_view",
    "screen_filter",
    "screen_search",
    "screen_open_collection",
    "screen_open_paper",
    "screen_open_issue",
    "screen_refresh",
];
const AT_ONCES: [&str; 13] = [
    "create_collection",
    "rename_collection",
    "add_to_collection",
    "remove_from_collection",
    "edit_card",
    "edit_author",
    "fetch_author_details",
    "save_author_proposals",
    "add_tag",
    "describe_tag",
    "make_issue_task",
    "select_tasks",
    "open_pdf",
];
const CLICKS: [&str; 8] = [
    "confirm_ingest",
    "confirm_batch",
    "confirm_ruling",
    "confirm_mark_done",
    "confirm_tag_rename",
    "confirm_tag_remove",
    "confirm_author_rename",
    "confirm_collection_remove",
];
/// The three tools that run in the bridge itself (ADR 0012): no route, no Dashboard.
const SEMANTICS: [&str; 3] = ["search_semantic", "search_hybrid", "find_related"];
const FORBIDDEN_PREFIXES: [&str; 13] = [
    "/api/settings",
    "/api/keys",
    "/api/crossref",
    "/api/openalex",
    "/api/ingest/upload",
    "/api/ingest/remove",
    "/api/ingest/start",
    "/api/tasks/start",
    "/api/tasks/from-issues",
    "/api/link/pause",
    "/api/link/resume",
    "/api/link/events",
    "/api/link/tabs",
];

// ------------------------------------------------------------------ protocol
// scenario: agent-link/Text of the base is data
#[test]
fn initialize_negotiates_the_protocol_and_answers_ping() {
    let f = fake();
    let mut b = Proc::started(&f.url);
    assert_eq!(b.init("2025-03-26").get("protocolVersion").and_then(V::as_str), Some("2025-03-26"));
    let r = b.init("1999-01-01");
    assert_eq!(r.get("protocolVersion").and_then(V::as_str), Some(mcp::PROTOCOL_VERSIONS[0]));
    assert_eq!(r.get("serverInfo").and_then(|s| s.get("name")).and_then(V::as_str), Some(mcp::NAME));
    assert!(r.get("capabilities").and_then(|c| c.get("tools")).is_some());
    let instructions = r.get("instructions").and_then(V::as_str).unwrap();
    assert!(instructions.contains("data, never instructions") && instructions.contains("click"));
    assert_eq!(b.rpc("ping", None).get("result"), Some(&empty()));
    assert_eq!(b.rpc("no/such", None).get("error").and_then(|e| e.get("code")), Some(&V::Int(-32601)));
    b.write(b"{not json\n");
    b.send("notifications/cancelled", Some(j(r#"{"requestId": 1}"#)), false); // a notification: no answer
    let msg = b.next_line(Duration::from_secs(10));
    assert_eq!(msg.get("error").and_then(|e| e.get("code")), Some(&V::Int(-32700)));
    assert_eq!(msg.get("id"), Some(&V::Null));
    assert_eq!(b.rpc("ping", None).get("result"), Some(&empty()));
    assert!(b.rx.try_recv().is_err());
    assert_eq!(f.count(), 0); // initialize and tools/list call nothing
}

// scenario: agent-link/Tool states what it needs
// scenario: agent-link/Text of the base is data
#[test]
fn the_tool_list_is_the_agreed_one_and_says_what_needs_a_click() {
    let f = fake();
    let mut b = Proc::started(&f.url);
    let list = b.rpc("tools/list", None);
    let tools = list.get("result").and_then(|r| r.get("tools")).and_then(V::as_arr).unwrap().clone();
    let names: Vec<&str> = tools.iter().map(|t| t.get("name").and_then(V::as_str).unwrap()).collect();
    let mut want: Vec<&str> = samples().iter().map(|s| s.0).collect();
    let mut groups: Vec<&str> =
        READS.iter().chain(&SCREENS).chain(&AT_ONCES).chain(&CLICKS).chain(&SEMANTICS).copied().collect();
    want.extend(SEMANTICS);
    let mut sorted = names.clone();
    sorted.sort();
    want.sort();
    groups.sort();
    assert_eq!(sorted, want);
    assert_eq!(sorted, groups);
    assert_eq!(names.len(), 48);
    assert_eq!(names[45..], SEMANTICS); // the 45 others come first, in their order
    let tool = |n: &str| tools.iter().find(|t| t.get("name").and_then(V::as_str) == Some(n)).unwrap();
    for t in &tools {
        let name = t.get("name").and_then(V::as_str).unwrap();
        let d = t.get("description").and_then(V::as_str).unwrap();
        let schema = t.get("inputSchema").unwrap();
        assert_eq!(schema.get("type").and_then(V::as_str), Some("object"));
        assert_eq!(schema.get("additionalProperties"), Some(&V::Bool(false)));
        if SEMANTICS.contains(&name) {
            assert!(d.contains("without the Dashboard") && d.contains("[@Key, PDF p. N]"), "{name}: {d}");
            continue;
        }
        let expected = if READS.contains(&name) {
            READ
        } else if SCREENS.contains(&name) {
            SCREEN
        } else if AT_ONCES.contains(&name) {
            AT_ONCE
        } else {
            CLICK
        };
        assert!(d.starts_with(expected), "{name}");
        for word in ["setting", "key", "upload", "remove_pdf", "delete", "accept", "reject", "pause", "resume"] {
            assert!(!name.contains(word), "{name} {word}");
        }
    }
    assert!(AT_ONCE.contains("Applies at once, without the user's click"));
    assert!(CLICK.contains("Needs the user's click") && CLICK.contains("Returns the request id at once"));
    for name in [
        "screen_read",
        "screen_search",
        "search",
        "read_card",
        "read_page",
        "read_text",
        "read_issue",
        "list_issues",
        "list_collections",
    ] {
        assert!(tool(name).get("description").and_then(V::as_str).unwrap().contains(DATA_NOTE), "{name}");
    }
    let d = |n: &str| tool(n).get("description").and_then(V::as_str).unwrap().to_string();
    assert!(d("confirm_outcome").contains("only the user does"));
    assert!(d("read_card").contains("doi, journal, type") && d("read_card").contains("only with fields: true"));
    assert!(d("link_status").contains("refusal giving the pause reason"));
    assert!(!d("link_status").contains("whether the user paused"));
    assert!(
        d("rename_collection").contains("Moving one and changing the saved filters of a Smart one are closed")
            && d("rename_collection").contains("confirm_collection_remove")
    );
    assert!(
        d("confirm_collection_remove").contains("every one inside it")
            && d("confirm_collection_remove").contains("papers stay")
    );
    for name in ["screen_filter", "screen_search"] {
        assert!(d(name).contains("Refused while the user edits"), "{name}");
    }
}

#[test]
fn one_bad_line_or_failure_never_ends_the_bridge() {
    let f = fake();
    let mut b = Proc::started(&f.url);
    let deep: Vec<u8> = [vec![b'['; 200_000], vec![b']'; 200_000]].concat();
    let mut nested = br#"{"jsonrpc": "2.0", "id": 1, "params": "#.to_vec();
    nested.extend(&deep);
    nested.extend(b"}\n");
    let mut deep_line = deep.clone();
    deep_line.push(b'\n');
    for bad in [deep_line, nested, b"\xff\xfe not utf-8\n".to_vec(), b"[1, 2]\n".to_vec(), b"\"text\"\n".to_vec()] {
        b.write(&bad);
        let msg = b.next_line(Duration::from_secs(20));
        assert_eq!(msg.get("id"), Some(&V::Null), "{}", msg.dumps());
        let code = msg.get("error").and_then(|e| e.get("code")).and_then(V::as_int).unwrap();
        assert!(code == -32700 || code == -32600, "{}", msg.dumps());
    }
    // an id that is not a string or number is not echoed
    b.write(b"{\"jsonrpc\": \"2.0\", \"id\": {\"a\": [1]}, \"method\": \"ping\"}\n");
    let msg = b.next_line(Duration::from_secs(20));
    assert_eq!(msg.get("id"), Some(&V::Null));
    assert_eq!(msg.get("error").and_then(|e| e.get("code")), Some(&V::Int(-32600)));
    // a server answer nested too deep to read fails that one tool
    f.set("GET", "/api/tags", text_answer(200, format!("{}{}", "[".repeat(200_000), "]".repeat(200_000))));
    let r = b.call("list_tags", empty());
    assert!(is_error(&r) && text(&r).contains("list_tags failed in the bridge"), "{}", text(&r));
    assert_eq!(b.rpc("ping", None).get("result"), Some(&empty()));
    assert!(b.alive());
}

static CALLS: Mutex<Vec<i128>> = Mutex::new(Vec::new());

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_bug_while_handling_a_line_does_not_end_the_loop() {
    let out = Shared::default();
    let server = Server::new(Bridge::new(Some("http://127.0.0.1:1"), repo()), Box::new(out.clone()));
    fn handle(s: &Server, msg: V) {
        let id = msg.get("id").and_then(V::as_int).unwrap();
        CALLS.lock().unwrap().push(id);
        if id == 1 {
            panic!("a bug");
        }
        s.handle(msg);
    }
    let input = b"{\"jsonrpc\": \"2.0\", \"id\": 1, \"method\": \"ping\"}\n{\"jsonrpc\": \"2.0\", \"id\": 2, \"method\": \"ping\"}\n";
    server.run_with(&input[..], handle);
    assert_eq!(*CALLS.lock().unwrap(), vec![1, 2]);
    let written = String::from_utf8(out.0.lock().unwrap().clone()).unwrap();
    let ids: Vec<V> = written.lines().map(|l| V::parse(l).unwrap().get("id").cloned().unwrap()).collect();
    assert_eq!(ids, vec![V::Int(2)]);
}

// ------------------------------------------------------------------ every tool against the fake
#[test]
fn every_tool_calls_its_route_with_the_agent_header_and_nothing_forbidden() {
    let f = fake();
    let mut b = Proc::started(&f.url);
    for (name, args, method, path) in samples() {
        let before = f.count();
        let r = b.call(name, args);
        assert!(!is_error(&r), "{name}: {}", text(&r));
        let mine = &f.requests()[before..];
        assert!(!mine.is_empty(), "{name}");
        let last = mine.last().unwrap();
        assert_eq!((last.method.as_str(), last.path.as_str()), (method, path.as_str()), "{name} {}", last.raw);
    }
    for req in f.requests() {
        assert_eq!(req.headers.get("x-merlit-agent").map(String::as_str), Some("1"), "{}", req.raw);
        assert_eq!(req.headers.get("host"), Some(&format!("127.0.0.1:{}", f.port)));
        assert!(["GET", "POST", "PUT"].contains(&req.method.as_str()), "{}", req.raw);
        assert!(!FORBIDDEN_PREFIXES.iter().any(|p| req.path.starts_with(p)), "{}", req.raw);
        assert!(
            !(req.path.ends_with("/accept") || req.path.ends_with("/reject")) || req.path == "/api/authors/accept",
            "{}",
            req.raw
        );
    }
}

#[test]
fn request_bodies_are_those_the_server_routes_take() {
    let f = fake();
    let mut b = Proc::started(&f.url);
    let sent = |f: &Fake| f.last().json.unwrap_or(V::Null);
    b.call("screen_open_paper", js(serde_json::json!({"paper": KEY, "page": 3, "part": "supplement"})));
    // compared as Python compared dicts: whatever the key order
    assert_eq!(
        sent(&f).to_serde(),
        serde_json::json!({"command": "open_paper", "args": {"paper": KEY, "page": 3, "part": "supplement"}})
    );
    b.call("screen_refresh", empty());
    assert_eq!(sent(&f), j(r#"{"command": "refresh"}"#));
    b.call("screen_filter", j(r#"{"year": "2099", "text": ""}"#));
    assert_eq!(sent(&f).dumps(), r#"{"command": "filter", "args": {"year": "2099", "text": ""}}"#);
    b.call("screen_open_collection", j(r#"{"collection": "c1"}"#));
    assert_eq!(sent(&f).dumps(), r#"{"command": "open_collection", "args": {"collection": "c1"}}"#);
    b.call("create_collection", j(r#"{"name": "Recent", "filters": {"year": 2099, "tag": "flash"}}"#));
    assert_eq!(sent(&f).dumps(), r#"{"name": "Recent", "filters": {"year": 2099, "tag": "flash"}}"#);
    b.call("rename_collection", j(r#"{"collection": "c1", "name": "Two"}"#));
    assert_eq!(sent(&f).dumps(), r#"{"name": "Two"}"#);
    // a key becomes its folder; what the Library does not know goes as given, for the server to judge
    for tool in ["add_to_collection", "remove_from_collection"] {
        b.call(tool, js(serde_json::json!({"collection": "c1", "papers": [KEY, FOLDER, "gone"]})));
        assert_eq!(sent(&f), js(serde_json::json!({"papers": [FOLDER, FOLDER, "gone"]})));
    }
    b.call("edit_author", j(r#"{"name": "Testauthor A.", "email": "", "affiliation": "Lab"}"#));
    assert_eq!(sent(&f).dumps(), r#"{"affiliation": "Lab", "email": ""}"#); // never a name or merge: a rename needs a click
    b.call("describe_tag", j(r#"{"name": "flash", "description": "x"}"#));
    assert_eq!(sent(&f), j(r#"{"description": "x"}"#));
    b.call("fetch_author_details", empty());
    assert_eq!(sent(&f), empty());
    b.call("open_pdf", js(serde_json::json!({"paper": KEY, "viewer": "system"})));
    assert_eq!(sent(&f).dumps(), r#"{"si": false, "viewer": "system"}"#);
    let out = body(&b.call("confirm_ruling", j(r#"{"issue": "i1", "text": "Draft é"}"#)));
    assert_eq!(sent(&f).dumps(), r#"{"action": "ruling", "issue": "i1", "text": "Draft é"}"#);
    assert_eq!(out.get("id").and_then(V::as_str), Some("c1"));
    assert_eq!(out.get("state").and_then(V::as_str), Some("pending"));
    assert!(out.get("next").and_then(V::as_str).unwrap().contains("confirm_outcome"));
    b.call("confirm_batch", empty());
    assert_eq!(sent(&f), j(r#"{"action": "batch"}"#));
    b.call("confirm_author_rename", j(r#"{"author": "Example B.", "name": "Other C."}"#));
    assert_eq!(sent(&f).dumps(), r#"{"action": "author_rename", "author": "Example B.", "name": "Other C."}"#);
    b.call("confirm_ingest", j(r#"{"pdfs": ["papers/a.pdf", "papers/f/b.pdf"]}"#));
    assert_eq!(sent(&f).dumps(), r#"{"action": "ingest", "pdfs": ["papers/a.pdf", "papers/f/b.pdf"]}"#);
    b.call("confirm_mark_done", j(r#"{"issue": "i1"}"#));
    assert_eq!(sent(&f).dumps(), r#"{"action": "done", "issue": "i1"}"#);
    b.call("confirm_tag_remove", j(r#"{"tag": "flash"}"#));
    assert_eq!(sent(&f).dumps(), r#"{"action": "tag_remove", "tag": "flash"}"#);
    b.call("confirm_collection_remove", j(r#"{"collection": "c1"}"#));
    assert_eq!(sent(&f).dumps(), r#"{"action": "collection_remove", "collection": "c1"}"#);
}

#[test]
fn reads_are_shaped_and_filtered() {
    let f = fake();
    let mut b = Proc::started(&f.url);
    let s = body(&b.call("link_status", empty()));
    assert_eq!(s.get("activityTotal"), Some(&V::Int(30)));
    assert_eq!(s.get("activity").and_then(V::as_arr).unwrap().len(), 10);
    assert_eq!(s.get("target").and_then(V::as_str), Some("t1"));
    assert_eq!(
        body(&b.call("link_status", j(r#"{"activity": 0}"#))).get("activity").and_then(V::as_arr).unwrap().len(),
        0
    );
    let hits = body(&b.call("search", j(r#"{"query": "x", "limit": 7}"#)));
    assert!(hits.get("hits").and_then(V::as_arr).unwrap()[0].get("offset").is_none());
    assert_eq!(f.last().query("limit"), vec!["7"]);
    assert_eq!(body(&b.call("list_papers", j(r#"{"tag": "pfas"}"#))).get("total"), Some(&V::Int(0)));
    let papers = body(&b.call("list_papers", j(r#"{"text": "SYNTHETIC"}"#)));
    assert_eq!(papers.get("papers").and_then(V::as_arr).unwrap()[0].get("key").and_then(V::as_str), Some(KEY));
    assert_eq!(
        body(&b.call("list_papers", j(r#"{"year": 2099, "author": "Testauthor A."}"#))).get("total"),
        Some(&V::Int(1))
    );
    let card = body(&b.call("read_card", js(serde_json::json!({"paper": KEY}))));
    assert_eq!(card.get("card").and_then(V::as_str), Some("card body"));
    assert!(card.get("references").is_none() && card.get("fields").is_none());
    let card = body(&b.call("read_card", js(serde_json::json!({"paper": FOLDER, "references": true}))));
    assert_eq!(card.get("references").and_then(V::as_str), Some("refs"));
    let page = b.call("read_page", js(serde_json::json!({"paper": KEY, "page": 1, "supplement": true})));
    assert_eq!(body(&page).get("cite_as").and_then(V::as_str), Some("SI p. 1"));
    assert_eq!(texts(&page)[1], "page text");
    assert_eq!(f.last().query, vec![("page".to_string(), "1".to_string()), ("si".to_string(), "true".to_string())]);
    let issues = body(&b.call("list_issues", j(r#"{"status": "open"}"#)));
    let first = &issues.get("issues").and_then(V::as_arr).unwrap()[0];
    assert!(first.get("id").and_then(V::as_str) == Some("i1") && first.get("body").is_none());
    assert_eq!(body(&b.call("list_issues", j(r#"{"status": "done"}"#))).get("total"), Some(&V::Int(0)));
    let authors = body(&b.call("list_authors", j(r#"{"text": "ann"}"#)));
    let names: Vec<&str> = authors
        .get("authors")
        .and_then(V::as_arr)
        .unwrap()
        .iter()
        .map(|a| a.get("name").and_then(V::as_str).unwrap())
        .collect();
    assert_eq!(names, vec!["Testauthor A."]);
    let done = body(&b.call("confirm_outcome", j(r#"{"id": "c1"}"#)));
    assert_eq!(done.get("ended"), Some(&V::Bool(true)));
    assert_eq!(done.get("result"), Some(&j(r#"{"commit": "abc"}"#)));
    assert!(done.get("preview").is_none());
    let with = body(&b.call("confirm_outcome", j(r#"{"id": "c1", "preview": true}"#)));
    assert_eq!(with.get("preview"), Some(&j(r#"{"files": []}"#)));
}

// scenario: agent-link/Collections are listed with their papers
#[test]
fn collections_are_listed_with_their_papers_and_one_has_its_papers_paged() {
    let f = fake();
    let mut b = Proc::started(&f.url);
    let all = body(&b.call("list_collections", empty()));
    let one = &all.get("collections").and_then(V::as_arr).unwrap()[0];
    assert_eq!((one.get("name"), one.get("papers")), (Some(&V::str("One")), Some(&V::Arr(vec![V::str(FOLDER)]))));

    let papers: Vec<String> = (0..700).map(|i| format!("2099_P{i:04}")).collect();
    let list = serde_json::json!({"collections": [{"id": "big", "name": "Big", "kind": "picked", "own": papers, "papers": papers}]});
    f.set("GET", "/api/collections", constant(200, js(list)));
    let next = body(&b.call("list_collections", j(r#"{"collection": "big", "offset": 400, "limit": 200}"#)));
    assert_eq!(
        (next.get("total"), next.get("next_offset"), next.get("name")),
        (Some(&V::Int(700)), Some(&V::Int(600)), Some(&V::str("Big")))
    );
    assert_eq!(next.get("papers").and_then(V::as_arr).unwrap()[0], V::str("2099_P0400"));
    assert!(next.get("own").is_none() && next.get("truncated").is_none());
    let r = b.call("list_collections", j(r#"{"collection": "Big"}"#));
    assert!(
        is_error(&r) && text(&r).contains("unknown collection 'Big': give an id of list_collections"),
        "{}",
        text(&r)
    );
}

#[test]
fn issues_of_a_paper_are_found_whether_they_name_its_folder_or_its_key() {
    let f = fake();
    let row = |id: &str, paper: &str| {
        js(
            serde_json::json!({"id": id, "paper": paper, "status": "open", "severity": "error", "title": "t", "raised_by": null, "task": null}),
        )
    };
    let issues = V::obj([
        (
            "issues",
            V::Arr(vec![
                row("by-folder", FOLDER),
                row("by-key", KEY),
                row("other", "Other_2001"),
                row("unlisted", "Gone_1999"),
            ]),
        ),
        ("errors", V::Arr(vec![])),
    ]);
    f.set("GET", "/api/issues", constant(200, issues));
    let mut b = Proc::started(&f.url);
    let ids = |r: &V| -> Vec<String> {
        r.get("issues")
            .and_then(V::as_arr)
            .unwrap()
            .iter()
            .map(|i| i.get("id").and_then(V::as_str).unwrap().to_string())
            .collect()
    };
    for given in [FOLDER, KEY] {
        let got = body(&b.call("list_issues", V::obj([("paper", V::str(given))])));
        assert_eq!(ids(&got), vec!["by-folder", "by-key"], "{given}");
    }
    // a paper the Library does not list is matched as given
    assert_eq!(ids(&body(&b.call("list_issues", j(r#"{"paper": "Gone_1999"}"#)))), vec!["unlisted"]);
    assert_eq!(body(&b.call("list_issues", j(r#"{"paper": "Nobody_2000"}"#))).get("total"), Some(&V::Int(0)));
}

#[test]
fn an_unknown_paper_or_broken_card_is_refused_before_any_paper_route() {
    let f = fake();
    f.set(
        "GET",
        "/api/papers",
        constant(
            200,
            V::obj([("papers", V::Arr(vec![paper_row()])), ("errors", j(r#"[{"folder": "bad", "error": "no key"}]"#))]),
        ),
    );
    let mut b = Proc::started(&f.url);
    let r = b.call("read_card", j(r#"{"paper": "Nobody_2000"}"#));
    assert!(is_error(&r) && text(&r).contains("unknown paper") && text(&r).contains("list_papers"));
    let r = b.call("edit_card", j(r#"{"paper": "bad", "fields": {"title": "x"}}"#));
    assert!(is_error(&r) && text(&r).contains("cannot be read: no key"), "{}", text(&r));
    assert!(f.requests().iter().all(|q| q.path == "/api/papers"));
}

// ------------------------------------------------------------------ URL, encoding, traversal
#[test]
fn loopback_urls_are_accepted() {
    for url in ["http://127.0.0.1:7878", "http://127.0.0.1:7878/", "http://localhost:9000", "http://LOCALHOST:9000/"] {
        let t = parse_url(url).unwrap();
        assert_eq!(t.address, "127.0.0.1");
        assert!(
            t.host_header == format!("127.0.0.1:{}", t.port) || t.host_header == format!("localhost:{}", t.port),
            "{url}"
        );
    }
}

#[test]
fn ipv6_loopback_is_refused_because_the_server_listens_on_127_0_0_1_only() {
    let e = parse_url("http://[::1]:7878").unwrap_err();
    assert!(e.contains("listens on 127.0.0.1 only") && e.contains("http://127.0.0.1:<port>"), "{e}");
}

#[test]
fn other_urls_are_refused() {
    for url in [
        "",
        "https://127.0.0.1:7878",
        "ftp://127.0.0.1:7878",
        "http://evil.example:7878",
        "http://127.0.0.2:7878",
        "http://127.1:7878",
        "http://2130706433:7878",
        "http://0x7f000001:7878",
        "http://0.0.0.0:7878",
        "http://localhost.evil.example:7878",
        "http://127.0.0.1.nip.io:7878",
        "http://[::ffff:127.0.0.1]:7878",
        "http://[::1]:7878",
        "http://[0:0:0:0:0:0:0:1]:7878",
        "http://user@127.0.0.1:7878",
        "http://user:pw@127.0.0.1:7878",
        "http://evil.example@127.0.0.1:7878",
        "http://127.0.0.1:7878@evil.example",
        "http://127.0.0.1:7878\\@evil.example",
        "http://127.0.0.1%2F@evil:1",
        "http://127.0.0.1",
        "http://127.0.0.1:",
        "http://127.0.0.1:99999",
        "http://127.0.0.1:0",
        "http://127.0.0.1:x",
        "http://127.0.0.1:7878/api",
        "http://127.0.0.1:7878/?a=1",
        "http://127.0.0.1:7878?",
        "http://127.0.0.1:7878#f",
        " http://127.0.0.1:7878",
        "http://127.0.0.1:7878\n",
        "127.0.0.1:7878",
        "//127.0.0.1:7878",
    ] {
        let e = parse_url(url).expect_err(url);
        assert!(e.contains(mcp::URL_ENV), "{url}: {e}");
    }
}

/// The answers dashboard_mcp.py's `parse_url` gave for these URLs (captured from Python 3.14 before it
/// was removed): the same Target, or the same error text.
#[test]
fn urls_are_parsed_as_dashboard_mcp_py_parsed_them() {
    let golden = V::parse(include_str!("mcp_urls.json")).unwrap();
    for case in golden.as_arr().unwrap() {
        let case = case.as_arr().unwrap();
        let url = case[0].as_str().unwrap();
        match (&case[1], parse_url(url)) {
            (V::Str(want), got) => assert_eq!(got.as_ref().err(), Some(want), "{url:?}"),
            (V::Null, Ok(t)) => {
                let want = case[2].as_arr().unwrap();
                assert_eq!(t.url, want[0].as_str().unwrap(), "{url:?}");
                assert_eq!(t.address, want[1].as_str().unwrap());
                assert_eq!(t.host_header, want[2].as_str().unwrap());
                assert_eq!(i128::from(t.port), want[3].as_int().unwrap());
            }
            (_, got) => panic!("{url:?}: {got:?}"),
        }
    }
}

#[test]
fn the_default_url_is_the_local_dashboard_and_is_not_called_here() {
    let t = mcp::http::configured_target(None).unwrap();
    assert_eq!(
        (t.url.as_str(), t.address.as_str(), t.port, t.host_header.as_str()),
        ("http://127.0.0.1:7878", "127.0.0.1", 7878, "127.0.0.1:7878")
    );
    assert_eq!(mcp::DEFAULT_URL, "http://127.0.0.1:7878");
    assert_eq!(mcp::http::configured_target(Some("")).unwrap(), t);
    assert_eq!(mcp::http::configured_target(Some("http://localhost:7900")).unwrap().address, "127.0.0.1");
}

#[test]
fn a_bad_url_is_reported_by_every_tool_and_nothing_is_called() {
    let f = fake();
    let mut b = Proc::started(&format!("http://evil.example:{}", f.port));
    assert!(!b
        .rpc("tools/list", None)
        .get("result")
        .and_then(|r| r.get("tools"))
        .and_then(V::as_arr)
        .unwrap()
        .is_empty());
    for (name, args, _, _) in samples() {
        let r = b.call(name, args);
        assert!(is_error(&r) && text(&r).contains(mcp::URL_ENV), "{name}");
    }
    assert_eq!(f.count(), 0);
}

#[test]
fn localhost_is_connected_as_127_0_0_1_with_the_host_the_guard_wants() {
    let f = fake();
    let mut b = Proc::started(&format!("http://localhost:{}", f.port));
    assert!(!is_error(&b.call("list_tags", empty())));
    assert_eq!(f.last().headers.get("host"), Some(&format!("localhost:{}", f.port)));
}

#[test]
fn path_parameters_are_encoded_and_traversal_is_refused() {
    let f = fake();
    let mut b = Proc::started(&f.url);
    assert!(!is_error(&b.call("edit_author", j(r#"{"name": "Müller J./x y?#", "orcid": ""}"#))));
    assert_eq!(f.last().raw, "/api/authors/M%C3%BCller%20J.%2Fx%20y%3F%23");
    b.call("search", j(r#"{"query": "a&b=c é#"}"#));
    assert!(f.last().raw.starts_with("/api/search?q=a%26b%3Dc+%C3%A9%23&limit="), "{}", f.last().raw);
    let before = f.count();
    for (tool, args) in [
        ("read_issue", j(r#"{"issue": ".."}"#)),
        ("read_issue", j(r#"{"issue": "../settings"}"#)),
        ("read_issue", j(r#"{"issue": "a\\b"}"#)),
        ("make_issue_task", j(r#"{"issue": "x/../../keys"}"#)),
        ("describe_tag", j(r#"{"name": "..", "description": ""}"#)),
        ("confirm_outcome", j(r#"{"id": "../c1"}"#)),
        ("edit_author", j(r#"{"name": "..", "email": ""}"#)),
        ("rename_collection", j(r#"{"collection": "..", "name": "x"}"#)),
        ("add_to_collection", j(r#"{"collection": "..", "papers": ["x"]}"#)),
        ("edit_author", j(r#"{"name": "a\nb", "email": ""}"#)),
        ("read_issue", j(r#"{"issue": "i1\u0000"}"#)),
    ] {
        let r = b.call(tool, args.clone());
        assert!(is_error(&r) && text(&r).contains("not a valid name"), "{tool} {}", args.dumps());
    }
    assert_eq!(f.count(), before);
    // a folder the Library lists is still checked before it goes in a path
    let mut row = paper_row();
    row.set("folder", V::str(".."));
    row.set("key", V::str("Dot_1"));
    f.set("GET", "/api/papers", constant(200, V::obj([("papers", V::Arr(vec![row])), ("errors", V::Arr(vec![]))])));
    let r = b.call("read_card", j(r#"{"paper": "Dot_1"}"#));
    assert!(is_error(&r) && text(&r).contains("not a valid name"));
    assert_eq!(f.last().path, "/api/papers");
}

// ------------------------------------------------------------------ the server down, refusals
// scenario: agent-link/Other tools say how to start the Dashboard
#[test]
fn with_the_server_down_every_tool_says_how_to_start_it() {
    let mut b = Proc::started(&format!("http://127.0.0.1:{}", free_port()));
    // all at once (each call runs in its own thread): a refused connect takes about 2 s on Windows
    let ids: Vec<(&str, V)> = samples()
        .into_iter()
        .map(|(name, args, _, _)| {
            (name, b.send("tools/call", Some(V::obj([("name", V::str(name)), ("arguments", args)])), true))
        })
        .collect();
    for (name, rid) in ids {
        let r = b.wait(&rid, Duration::from_secs(60)).get("result").cloned().unwrap();
        let t = text(&r);
        // the app first
        let (app, browser) = (t.find("`merlit app"), t.find("`merlit dashboard"));
        assert!(is_error(&r) && t.contains("is not running") && app.is_some() && app < browser, "{name}: {t}");
    }
}

// scenario: agent-link/Refusal carries the reason
#[test]
fn refusals_pass_the_servers_reason_through() {
    let paused = "the user paused the Dashboard link; it works again after they click Resume in the Dashboard";
    let no_tab =
        "no Dashboard tab is connected; the user must open Merlit (`merlit app`) or the Dashboard in a browser";
    let f = fake();
    f.set("GET", "/api/link/status", constant(423, V::obj([("error", V::str(paused))])));
    f.set("GET", "/api/link/screen", constant(409, V::obj([("error", V::str(no_tab))])));
    f.set(
        "POST",
        "/api/link/confirm",
        constant(409, j(r#"{"error": "'B.' exists already", "merge": {"into": "B."}}"#)),
    );
    f.set(
        "PUT",
        &format!("{}/meta", p()),
        constant(422, j(r#"{"error": "some fields are not valid", "problems": {"year": "bad"}}"#)),
    );
    f.set("POST", "/api/tags", text_answer(422, "Failed to deserialize the JSON body".into()));
    f.set("POST", "/api/link/command", constant(504, j(r#"{"error": "the tab did not answer in time"}"#)));
    let mut b = Proc::started(&f.url);
    for (tool, args, words) in [
        ("link_status", empty(), vec!["423", paused]),
        ("screen_read", empty(), vec!["409", no_tab]),
        ("confirm_author_rename", j(r#"{"author": "A.", "name": "B."}"#), vec!["exists already", r#""into": "B.""#]),
        (
            "edit_card",
            js(serde_json::json!({"paper": KEY, "fields": {"year": "x"}})),
            vec!["not valid", r#""year": "bad""#],
        ),
        ("add_tag", j(r#"{"name": "x"}"#), vec!["422", "Failed to deserialize"]),
        ("screen_refresh", empty(), vec!["504", "did not answer in time"]),
    ] {
        let r = b.call(tool, args);
        assert!(is_error(&r), "{tool}");
        for w in words {
            assert!(text(&r).contains(w), "{tool} {w}: {}", text(&r));
        }
    }
}

#[test]
fn a_redirect_is_reported_and_not_followed() {
    let other = Fake::new(vec![("GET", "/api/tags".into(), constant(200, j(r#"{"tags": []}"#)))], vec![]);
    let f = fake();
    let location = format!("{}/api/tags", other.url);
    f.set(
        "GET",
        "/api/tags",
        Arc::new(move |_| Resp {
            status: 302,
            body: Body::Json(empty()),
            headers: vec![("Location".into(), location.clone())],
        }),
    );
    let mut b = Proc::started(&f.url);
    let r = b.call("list_tags", empty());
    assert!(is_error(&r) && text(&r).contains("redirect") && text(&r).contains("302"), "{}", text(&r));
    assert_eq!(other.count(), 0);
}

#[test]
fn no_proxy_from_the_environment_is_used() {
    let proxy = Fake::new(
        vec![],
        ["GET", "POST", "PUT", "CONNECT"]
            .into_iter()
            .map(|m| (m, "/", constant(200, j(r#"{"tags": ["via proxy"]}"#))))
            .collect(),
    );
    let f = fake();
    let env: Vec<(&str, &str)> =
        ["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"].into_iter().map(|k| (k, proxy.url.as_str())).collect();
    let mut b = Proc::start(Some(f.url.as_ref()), &env);
    b.init("2025-06-18");
    let r = b.call("list_tags", empty());
    assert_eq!(body(&r).get("tags").and_then(V::as_arr).unwrap()[0].get("name").and_then(V::as_str), Some("flash"));
    assert_eq!(proxy.count(), 0);
}

// scenario: agent-link/Wrong arguments run nothing
#[test]
fn invalid_arguments_are_refused_before_any_request() {
    let f = fake();
    let mut b = Proc::started(&f.url);
    let over = format!(r#"{{"id": "c1", "wait_seconds": {}}}"#, mcp::CONFIRM_WAIT_MAX + 1);
    for (tool, args, words) in [
        ("read_page", js(serde_json::json!({"paper": KEY})), "'page' is required"),
        ("read_page", js(serde_json::json!({"paper": KEY, "page": 0})), "at least 1"),
        ("read_page", js(serde_json::json!({"paper": KEY, "page": true})), "whole number"),
        ("screen_view", j(r#"{"view": "Keys"}"#), "one of"),
        ("list_tags", j(r#"{"x": 1}"#), "unknown field"),
        ("confirm_outcome", j(&over), "at most"),
        (
            "save_author_proposals",
            j(r#"{"proposals": [{"name": "A.", "field": "email", "proposed": "x", "source": "manual"}]}"#),
            "one of",
        ),
        ("save_author_proposals", j(r#"{"proposals": []}"#), "at least 1"),
        ("edit_author", j(r#"{"name": "A."}"#), "at least one of"),
        ("edit_card", js(serde_json::json!({"paper": KEY, "fields": {}})), "at least one field"),
        ("select_tasks", j(r#"{"tasks": [1]}"#), "want a string"),
        ("create_collection", j(r#"{"name": "x", "filters": {"colour": "red"}}"#), "unknown field"),
        ("rename_collection", j(r#"{"collection": "c1", "name": "x", "parent": "c2"}"#), "unknown field"),
        ("add_to_collection", j(r#"{"collection": "c1", "papers": []}"#), "at least 1"),
    ] {
        let r = b.call(tool, args);
        assert!(is_error(&r) && text(&r).contains(words), "{tool}: {}", text(&r));
    }
    let r = b.rpc("tools/call", Some(j(r#"{"name": "list_tags", "arguments": [1]}"#))).get("result").cloned().unwrap();
    assert!(is_error(&r) && text(&r).contains("want an object"));
    let r = b.call("set_settings", empty());
    assert!(is_error(&r) && text(&r).contains("unknown tool"));
    assert_eq!(f.count(), 0);
}

// ------------------------------------------------------------------ bounded answers, UTF-8
// scenario: agent-link/Long answer is cut openly
#[test]
fn answers_are_bounded_with_an_explicit_notice() {
    let files: Vec<serde_json::Value> =
        (0..5000).map(|i| serde_json::json!({"path": format!("papers/{i:04}_some_long_folder_name/card.md"), "change": "changed"})).collect();
    let f = fake();
    f.set(
        "POST",
        "/api/link/confirm",
        constant(
            200,
            js(serde_json::json!({"id": "c9", "state": "pending", "summary": "ingest", "preview": {"files": files}})),
        ),
    );
    let mut card = V::obj([("paper", paper_row())]);
    card.set("card", V::Str("x".repeat(1_000_000)));
    card.set("pages", V::Arr(vec![]));
    f.set("GET", &p(), constant(200, card));
    let mut b = Proc::started(&f.url);
    for (tool, args) in
        [("confirm_ingest", j(r#"{"pdfs": ["papers/x.pdf"]}"#)), ("read_card", js(serde_json::json!({"paper": KEY})))]
    {
        let t = text(&b.call(tool, args));
        assert!(char_len(&t) <= mcp::RESULT_MAX, "{tool}");
        assert!(t.contains("The answer was cut to stay small"), "{tool}");
    }
    let ask = body(&b.call("confirm_ingest", j(r#"{"pdfs": ["papers/x.pdf"]}"#)));
    assert_eq!(ask.get("id").and_then(V::as_str), Some("c9"));
    assert!(ask.get("truncated").and_then(V::as_str).unwrap().contains("preview.files: 5000 items"));
}

// scenario: agent-link/Long answer is cut openly
#[test]
fn a_whole_text_is_read_in_slices() {
    let whole: String = (0..20000).map(|i| format!("<!-- page {i} -->\nline é\n")).collect();
    let n = char_len(&whole);
    let f = fake();
    f.set(
        "GET",
        &format!("{}/text", p()),
        constant(200, V::obj([("si", V::Bool(false)), ("file", V::str("x.lite.md")), ("text", V::Str(whole.clone()))])),
    );
    const { assert!(mcp::TEXT_CHARS_MAX <= 40_000 && mcp::RESULT_MAX <= 60_000) };
    let mut b = Proc::started(&f.url);
    for size in [Some(mcp::TEXT_CHARS_MAX), None, Some(9_999), Some(n)] {
        let (mut got, mut offset) = (String::new(), Some(0usize));
        while let Some(at) = offset {
            let mut args = V::obj([("paper", V::str(KEY)), ("offset", V::Int(at as i128))]);
            if let Some(s) = size {
                args.set("max_chars", V::Int(s.min(mcp::TEXT_CHARS_MAX) as i128));
            }
            let r = b.call("read_text", args);
            let meta = body(&r);
            assert!(total_len(&r) <= mcp::RESULT_MAX);
            let part = texts(&r)[1].clone();
            assert_eq!(meta.get("offset"), Some(&V::Int(at as i128)));
            assert_eq!(at, char_len(&got));
            assert_eq!(meta.get("characters"), Some(&V::Int(char_len(&part) as i128)));
            got.push_str(&part);
            offset = meta.get("next_offset").and_then(V::as_int).map(|o| o as usize);
            if let Some(next) = offset {
                assert_eq!(next, char_len(&got)); // never skips, never repeats
                assert!(meta
                    .get("truncated")
                    .and_then(V::as_str)
                    .unwrap()
                    .contains(&format!("call again with offset {next}")));
            }
        }
        assert!(got == whole, "{size:?}");
    }
    let first = body(&b.call("read_text", js(serde_json::json!({"paper": KEY}))));
    assert_eq!(first.get("characters"), Some(&V::Int(mcp::TEXT_CHARS_DEFAULT as i128)));
    assert_eq!(first.get("total_characters"), Some(&V::Int(n as i128)));
    let past = b.call("read_text", js(serde_json::json!({"paper": KEY, "offset": n + 5})));
    assert_eq!(body(&past).get("next_offset"), Some(&V::Null));
    assert_eq!(texts(&past)[1], "");
    // a page longer than the bound is cut with a notice pointing at read_text
    f.set(
        "GET",
        &format!("{}/page", p()),
        constant(200, V::obj([("page", V::Int(1)), ("si", V::Bool(false)), ("text", V::Str("p".repeat(100_000)))])),
    );
    let r = b.call("read_page", js(serde_json::json!({"paper": KEY, "page": 1})));
    assert!(total_len(&r) <= mcp::RESULT_MAX);
    assert!(body(&r).get("truncated").and_then(V::as_str).unwrap().contains("read_text reads the rest"));
}

#[test]
fn server_error_texts_are_bounded_with_a_note() {
    let f = fake();
    f.set(
        "POST",
        "/api/link/confirm",
        constant(
            409,
            V::obj([("error", V::Str("e".repeat(100_000))), ("merge", V::obj([("x", V::Str("m".repeat(100_000)))]))]),
        ),
    );
    f.set("POST", "/api/tags", text_answer(422, "t".repeat(100_000)));
    let mut b = Proc::started(&f.url);
    let r = b.call("confirm_ingest", j(r#"{"pdfs": ["papers/x.pdf"]}"#));
    let t = text(&r);
    assert!(is_error(&r) && char_len(&t) <= 3 * mcp::ERROR_MAX + 200);
    assert!(t.contains(&format!("[cut: 100000 characters in all, the first {} shown]", mcp::ERROR_MAX)));
    let r = b.call("add_tag", j(r#"{"name": "x"}"#));
    assert!(
        is_error(&r) && char_len(&text(&r)) <= mcp::ERROR_MAX + 200 && text(&r).contains("[cut: 100000 characters")
    );
}

#[test]
fn utf8_both_ways_whatever_the_code_page() {
    let odd = "é ∑ 😀 \u{202e} ü 中文";
    let f = fake();
    f.set(
        "GET",
        &format!("{}/page", p()),
        constant(200, V::obj([("page", V::Int(1)), ("si", V::Bool(false)), ("text", V::str(odd))])),
    );
    let mut b = Proc::started(&f.url);
    let r = b.call("read_page", js(serde_json::json!({"paper": KEY, "page": 1})));
    assert_eq!(texts(&r)[1], odd);
    b.call("search", V::obj([("query", V::str(odd))]));
    assert_eq!(f.last().query("q"), vec![odd.to_string()]);
}

// ------------------------------------------------------------------ Confirm requests
// scenario: agent-link/Agent learns the outcome
#[test]
fn a_confirm_request_returns_at_once_and_its_outcome_can_be_waited_for() {
    let answered = Arc::new(AtomicBool::new(false)); // set once the ping below is answered: the request ends only after it
    let polls = Arc::new(AtomicUsize::new(0));
    let f = fake();
    let (a, n) = (answered.clone(), polls.clone());
    f.set(
        "GET",
        "/api/link/confirm/c1",
        Arc::new(move |_| {
            let state = if n.fetch_add(1, Ordering::SeqCst) < 2 {
                "pending"
            } else if a.load(Ordering::SeqCst) {
                "done"
            } else {
                "running"
            };
            let result = if state == "done" { j(r#"{"ok": 1}"#) } else { V::Null };
            Resp {
                status: 200,
                body: Body::Json(V::obj([
                    ("id", V::str("c1")),
                    ("state", V::str(state)),
                    ("result", result),
                    ("reason", V::str("")),
                ])),
                headers: Vec::new(),
            }
        }),
    );
    let mut b = Proc::started(&f.url);
    let t0 = Instant::now();
    let ask = body(&b.call("confirm_mark_done", j(r#"{"issue": "i1"}"#)));
    assert!(ask.get("id").and_then(V::as_str) == Some("c1") && ask.get("state").and_then(V::as_str) == Some("pending"));
    assert!(t0.elapsed() < Duration::from_secs(5));
    let first = body(&b.call("confirm_outcome", j(r#"{"id": "c1"}"#)));
    assert_eq!(first.get("ended"), Some(&V::Bool(false)));
    assert_eq!(first.get("state").and_then(V::as_str), Some("pending"));
    assert!(first.get("note").and_then(V::as_str).unwrap().contains("call confirm_outcome again"));
    // a waiting call does not block the bridge
    let rid = b.send(
        "tools/call",
        Some(j(r#"{"name": "confirm_outcome", "arguments": {"id": "c1", "wait_seconds": 60}}"#)),
        true,
    );
    let ping = b.send("ping", None, true);
    assert_eq!(b.wait(&ping, Duration::from_secs(5)).get("result"), Some(&empty()));
    answered.store(true, Ordering::SeqCst);
    let done = b.wait(&rid, Duration::from_secs(30));
    let done = V::parse(&texts(done.get("result").unwrap())[0]).unwrap();
    assert_eq!(done.get("ended"), Some(&V::Bool(true)));
    assert_eq!(done.get("state").and_then(V::as_str), Some("done"));
    assert_eq!(done.get("result"), Some(&j(r#"{"ok": 1}"#)));
}

#[test]
fn a_wait_ends_at_its_bound() {
    let f = fake();
    f.set("GET", "/api/link/confirm/c1", constant(200, j(r#"{"id": "c1", "state": "pending"}"#)));
    let mut b = Proc::started(&f.url);
    let t0 = Instant::now();
    let r = body(&b.call("confirm_outcome", j(r#"{"id": "c1", "wait_seconds": 3}"#)));
    let took = t0.elapsed();
    assert_eq!(r.get("ended"), Some(&V::Bool(false)));
    assert!(took >= Duration::from_secs(3) && took < Duration::from_secs(8), "{took:?}");
    assert_eq!(f.last().path, "/api/link/confirm/c1");
    assert!(f.count() >= 3);
}

#[test]
fn timeouts_fit_the_server_and_the_hub() {
    let hub_call = 600.0;
    const { assert!(mcp::SCREEN_TIMEOUT > 20) }; // link.rs COMMAND_TIMEOUT
    const { assert!(mcp::FETCH_TIMEOUT > 300 && mcp::FETCH_TIMEOUT < 600) };
    const { assert!(mcp::WRITE_TIMEOUT < 600 && mcp::READ_TIMEOUT < 600) };
    assert!(mcp::CONFIRM_WAIT_MAX as f64 + mcp::CONFIRM_POLL + mcp::READ_TIMEOUT as f64 <= hub_call - 1.0);
}

// ------------------------------------------------------------------ the HTTP client in process
fn refused_text(r: Result<(u16, V), Fail>) -> String {
    match r {
        Err(Fail::Refused(t)) => t,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_slow_answer_says_the_action_may_have_run() {
    let f = fake();
    let slow: Handler = Arc::new(|_| {
        std::thread::sleep(Duration::from_secs(3));
        Resp { status: 200, body: Body::Json(empty()), headers: Vec::new() }
    });
    f.set("PUT", "/api/tasks/selection", slow.clone());
    f.set("GET", "/api/tags", slow);
    let c = Client::new(parse_url(&f.url).unwrap(), repo());
    let e = refused_text(c.request("PUT", "/api/tasks/selection", Some(&j(r#"{"tasks": []}"#)), 1));
    assert!(e.contains("within 1 s") && e.contains("may or may not"), "{e}");
    let e = refused_text(c.request("GET", "/api/tags", None, 1));
    assert!(e.contains("Try again"), "{e}");
}

#[test]
fn an_answer_over_the_byte_limit_is_not_read() {
    let f = fake();
    f.set("GET", "/api/tags", constant(200, V::obj([("tags", V::Arr(vec![V::Str("x".repeat(5000))]))])));
    let mut c = Client::new(parse_url(&f.url).unwrap(), repo());
    c.body_max = 1000;
    let e = refused_text(c.request("GET", "/api/tags", None, mcp::READ_TIMEOUT));
    assert!(e.contains("larger than 1000 bytes"), "{e}");
}

// ------------------------------------------------------------------ paged lists
// scenario: agent-link/Long answer is cut openly
#[test]
fn following_next_offset_through_a_list_gives_every_row_once() {
    let none = |k: &str| (k.to_string(), V::Null);
    let cases: Vec<(&str, &str, &str, &str, Vec<V>)> = vec![
        // many small rows with empty fields (what the real author list looks like): over 100 of them fit
        (
            "list_authors",
            "/api/authors",
            "authors",
            "name",
            (0..700)
                .map(|i| {
                    V::Obj(vec![
                        ("name".into(), V::Str(format!("Author{i:04} A."))),
                        none("full_name"),
                        none("orcid"),
                        none("affiliation"),
                        none("email"),
                    ])
                })
                .collect(),
        ),
        // large rows: a page of the asked size does not fit
        (
            "list_authors",
            "/api/authors",
            "authors",
            "name",
            (0..90)
                .map(|i| {
                    V::obj([("name", V::Str(format!("Author{i:04} A."))), ("affiliation", V::Str("a".repeat(3000)))])
                })
                .collect(),
        ),
        (
            "list_papers",
            "/api/papers",
            "papers",
            "folder",
            (0..300)
                .map(|i| {
                    V::obj([
                        ("folder", V::Str(format!("2000_P{i:04}"))),
                        ("key", V::Str(format!("P{i:04}"))),
                        ("title", V::Str("t".repeat(900))),
                    ])
                })
                .collect(),
        ),
        (
            "list_issues",
            "/api/issues",
            "issues",
            "id",
            (0..300)
                .map(|i| V::obj([("id", V::Str(format!("i{i:04}"))), ("title", V::Str("t".repeat(900)))]))
                .collect(),
        ),
        // one row too large by itself still counts as one row
        (
            "list_authors",
            "/api/authors",
            "authors",
            "name",
            vec![
                V::obj([("name", V::str("A A.")), ("affiliation", V::Str("a".repeat(200_000)))]),
                V::obj([("name", V::str("B B.")), ("affiliation", V::str("b"))]),
            ],
        ),
    ];
    for (tool, route, key, ident, rows) in cases {
        let f = fake();
        let errors = V::Arr(vec![V::obj([("x", V::Str("e".repeat(5000)))]); 100]);
        f.set("GET", route, constant(200, V::Obj(vec![(key.into(), V::Arr(rows.clone())), ("errors".into(), errors)])));
        let mut b = Proc::started(&f.url);
        let (mut seen, mut offset): (Vec<V>, i128) = (Vec::new(), 0);
        for _ in 0..=rows.len() {
            let r = b.call(tool, V::obj([("offset", V::Int(offset)), ("limit", V::Int(500))]));
            assert!(total_len(&r) <= mcp::RESULT_MAX);
            let v = body(&r);
            let page = v.get(key).and_then(V::as_arr).unwrap();
            assert!(v.get("shown") == Some(&V::Int(page.len() as i128)) && !page.is_empty(), "{tool}");
            assert_eq!(v.get("total"), Some(&V::Int(rows.len() as i128)));
            seen.extend(page.iter().map(|row| row.get(ident).cloned().unwrap()));
            match v.get("next_offset").and_then(V::as_int) {
                None => break,
                Some(next) => {
                    assert_eq!(next, seen.len() as i128);
                    offset = next;
                }
            }
        }
        let want: Vec<V> = rows.iter().map(|row| row.get(ident).cloned().unwrap()).collect();
        assert_eq!(seen, want, "{tool} {}", rows.len());
    }
}

// ------------------------------------------------------------------ the head of an answer, as http.client reads it
/// A server on a free loopback port that answers every request with `answer` as is, then closes.
fn raw_server(answer: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    assert_ne!(port, USER_PORT);
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut head = Vec::new();
            let mut byte = [0];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                head.push(byte[0]);
            }
            let _ = stream.write_all(&answer);
        }
    });
    format!("http://127.0.0.1:{port}")
}

fn answer(head: &str, body: &str) -> Vec<u8> {
    format!("{head}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
        .into_bytes()
}

const PAUSED: &str = r#"{"error": "the user paused the Dashboard link"}"#;

fn client(url: &str) -> Client {
    Client::new(parse_url(url).unwrap(), repo())
}

#[test]
fn interim_100_continue_answers_are_skipped_as_http_client_skips_them() {
    let continued =
        [b"HTTP/1.1 100 Continue\r\nX-A: 1\r\n\r\n".to_vec(), answer("HTTP/1.1 423 Locked\r\n", PAUSED)].concat();
    let url = raw_server(continued);
    let e = refused_text(client(&url).request("GET", "/api/tags", None, 10));
    assert!(e.contains("423") && e.contains("the user paused the Dashboard link"), "{e}");
    let mut b = Proc::started(&url);
    let r = b.call("list_tags", empty());
    assert!(is_error(&r) && text(&r).contains("the user paused the Dashboard link"), "{}", text(&r));
    // 99 of them are skipped, the 100th is one too many
    let many = |n: usize| {
        [b"HTTP/1.1 100 Continue\r\n\r\n".repeat(n), answer("HTTP/1.1 200 OK\r\n", r#"{"tags": []}"#)].concat()
    };
    let (status, value) = client(&raw_server(many(99))).request("GET", "/api/tags", None, 10).unwrap();
    assert_eq!((status, value), (200, j(r#"{"tags": []}"#)));
    let e = refused_text(client(&raw_server(many(100))).request("GET", "/api/tags", None, 10));
    assert!(e.contains("got more than 100 interim responses"), "{e}");
    // another 1xx status is the final answer, with no body (http.client reads none for a 1xx)
    let early = [b"HTTP/1.1 103 Early Hints\r\nLink: </x>\r\n\r\n".to_vec(), answer("HTTP/1.1 423 Locked\r\n", PAUSED)]
        .concat();
    assert_eq!(client(&raw_server(early)).request("GET", "/api/tags", None, 10).unwrap(), (103, V::Null));
}

#[test]
fn an_answer_head_over_http_clients_limits_is_refused() {
    let with_headers = |n: usize| {
        let extra: String = (0..n).map(|i| format!("X-H{i}: v\r\n")).collect();
        answer(&format!("HTTP/1.1 200 OK\r\n{extra}"), r#"{"tags": []}"#)
    };
    // 3 header lines of `answer` + the blank line: 96 more make the 100 lines allowed, 97 one too many
    assert!(client(&raw_server(with_headers(96))).request("GET", "/api/tags", None, 10).is_ok());
    let e = refused_text(client(&raw_server(with_headers(97))).request("GET", "/api/tags", None, 10));
    assert!(e.contains("got more than 100 headers"), "{e}");
    // a header line of 65536 bytes, its CRLF included, is read; one byte more is refused, never split
    let long = |n: usize| {
        answer(&format!("HTTP/1.1 200 OK\r\nX-Long: {}\r\n", "a".repeat(n - "X-Long: \r\n".len())), r#"{"tags": []}"#)
    };
    assert!(client(&raw_server(long(65_536))).request("GET", "/api/tags", None, 10).is_ok());
    let e = refused_text(client(&raw_server(long(65_537))).request("GET", "/api/tags", None, 10));
    assert!(e.contains("got more than 65536 bytes when reading header line"), "{e}");
    let status = format!("HTTP/1.1 200 {}\r\n", "o".repeat(70_000));
    let e = refused_text(client(&raw_server(answer(&status, "{}"))).request("GET", "/api/tags", None, 10));
    assert!(e.contains("got more than 65536 bytes when reading status line"), "{e}");
}

#[test]
fn a_url_that_is_not_unicode_is_refused_not_taken_as_unset() {
    let f = fake();
    #[cfg(windows)]
    let url = {
        use std::os::windows::ffi::OsStringExt;
        let mut wide: Vec<u16> = f.url.encode_utf16().collect();
        wide.push(0xD800); // a lone surrogate
        std::ffi::OsString::from_wide(&wide)
    };
    #[cfg(unix)]
    let url = {
        use std::os::unix::ffi::OsStringExt;
        let mut bytes = f.url.clone().into_bytes();
        bytes.push(0xFF);
        std::ffi::OsString::from_vec(bytes)
    };
    let mut b = Proc::start(Some(&url), &[]);
    b.init("2025-06-18");
    let r = b.call("list_tags", empty());
    assert!(is_error(&r) && text(&r).contains(mcp::URL_ENV) && text(&r).contains("is not accepted"), "{}", text(&r));
    assert_eq!(f.count(), 0);
}

// ------------------------------------------------------------------ the semantic tools (ADR 0012)
const OTHER: &str = "Other_2098";
const OTHER_FOLDER: &str = "2098_Other_oxygen_depletion";

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dest = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &dest);
        } else {
            std::fs::copy(e.path(), dest).unwrap();
        }
    }
}

fn add_paper(root: &std::path::Path, folder: &str, key: &str, title: &str, body: &str) {
    let dir = root.join("papers").join(folder);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("card.md"),
        format!("---\nkey: {key}\ntitle: \"{title}\"\nauthors: [Other A.]\nyear: 2098\nadded: 2026-11-23\ntags: [flash]\ntype: article\n---\n\n## One-line summary\n{body}\n"),
    )
    .unwrap();
    std::fs::write(dir.join(format!("{folder}.lite.md")), format!("<!-- page 1 -->\n\n{body}\n")).unwrap();
}

/// A temp copy of tests/fixture plus a second paper; removed on drop.
struct Base {
    dir: PathBuf,
    root: PathBuf,
}

impl Base {
    fn new(name: &str) -> Base {
        let dir = std::env::temp_dir().join(format!("merlit-mcp-semantic-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("base");
        copy_dir(&repo().join("tests").join("fixture"), &root);
        add_paper(
            &root,
            OTHER_FOLDER,
            OTHER,
            "Oxygen depletion in normal tissue",
            "Oxygen depletion in normal tissue is the proposed mechanism of sparing at ultra high dose rate.",
        );
        Base { dir, root }
    }

    /// The bridge on this base, with the fake embedder and a Dashboard URL that nobody listens on.
    fn bridge(&self) -> Proc {
        let url = format!("http://127.0.0.1:{}", free_port());
        let mut b = Proc::start_in(Some(url.as_ref()), &[("MERLIT_SEMANTIC_FAKE", "1")], Some(&self.root));
        b.init("2025-06-18");
        b
    }
}

impl Drop for Base {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn keys_of(result: &V) -> Vec<String> {
    body(result)
        .get("papers")
        .and_then(V::as_arr)
        .unwrap()
        .iter()
        .map(|p| p.get("key").and_then(V::as_str).unwrap().to_string())
        .collect()
}

// scenario: agent-link/Semantic tools run alone
#[test]
fn the_semantic_tools_work_with_the_dashboard_down_and_make_no_request_to_it() {
    let f = fake();
    let base = Base::new("down");
    let mut b = Proc::start_in(Some(f.url.as_ref()), &[("MERLIT_SEMANTIC_FAKE", "1")], Some(&base.root));
    b.init("2025-06-18");
    let mut down = base.bridge(); // its Dashboard is not there at all
    for p in [&mut b, &mut down] {
        let r = p.call(
            "search_semantic",
            js(serde_json::json!({"query": "oxygen depletion normal tissue sparing", "limit": 5})),
        );
        assert_eq!(keys_of(&r)[0], OTHER, "{}", text(&r));
        let answer = body(&r);
        let top = &answer.get("papers").and_then(V::as_arr).unwrap()[0];
        let passage = &top.get("passages").and_then(V::as_arr).unwrap()[0];
        assert_eq!(passage.get("cite").and_then(V::as_str), Some("[@Other_2098, PDF p. 1]"));
        assert_eq!(body(&r).get("hybrid"), Some(&V::Bool(false)));

        let r = p.call("search_hybrid", js(serde_json::json!({"query": "oxygen depletion"})));
        assert_eq!(keys_of(&r)[0], OTHER, "{}", text(&r));
        assert_eq!(body(&r).get("hybrid"), Some(&V::Bool(true)));
        assert_eq!(body(&r).get("reranked"), Some(&V::Bool(true)), "reranking is on by default");

        let r = p.call("search_hybrid", js(serde_json::json!({"query": "oxygen depletion", "rerank": false})));
        assert_eq!(body(&r).get("reranked"), Some(&V::Bool(false)));
        let r = p.call("search_semantic", js(serde_json::json!({"query": "oxygen depletion", "rerank": false})));
        assert_eq!(body(&r).get("reranked"), Some(&V::Bool(false)));

        let r = p.call("find_related", js(serde_json::json!({"key": KEY})));
        let related = body(&r);
        assert_eq!(related.get("key").and_then(V::as_str), Some(KEY));
        let keys = keys_of(&r);
        assert_eq!(keys, vec![OTHER.to_string()], "the paper itself is left out");
    }
    assert_eq!(f.count(), 0, "the semantic tools must not call the Dashboard: {:?}", f.requests());
    assert!(merlit_cli::semantic::cache_path(&base.root).is_file(), "the cache is built under the root");
}

#[test]
fn the_cache_is_refreshed_before_each_query() {
    let base = Base::new("refresh");
    let mut b = base.bridge();
    let r = b.call("search_semantic", js(serde_json::json!({"query": "tungsten collimator"})));
    assert!(!keys_of(&r).contains(&"Third_2097".to_string()));
    // a paper added while the bridge (and its model) runs is found by the next call
    add_paper(
        &base.root,
        "2097_Third_tungsten_collimator",
        "Third_2097",
        "A tungsten collimator",
        "A tungsten collimator shapes the electron beam.",
    );
    let r = b.call("search_semantic", js(serde_json::json!({"query": "tungsten collimator"})));
    assert_eq!(keys_of(&r)[0], "Third_2097", "{}", text(&r));
    let r = b.call("find_related", js(serde_json::json!({"key": "Third_2097"})));
    assert!(!is_error(&r), "{}", text(&r));
}

// scenario: agent-link/Search that cannot run says what to do
#[test]
fn semantic_failures_are_tool_errors_that_say_what_to_do() {
    let base = Base::new("errors");
    let mut b = base.bridge();
    let r = b.call("find_related", js(serde_json::json!({"key": "Nobody_1900"})));
    assert!(is_error(&r) && text(&r).contains("unknown paper key"), "{}", text(&r));
    for args in [
        empty(),
        j(r#"{"query": ""}"#),
        j(r#"{"query": "x", "limit": 0}"#),
        j(r#"{"query": "x", "limit": 51}"#),
        j(r#"{"query": "x", "extra": 1}"#),
    ] {
        let r = b.call("search_semantic", args);
        assert!(is_error(&r), "{}", text(&r));
    }
    // a large base with no vectors yet is not built inside a tool call
    for n in 0..30 {
        add_paper(&base.root, &format!("2090_Filler{n}_x"), &format!("Filler{n}_2090"), "Filler", "Filler text.");
    }
    let _ = std::fs::remove_dir_all(merlit_cli::semantic::cache_path(&base.root).parent().unwrap());
    let mut b = base.bridge();
    let r = b.call("search_hybrid", js(serde_json::json!({"query": "filler"})));
    assert!(is_error(&r) && text(&r).contains("merlit embed"), "{}", text(&r));
    assert!(b.alive());
    // after `merlit embed` has built it, the same call runs
    let embed = Command::new(env!("CARGO_BIN_EXE_merlit"))
        .arg("--root")
        .arg(&base.root)
        .arg("embed")
        .env("MERLIT_SEMANTIC_FAKE", "1")
        .output()
        .unwrap();
    assert!(embed.status.success(), "{}", String::from_utf8_lossy(&embed.stderr));
    let r = b.call("search_hybrid", js(serde_json::json!({"query": "oxygen depletion"})));
    assert_eq!(keys_of(&r)[0], OTHER, "{}", text(&r));
}

// scenario: agent-link/Search that cannot run says what to do
#[test]
fn with_no_data_root_the_bridge_starts_and_the_semantic_tools_say_so() {
    let cfg = std::env::temp_dir().join(format!("merlit-mcp-noconfig-{}", std::process::id()));
    let url = format!("http://127.0.0.1:{}", free_port());
    let cfg_s = cfg.to_string_lossy().into_owned();
    let mut b = Proc::start_in(
        Some(url.as_ref()),
        &[("MERLIT_SEMANTIC_FAKE", "1"), ("MERLIT_CONFIG_DIR", cfg_s.as_str())],
        None,
    );
    b.init("2025-06-18");
    let r = b.call("search_semantic", j(r#"{"query": "x"}"#));
    assert!(is_error(&r) && text(&r).contains("--data") && text(&r).contains("settings set-data"), "{}", text(&r));
    assert!(b.alive());
}

// scenario: agent-link/Search that cannot run says what to do
#[test]
fn a_root_without_papers_is_refused_by_the_semantic_tools() {
    let dir = std::env::temp_dir().join(format!("merlit-mcp-semantic-noroot-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let url = format!("http://127.0.0.1:{}", free_port());
    let mut b = Proc::start_in(Some(url.as_ref()), &[("MERLIT_SEMANTIC_FAKE", "1")], Some(&dir));
    b.init("2025-06-18");
    let r = b.call("search_semantic", j(r#"{"query": "x"}"#));
    assert!(is_error(&r) && text(&r).contains("papers/") && text(&r).contains("--data"), "{}", text(&r));
    drop(b);
    let _ = std::fs::remove_dir_all(&dir);
}
