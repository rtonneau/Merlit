//! `merlit openalex test`, ported from tests/test_openalex.py (same test names without
//! `test_`): a queued fake transport (never the network or the real keyring), and the debug binary
//! against a local mock server (`the_binary_asks_the_mock_server`).

mod mock_http;

use std::collections::HashMap;
use std::process::Command;
use std::sync::Arc;

use merlit_cli::apikeys::{spec, FileVault, Keys, Vault};
use merlit_cli::openalex::{self, API_ROOT};
use merlit_cli::pyjson::Value;
use mock_http::{canned, ok, serve, status, Queue};

const KEY: &str = "s3cret-OA-key";
const RATE: &str = r#"{"api_key": "s3c...key", "rate_limit": {"daily_budget_usd": 1, "daily_used_usd": 0.0001,
    "daily_remaining_usd": 0.9999, "resets_at": "2026-11-27T00:00:00.000Z"}}"#;

fn s(v: &Value, k: &str) -> Value {
    v.get(k).cloned().unwrap_or(Value::Null)
}

// scenario: external-services/Accepted key reports the budget
#[test]
fn a_set_key_asks_the_rate_limit_endpoint_and_reports_the_budget() {
    let q = Queue::new(vec![ok(RATE, &[])]);
    let r = openalex::test(KEY, Some("keyring"), q.as_ref(), API_ROOT);
    assert_eq!(q.urls(), [format!("https://api.openalex.org/rate-limit?api_key={KEY}")]);
    assert_eq!(
        (s(&r, "ok"), s(&r, "state"), s(&r, "status"), s(&r, "key_set"), s(&r, "key_source")),
        (Value::Bool(true), Value::str("accepted"), Value::Int(200), Value::Bool(true), Value::str("keyring"))
    );
    assert_eq!(
        (s(&r, "budget_usd"), s(&r, "remaining_usd"), s(&r, "resets_at")),
        (Value::Float(1.0), Value::Float(0.9999), Value::str("2026-11-27T00:00:00.000Z"))
    );
    assert_eq!(
        s(&r, "message"),
        Value::str("OpenAlex accepted the API key (OS keyring): USD 0.9999 of USD 1 left today, resets 2026-11-27T00:00:00.000Z")
    );
    assert!(!r.dumps().contains(KEY));
    assert_eq!(
        r.dumps(),
        "{\"ok\": true, \"state\": \"accepted\", \"key_set\": true, \"key_source\": \"keyring\", \"status\": 200, \"budget_usd\": 1.0, \
         \"remaining_usd\": 0.9999, \"resets_at\": \"2026-11-27T00:00:00.000Z\", \"message\": \"OpenAlex accepted the API key (OS keyring): \
         USD 0.9999 of USD 1 left today, resets 2026-11-27T00:00:00.000Z\"}"
    );
}

#[test]
fn a_key_from_the_environment_is_named_as_such() {
    let r = openalex::test(KEY, Some("env"), Queue::new(vec![ok(RATE, &[])]).as_ref(), API_ROOT);
    assert!(s(&r, "message").to_string().contains("(env var OPENALEX_API_KEY)"));
}

// scenario: external-services/Rejected key is reported without the key
#[test]
fn a_rejected_key_is_reported_without_the_key() {
    let r = openalex::test(KEY, Some("keyring"), Queue::new(vec![status(401, &[])]).as_ref(), API_ROOT);
    assert_eq!(
        (s(&r, "ok"), s(&r, "state"), s(&r, "status")),
        (Value::Bool(false), Value::str("rejected"), Value::Int(401))
    );
    assert!(s(&r, "message").to_string().contains("rejected the API key") && !r.dumps().contains(KEY));
}

// scenario: external-services/No key reports the shared budget
#[test]
fn no_key_asks_works_unauthenticated_and_reports_the_shared_budget() {
    let headers = [("X-RateLimit-Limit-USD", "0.1"), ("X-RateLimit-Remaining-USD", "0.0999")];
    let q = Queue::new(vec![ok(r#"{"meta": {}, "results": []}"#, &headers)]);
    let r = openalex::test("", None, q.as_ref(), API_ROOT);
    assert_eq!(q.urls(), ["https://api.openalex.org/works?per-page=1&select=id"]);
    assert_eq!(
        (s(&r, "ok"), s(&r, "state"), s(&r, "key_set"), s(&r, "key_source")),
        (Value::Bool(false), Value::str("no_key"), Value::Bool(false), Value::Null)
    );
    assert_eq!((s(&r, "budget_usd"), s(&r, "remaining_usd")), (Value::Float(0.1), Value::Float(0.0999)));
    let m = s(&r, "message").to_string();
    assert!(m.contains("No OpenAlex API key set") && m.contains("USD 0.0999 of USD 0.1 left today"), "{m}");
}

#[test]
fn other_failures_are_failed_with_the_key_redacted() {
    let r = openalex::test(KEY, Some("keyring"), Queue::new(vec![status(429, &[])]).as_ref(), API_ROOT);
    assert_eq!((s(&r, "state"), s(&r, "status")), (Value::str("failed"), Value::Int(429)));
    assert!(s(&r, "message").to_string().contains("budget is spent"));
    let r = openalex::test(KEY, Some("keyring"), Queue::new(vec![Err(format!("boom {KEY}"))]).as_ref(), API_ROOT);
    assert_eq!((s(&r, "state"), s(&r, "status")), (Value::str("failed"), Value::Null));
    let m = s(&r, "message").to_string();
    assert!(!m.contains(KEY) && m.contains("cannot reach OpenAlex"), "{m}");
    let r = openalex::test(
        KEY,
        Some("keyring"),
        Queue::new(vec![ok(r#"["not", "an", "object"]"#, &[])]).as_ref(),
        API_ROOT,
    );
    assert_eq!((s(&r, "ok"), s(&r, "state")), (Value::Bool(false), Value::str("failed")));
    assert!(s(&r, "message").to_string().contains("no rate_limit"));
}

fn keys(env: &[(&str, &str)], keyring: Option<&str>) -> Keys {
    let dir =
        std::env::temp_dir().join(format!("merlit-openalex-keys-{}-{}", std::process::id(), keyring.unwrap_or("none")));
    let _ = std::fs::remove_dir_all(&dir);
    let vault = FileVault::new(dir.join("k.json"));
    if let Some(k) = keyring {
        vault.write_own(spec("openalex").unwrap(), k).unwrap();
    }
    let env: HashMap<String, String> = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    Keys::new(Arc::new(vault), Arc::new(move |n| env.get(n).cloned()))
}

#[test]
fn the_cli_prints_json_and_exits_0_or_text_and_exits_by_ok() {
    let mut out = Vec::new();
    let code = openalex::run(
        true,
        &keys(&[], None),
        Queue::new(vec![ok(r#"{"results": []}"#, &[])]).as_ref(),
        API_ROOT,
        &mut out,
    );
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert!(code == 0 && v["state"] == "no_key");
    let mut out = Vec::new();
    let code = openalex::run(
        false,
        &keys(&[], None),
        Queue::new(vec![ok(r#"{"results": []}"#, &[])]).as_ref(),
        API_ROOT,
        &mut out,
    );
    assert!(code == 1 && String::from_utf8(out).unwrap().starts_with("FAILED No OpenAlex API key set"));
    let mut out = Vec::new();
    let code =
        openalex::run(false, &keys(&[], Some(KEY)), Queue::new(vec![ok(RATE, &[])]).as_ref(), API_ROOT, &mut out);
    assert!(code == 0 && String::from_utf8(out).unwrap().starts_with("OK OpenAlex accepted"));
}

#[cfg(debug_assertions)]
#[test]
fn the_binary_asks_the_mock_server() {
    let dir = std::env::temp_dir().join(format!("merlit-openalex-bin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let server = serve(vec![canned(200, &[], RATE)]);
    let out = Command::new(env!("CARGO_BIN_EXE_merlit"))
        .args(["openalex", "test"])
        .env("MERLIT_TEST_KEYRING", dir.join("k.json"))
        .env("MERLIT_OPENALEX_API", &server.root)
        .env("OPENALEX_API_KEY", KEY)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "OK OpenAlex accepted the API key (env var OPENALEX_API_KEY): USD 0.9999 of USD 1 left today, resets 2026-11-27T00:00:00.000Z\n"
    );
    let got = server.received.lock().unwrap()[0].clone();
    assert_eq!(got.line, format!("GET /rate-limit?api_key={KEY} HTTP/1.1"));
    assert_eq!(got.header("user-agent"), Some("merlit/0.1"));
}
