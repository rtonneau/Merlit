//! `merlit openalex test [--json]`: is the OpenAlex API key set, and does OpenAlex accept it?
//!
//! The key is `merlit apikeys` name `openalex` (the OPENALEX_API_KEY environment variable,
//! else the OS keyring; ADR 0005), sent as the `api_key` query parameter, as the Authors fetch does.
//! `test` sends one uncached GET, never retried:
//!
//! ```text
//! key set     GET https://api.openalex.org/rate-limit?api_key=<key>: 200 is `accepted`, with the
//!             key's daily budget, what is left of it and when it resets; 401 is `rejected`.
//! no key      GET https://api.openalex.org/works?per-page=1&select=id (the rate-limit endpoint
//!             needs a key): 200 is `no_key`, with the free daily budget OpenAlex shares among every
//!             unauthenticated client of this IP address (X-RateLimit-Limit-USD and
//!             X-RateLimit-Remaining-USD headers).
//! otherwise   `failed`: another HTTP status (429: today's budget is spent), a network error or an
//!             answer that is not JSON.
//! ```
//!
//! The report is `{ok, state, key_set, key_source, status, budget_usd, remaining_usd, resets_at,
//! message}`; ok is true only for `accepted`. No message or output holds the key. Exit 0 when the
//! key is accepted, 1 otherwise; with --json the report is always printed and the exit is 0. The
//! output is what `tools/base/openalex.py` printed.

use std::io::Write;
use std::time::Duration;

use crate::apikeys::{self, Keys};
use crate::net::{self, Request, Transport};
use crate::pyjson::Value;

pub const API_ROOT: &str = "https://api.openalex.org";
/// Debug builds only: another API root (the integration tests' mock server).
pub const API_ENV: &str = "MERLIT_OPENALEX_API";
/// The same generic User-Agent as the Authors fetch.
pub const USER_AGENT: &str = "merlit/0.1";
pub const TIMEOUT: Duration = Duration::from_secs(20);

fn redact(text: &str, key: &str) -> String {
    if key.is_empty() {
        text.to_string()
    } else {
        text.replace(key, apikeys::MASK)
    }
}

/// Python's `float(value)`, None when it fails.
fn number(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) => Some(*f),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::Str(s) => header_number(Some(s)),
        _ => None,
    }
}

fn header_number(value: Option<&str>) -> Option<f64> {
    merlit_core::pytext::strip(value?).parse::<f64>().ok()
}

/// `USD 0.9999` style: at most 4 decimals, trailing zeros dropped.
fn usd(value: f64) -> String {
    let text = format!("{value:.4}");
    let text = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
    format!("USD {text}")
}

fn budget(remaining: Option<f64>, total: Option<f64>) -> String {
    match (remaining, total) {
        (Some(r), Some(t)) => format!(": {} of {} left today", usd(r), usd(t)),
        _ => String::new(),
    }
}

/// One request to OpenAlex (under `api_root`); the report of the module doc. `key` and `source`
/// ("env" or "keyring") are the API key and where it comes from ("" and None when not set).
pub fn test(key: &str, source: Option<&'static str>, transport: &dyn Transport, api_root: &str) -> Value {
    let mut ok = false;
    let mut state = "failed";
    let mut status: Option<u16> = None;
    let (mut budget_usd, mut remaining_usd, mut resets_at) = (None, None, Value::Null);
    let message: String;
    let url = if key.is_empty() {
        format!(
            "{api_root}/works?{}",
            net::urlencode(&[("per-page".into(), "1".into()), ("select".into(), "id".into())])
        )
    } else {
        format!("{api_root}/rate-limit?{}", net::urlencode(&[("api_key".into(), key.into())]))
    };
    let request = Request {
        url,
        headers: vec![("User-Agent".into(), USER_AGENT.into()), ("Accept".into(), "application/json".into())],
    };
    let report = |ok, state: &str, status: Option<u16>, budget_usd, remaining_usd, resets_at, message: String| {
        Value::obj([
            ("ok", Value::Bool(ok)),
            ("state", Value::str(state)),
            ("key_set", Value::Bool(!key.is_empty())),
            ("key_source", if key.is_empty() { Value::Null } else { Value::opt(source) }),
            ("status", status.map_or(Value::Null, |s| Value::Int(s.into()))),
            ("budget_usd", Value::num(budget_usd)),
            ("remaining_usd", Value::num(remaining_usd)),
            ("resets_at", resets_at),
            ("message", Value::str(message)),
        ])
    };
    let response = match transport.get(&request, TIMEOUT) {
        Ok(r) => r,
        Err(e) => {
            let message = redact(&format!("cannot reach OpenAlex: {e}"), key);
            return report(ok, state, status, budget_usd, remaining_usd, resets_at, message);
        }
    };
    status = Some(response.status);
    if !response.ok() {
        let code = response.status;
        let message = if code == 401 && !key.is_empty() {
            state = "rejected";
            "OpenAlex rejected the API key (HTTP 401): fetches would fail. Replace or clear the key.".to_string()
        } else if code == 429 {
            "OpenAlex refused the request (HTTP 429): today's budget is spent.".to_string()
        } else {
            redact(&format!("OpenAlex answered HTTP {code} {}", response.reason), key)
        };
        return report(ok, state, status, budget_usd, remaining_usd, resets_at, message);
    }
    let doc = match String::from_utf8(response.body.clone()).map_err(|e| e.to_string()).and_then(|t| Value::parse(&t)) {
        Ok(d) => d,
        Err(e) => {
            let message = redact(&format!("cannot reach OpenAlex: {e}"), key);
            return report(ok, state, status, budget_usd, remaining_usd, resets_at, message);
        }
    };
    if !key.is_empty() {
        let Some(limits @ Value::Obj(_)) = doc.get("rate_limit") else {
            let message = "OpenAlex answered but sent no rate_limit object".to_string();
            return report(ok, state, status, budget_usd, remaining_usd, resets_at, message);
        };
        budget_usd = number(limits.get("daily_budget_usd"));
        remaining_usd = number(limits.get("daily_remaining_usd"));
        resets_at = limits.get("resets_at").cloned().unwrap_or(Value::Null);
        ok = true;
        state = "accepted";
        let resets = if resets_at.truthy() { format!(", resets {resets_at}") } else { String::new() };
        let place = if source == Some("env") {
            format!("env var {}", apikeys::spec("openalex").expect("a known key").env)
        } else {
            "OS keyring".to_string()
        };
        message = format!("OpenAlex accepted the API key ({place}){}{resets}", budget(remaining_usd, budget_usd));
    } else {
        budget_usd = header_number(response.header("X-RateLimit-Limit-USD"));
        remaining_usd = header_number(response.header("X-RateLimit-Remaining-USD"));
        state = "no_key";
        message = format!(
            "No OpenAlex API key set: requests go unauthenticated and share a free budget with every client of this IP address{}. \
             Set a key for its own daily budget.",
            budget(remaining_usd, budget_usd)
        );
    }
    report(ok, state, status, budget_usd, remaining_usd, resets_at, message)
}

/// The text form: OK or FAILED, then the message.
pub fn text(report: &Value) -> String {
    let ok = report.get("ok").is_some_and(Value::truthy);
    let message = report.get("message").cloned().unwrap_or(Value::Null);
    format!("{}{message}", if ok { "OK " } else { "FAILED " })
}

/// `openalex test [--json]` with the key of `keys`; prints the report and returns the exit code.
pub fn run(json: bool, keys: &Keys, transport: &dyn Transport, api_root: &str, out: &mut dyn Write) -> u8 {
    let (key, source) = keys.lookup("openalex").unwrap_or_default();
    let report = test(&key, source, transport, api_root);
    let _ = writeln!(out, "{}", if json { report.dumps() } else { text(&report) });
    if json || report.get("ok").is_some_and(Value::truthy) {
        0
    } else {
        1
    }
}
