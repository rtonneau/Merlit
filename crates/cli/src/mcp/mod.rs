//! `literarthur mcp`: the Dashboard link's MCP bridge (ADR 0008), formerly
//! `tools/base/dashboard_mcp.py`. A stdio MCP server whose tools call the local Dashboard server, so
//! that an agent can see and move the user's open Dashboard tab, search and read the base, make the
//! changes that apply at once, and ask for the Confirm requests that run only after the user's click
//! in the tab.
//!
//! It is meant to be started by an MCP client (mcp-hub on this machine). It speaks newline-delimited
//! JSON-RPC 2.0 on stdin and stdout, UTF-8 whatever the console code page, and writes nothing else on
//! stdout (log lines go to stderr). It does not depend on the current directory. The server name,
//! version, instructions, the first 40 of the 43 tools (names, descriptions, input schemas, in order)
//! and every answer and error text of those are those of dashboard_mcp.py; the protocol loop is written
//! by hand (no MCP SDK), so that the bytes on stdout stay the same. The last three tools
//! (`search_semantic`, `search_hybrid`, `find_related`, in `semantic.rs`) are the exception of
//! ADR 0012: they run the embedding model in this process and never call the Dashboard.
//!
//! Environment: `LITERARTHUR_DASHBOARD_URL`, the Dashboard server (default http://127.0.0.1:7878).
//! Only a loopback URL is accepted: http, host 127.0.0.1 or localhost (the server listens on
//! 127.0.0.1 only, so [::1] is refused), an explicit port, no user, path, query or fragment.
//! localhost is connected to as 127.0.0.1 (never resolved).
//!
//! Every request carries the header `X-LiterArthur-Agent: 1` and the Host header the server's guard
//! expects. Requests go straight to the loopback address: no proxy from the environment, and a
//! redirect is reported, never followed. A refusal of the server (paused, no tab, needs a Confirm
//! request, ...) is returned as an error result with the server's own reason. With the server down
//! every tool says how to start it (naming the checkout this binary was built from and the Data root:
//! `--data`, else `LITERARTHUR_DATA`, else the User config).
//!
//! What the tools may do is limited by the server (dashboard/src/link.rs, `agent_rule`); the bridge
//! offers no tool for settings, API keys, uploading or removing PDFs, or answering a Confirm request.
//! This is not a security boundary: any local program can call the server. The bridge holds no API
//! key and logs none.

pub mod http;
pub mod render;
pub mod semantic;
pub mod tools;

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::pyjson::Value as V;
pub use tools::Bridge;

pub const NAME: &str = "literarthur-dashboard";
pub const VERSION: &str = "1.0.0";
pub const PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

pub const URL_ENV: &str = "LITERARTHUR_DASHBOARD_URL";
pub const DEFAULT_URL: &str = "http://127.0.0.1:7878";
pub const AGENT_HEADER: &str = "X-LiterArthur-Agent";

// Seconds. The server's screen commands give up after 20 s (link.rs COMMAND_TIMEOUT); an Author fetch
// asks outside services (20 s per request) and has no limit of its own; mcp-hub gives a call 600 s.
pub const CONNECT_TIMEOUT: u64 = 5;
pub const READ_TIMEOUT: u64 = 60;
pub const SCREEN_TIMEOUT: u64 = 45;
pub const WRITE_TIMEOUT: u64 = 300;
pub const FETCH_TIMEOUT: u64 = 540;
pub const CONFIRM_WAIT_MAX: u64 = 300;
pub const CONFIRM_POLL: f64 = 1.5;

/// The largest answer read from the server, in bytes.
pub const BODY_MAX: usize = 32 * 1024 * 1024;
/// Longest tool result, in characters, all content items together: Claude Code cuts an MCP answer at
/// about 25k tokens by default.
pub const RESULT_MAX: usize = 60_000;
pub const TEXT_CHARS_DEFAULT: usize = 20_000;
pub const TEXT_CHARS_MAX: usize = 40_000;
/// Longest error text of the server kept in an error result.
pub const ERROR_MAX: usize = 4_000;

/// Why a tool failed: `Refused` is the tool's error result as is (a bad argument, the server's
/// refusal, the server down); `Bug` is reported as `<tool> failed in the bridge: <text>` (an answer
/// of an unexpected shape).
#[derive(Debug)]
pub enum Fail {
    Refused(String),
    Bug(String),
}

pub type R<T> = Result<T, Fail>;

/// A line on stderr.
pub fn log(msg: &str) {
    eprintln!("literarthur mcp: {msg}");
}

/// The text of a caught panic.
pub fn panic_text(p: &(dyn std::any::Any + Send)) -> String {
    p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_else(|| "a panic".into())
}

/// The software checkout this binary was built from, which the start hint names.
pub fn built_repo() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest.parent().and_then(|p| p.parent()).map(PathBuf::from).unwrap_or(manifest)
}

/// How a line's message is handled: `Server::handle` (tests put another one in).
pub type Handle = fn(&Server, V);

/// The stdio side: reads JSON-RPC lines, answers each on one line. `tools/call` runs in its own
/// thread, so a waiting tool never blocks the others; the rest is answered in order.
#[derive(Clone)]
pub struct Server {
    pub bridge: Arc<Bridge>,
    out: Arc<Mutex<Box<dyn Write + Send>>>,
}

fn error(rid: V, code: i128, message: &str) -> V {
    V::obj([
        ("jsonrpc", V::str("2.0")),
        ("id", rid),
        ("error", V::obj([("code", V::Int(code)), ("message", V::str(message))])),
    ])
}

impl Server {
    pub fn new(bridge: Bridge, out: Box<dyn Write + Send>) -> Server {
        Server { bridge: Arc::new(bridge), out: Arc::new(Mutex::new(out)) }
    }

    /// Writes one message (compact JSON, UTF-8) and a newline, whole, then flushes.
    pub fn send(&self, msg: &V) -> std::io::Result<()> {
        let mut data = msg.dumps_compact().into_bytes();
        data.push(b'\n');
        let mut out = self.out.lock().unwrap_or_else(|e| e.into_inner());
        out.write_all(&data)?;
        out.flush()
    }

    fn send_logged(&self, msg: &V) {
        if let Err(e) = self.send(msg) {
            log(&format!("cannot answer: {e}"));
        }
    }

    /// Answers one request (a notification gets no answer).
    pub fn handle(&self, msg: V) {
        let Some(mut rid) = msg.get("id").cloned() else { return };
        let mut method = msg.get("method").cloned();
        let params = match msg.get("params") {
            Some(p) if p.truthy() => p.clone(),
            _ => V::Obj(Vec::new()),
        };
        if !matches!(rid, V::Null | V::Str(_) | V::Int(_) | V::Float(_)) {
            rid = V::Null; // JSON-RPC ids are strings or numbers
            method = None;
        }
        let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.answer(&rid, method.as_ref(), &params)));
        match answer {
            Ok(msg) => self.send_logged(&msg),
            Err(p) => {
                let text = panic_text(&*p);
                log(&format!("request {} failed: {text}", render::py_repr(&rid)));
                self.send_logged(&error(rid, -32603, &render::cut(&text, ERROR_MAX)));
            }
        }
    }

    fn answer(&self, rid: &V, method: Option<&V>, params: &V) -> V {
        let (Some(V::Str(method)), V::Obj(_)) = (method, params) else {
            return error(rid.clone(), -32600, "invalid request");
        };
        let result = match method.as_str() {
            "initialize" => {
                let asked = params.get("protocolVersion").and_then(V::as_str).filter(|v| PROTOCOL_VERSIONS.contains(v));
                V::obj([
                    ("protocolVersion", V::str(asked.unwrap_or(PROTOCOL_VERSIONS[0]))),
                    ("capabilities", V::obj([("tools", V::obj([("listChanged", V::Bool(false))]))])),
                    ("serverInfo", V::obj([("name", V::str(NAME)), ("version", V::str(VERSION))])),
                    ("instructions", V::Str(self.bridge.instructions())),
                ])
            }
            "ping" => V::Obj(Vec::new()),
            "tools/list" => V::obj([("tools", self.bridge.list_tools())]),
            "tools/call" => match (params.get("arguments"), params.get("name")) {
                (Some(args), _) if !matches!(args, V::Obj(_) | V::Null) => render::failed("arguments: want an object"),
                (_, Some(name @ (V::Arr(_) | V::Obj(_)))) => {
                    // Python's `dict.get` of an unhashable name
                    let kind = render::pytype(name);
                    let text = format!("cannot use '{kind}' as a dict key (unhashable type: '{kind}')");
                    return error(rid.clone(), -32603, &text);
                }
                (args, name) => {
                    let args = args.filter(|a| !matches!(a, V::Null));
                    self.bridge.call(name.unwrap_or(&V::Null), args)
                }
            },
            other => return error(rid.clone(), -32601, &format!("method not found: {other}")),
        };
        V::obj([("jsonrpc", V::str("2.0")), ("id", rid.clone()), ("result", result)])
    }

    /// Reads `input` to its end, one message per line, with `Server::handle`.
    pub fn run(&self, input: impl BufRead) {
        self.run_with(input, Server::handle);
    }

    /// Reads `input` to its end; one bad line, or a bug, never ends the loop.
    pub fn run_with(&self, mut input: impl BufRead, handle: Handle) {
        let mut raw = Vec::new();
        loop {
            raw.clear();
            match input.read_until(b'\n', &mut raw) {
                Ok(0) => return,
                Ok(_) => {}
                Err(e) => {
                    log(&format!("cannot read stdin: {e}"));
                    return;
                }
            }
            let line = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.line(&raw, handle)));
            if let Err(p) = line {
                log(&format!("line not handled: {}", panic_text(&*p)));
            }
        }
    }

    fn line(&self, raw: &[u8], handle: Handle) {
        let line = raw.trim_ascii();
        if line.is_empty() {
            return;
        }
        let msg = match std::str::from_utf8(line).ok().map(V::parse) {
            Some(Ok(msg)) => msg,
            _ => return self.send_logged(&error(V::Null, -32700, "parse error")),
        };
        if !matches!(msg, V::Obj(_)) {
            return self.send_logged(&error(V::Null, -32600, "invalid request"));
        }
        if matches!(msg.get("method"), Some(V::Str(m)) if m == "tools/call") {
            let server = self.clone();
            std::thread::spawn(move || {
                if let Err(p) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handle(&server, msg))) {
                    log(&format!("line not handled: {}", panic_text(&*p)));
                }
            });
        } else {
            handle(self, msg);
        }
    }
}

/// `literarthur mcp`: serves stdin and stdout until stdin ends. `repo` is the Data root of the semantic tools (None: they
/// answer the missing-root error) and the start
/// hint.
pub fn serve(repo: Option<PathBuf>) {
    // A value that is not Unicode is a URL like any other, and refused (a lone surrogate or byte is
    // read as U+FFFD, which no part of an accepted URL can hold); only an absent variable means the
    // default.
    let raw = std::env::var_os(URL_ENV);
    let url = raw.as_ref().map(|v| v.to_string_lossy().into_owned());
    let mut bridge = Bridge::new(url.as_deref(), repo);
    if raw.as_ref().is_some_and(|v| v.to_str().is_none()) && bridge.url_error.is_none() {
        bridge.target = None;
        bridge.url_error = Some(format!("{URL_ENV} is not accepted: it is not valid Unicode. Give a loopback URL such as {DEFAULT_URL}."));
    }
    if let Some(e) = &bridge.url_error {
        log(e);
    }
    let server = Server::new(bridge, Box::new(std::io::stdout()));
    server.run(std::io::stdin().lock());
}
