//! `merlit crossref`: the shared Crossref client, ported from tests/test_crossref.py. A queued
//! fake transport, a fake clock and a file standing in for the keyring (never the network or the
//! real keyring); the binary runs against a local mock server (`mock_http::serve`).
//!
//! Python test → Rust test: each `test_<name>` of test_crossref.py is `<name>` here, except
//! `test_status_and_repr_never_hold_the_key` (`status_and_debug_never_hold_the_key`) and
//! `test_cli_usage_errors_exit_2` (`the_binary_refuses_bad_usage_with_exit_2`). New:
//! `a_cache_entry_written_by_crossref_py_is_read`, `the_binary_asks_the_mock_server_with_the_documented_headers`,
//! `the_binary_prints_status_and_exits_3_for_an_unknown_doi`.

mod mock_http;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Output, Stdio};
use std::sync::{Arc, Mutex};

use merlit_cli::apikeys::{spec, FileVault, Keys, Vault};
use merlit_cli::crossref::{self, Client, Command, Context, ErrorKind};
use merlit_cli::pyjson::Value;
use mock_http::{canned, ok, serve, status, FakeClock, Queue};

const MACHINE: &str = "TESTPC";
const DOI: &str = "10.1000/xyz(1)";
const DAY: f64 = 24.0 * 3600.0;

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("merlit-crossref-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The keys of a test: a keyring file under `root` (with `keyring` as the Crossref key when given)
/// and only the environment variables `env`.
fn keys(root: &Path, keyring: Option<&str>, env: &[(&str, &str)]) -> Keys {
    let vault = FileVault::new(root.join("test-keyring.json"));
    if let Some(k) = keyring {
        vault.write_own(spec("crossref").unwrap(), k).unwrap();
    }
    let env: HashMap<String, String> = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    Keys::new(Arc::new(vault), Arc::new(move |n| env.get(n).cloned()))
}

fn set_mailto(root: &Path, machine: &str, value: &str) {
    let d = root.join("env").join(machine);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("settings.toml"), format!("crossref_mailto = {}\n", serde_json::json!(value))).unwrap();
}

fn work_doc(doi: &str, title: &str) -> String {
    let refs: Vec<serde_json::Value> = (0..50).map(|i| serde_json::json!({ "key": format!("r{i}") })).collect();
    serde_json::json!({ "status": "ok", "message": {
        "DOI": doi, "title": [title],
        "author": [{"family": "Cui", "given": "J.", "sequence": "first", "ORCID": "http://orcid.org/0000-0002-1825-0097"}],
        "issued": {"date-parts": [[2020, 5]]}, "container-title": ["J. Test"], "volume": "12", "issue": "3",
        "page": "1-9", "publisher": "Pub", "URL": format!("https://doi.org/{doi}"), "type": "journal-article",
        "reference": refs } })
    .to_string()
}

fn work(doi: &str) -> String {
    work_doc(doi, "A title")
}

type Warnings = Arc<Mutex<Vec<String>>>;

fn access(root: &Path, keys: &Keys) -> (crossref::Access, Warnings) {
    let w: Warnings = Arc::default();
    let sink = w.clone();
    (crossref::access(root, MACHINE, keys, &mut |m| sink.lock().unwrap().push(m)), w)
}

/// A client of this machine's access (TESTPC), the queue and the clock; its warnings are collected.
fn make(root: &Path, keys: &Keys, queue: &Arc<Queue>, clock: &Arc<FakeClock>, cache: bool) -> (Client, Warnings) {
    let (config, w) = access(root, keys);
    let sink = w.clone();
    let client =
        Client::new(root, config, cache, queue.clone(), clock.clone(), Box::new(move |m| sink.lock().unwrap().push(m)));
    (client, w)
}

fn client(root: &Path, keys: &Keys, queue: &Arc<Queue>) -> Client {
    make(root, keys, queue, &FakeClock::new(), true).0
}

fn s(v: &Value, k: &str) -> Value {
    v.get(k).cloned().unwrap_or(Value::Null)
}

// ---- access: which pool ----

// scenario: external-services/Public when nothing is set
#[test]
fn public_when_nothing_is_set() {
    let root = tmp("public");
    let (a, w) = access(&root, &keys(&root, None, &[]));
    assert_eq!(a.mode(), crossref::Mode::Public);
    assert!(w.lock().unwrap().is_empty());
    let st = a.status();
    assert_eq!((s(&st, "mode"), s(&st, "label")), (Value::str("public"), Value::str("Public")));
    assert_eq!(
        (s(&st, "mailto"), s(&st, "key_set"), s(&st, "key_source")),
        (Value::Null, Value::Bool(false), Value::Null)
    );
    assert_eq!(
        (s(&st, "mailto_env"), s(&st, "key_env")),
        (Value::str("CROSSREF_MAILTO"), Value::str("CROSSREF_PLUS_TOKEN"))
    );
}

// scenario: external-services/Polite from the machine settings
#[test]
fn polite_from_the_machine_settings() {
    let root = tmp("polite");
    set_mailto(&root, MACHINE, "me@example.org");
    let (a, _) = access(&root, &keys(&root, None, &[]));
    assert_eq!(
        (a.mode(), a.mailto.as_str(), a.mailto_source),
        (crossref::Mode::Polite, "me@example.org", Some("settings"))
    );
}

// scenario: external-services/Environment e-mail beats the settings
#[test]
fn env_mailto_beats_the_settings() {
    let root = tmp("envmail");
    set_mailto(&root, MACHINE, "file@example.org");
    let (a, _) = access(&root, &keys(&root, None, &[("CROSSREF_MAILTO", " env@example.org ")]));
    assert_eq!((a.mailto.as_str(), a.mailto_source), ("env@example.org", Some("env")));
}

// scenario: external-services/Key gives Plus and keeps the e-mail
#[test]
fn key_gives_plus_and_keeps_the_mailto() {
    let root = tmp("plus");
    set_mailto(&root, MACHINE, "me@example.org");
    let (a, _) = access(&root, &keys(&root, Some("kr-key"), &[]));
    assert_eq!((a.mode(), a.key_source, a.mailto.as_str()), (crossref::Mode::Plus, Some("keyring"), "me@example.org"));
}

#[test]
fn key_env_beats_the_keyring() {
    let root = tmp("keyenv");
    let k = keys(&root, Some("kr-key"), &[("CROSSREF_PLUS_TOKEN", "env-key")]);
    let q = Queue::new(vec![ok(&work(DOI), &[])]);
    let mut c = client(&root, &k, &q);
    assert_eq!(c.config().key_source, Some("env"));
    c.work(DOI, true).unwrap();
    assert_eq!(q.header(0, "crossref-api-key").as_deref(), Some("Bearer env-key"));
}

// scenario: external-services/Malformed e-mail is ignored with one warning
#[test]
fn a_malformed_mailto_is_ignored_with_one_warning() {
    for place in ["env", "settings"] {
        let root = tmp(&format!("badmail-{place}"));
        let bad = "not-an-address";
        let k = if place == "env" {
            keys(&root, None, &[("CROSSREF_MAILTO", bad)])
        } else {
            set_mailto(&root, MACHINE, bad);
            keys(&root, None, &[])
        };
        let (a, w) = access(&root, &k);
        let w = w.lock().unwrap().clone();
        assert_eq!((a.mode(), a.mailto.as_str()), (crossref::Mode::Public, ""));
        assert!(w.len() == 1 && !w[0].contains(bad), "{w:?}");
        assert_eq!(s(&a.status(), "warnings"), Value::Arr(w.iter().map(Value::str).collect()));
    }
}

// scenario: external-services/Malformed e-mail is ignored with one warning
#[test]
fn a_malformed_env_mailto_falls_back_to_the_settings() {
    let root = tmp("badenv");
    set_mailto(&root, MACHINE, "file@example.org");
    let (a, w) = access(&root, &keys(&root, None, &[("CROSSREF_MAILTO", "nope")]));
    assert_eq!((a.mailto.as_str(), a.mailto_source), ("file@example.org", Some("settings")));
    assert_eq!(w.lock().unwrap().len(), 1);
}

// scenario: external-services/Status names the pool and no secret
#[test]
fn status_and_debug_never_hold_the_key() {
    let root = tmp("nokey");
    let (a, _) = access(&root, &keys(&root, Some("secret-key-123"), &[]));
    assert!(!a.status().dumps().contains("secret-key-123") && !format!("{a:?}").contains("secret-key-123"));
}

// ---- requests ----

// scenario: external-services/Public when nothing is set
#[test]
fn public_requests_carry_no_mailto_and_no_key() {
    let root = tmp("pubreq");
    let q = Queue::new(vec![ok(&work(DOI), &[])]);
    client(&root, &keys(&root, None, &[]), &q).work(DOI, true).unwrap();
    assert_eq!(q.urls(), ["https://api.crossref.org/works/10.1000/xyz(1)"]);
    assert_eq!(q.header(0, "user-agent").as_deref(), Some("Merlit/0.1"));
    assert!(q.header(0, "crossref-api-key").is_none() && q.header(0, "crossref-plus-api-token").is_none());
}

// scenario: external-services/Polite from the machine settings
#[test]
fn mailto_is_url_encoded_on_every_request() {
    let root = tmp("encoded");
    set_mailto(&root, MACHINE, "a+b@x.org");
    let q = Queue::new(vec![ok(&work(DOI), &[]), ok(r#"{"message": {"items": []}}"#, &[])]);
    let mut c = client(&root, &keys(&root, None, &[]), &q);
    c.work(DOI, true).unwrap();
    c.search("Radiolysis of water & PFAS", 2, None, true).unwrap();
    let urls = q.urls();
    assert_eq!(urls[0], "https://api.crossref.org/works/10.1000/xyz(1)?mailto=a%2Bb%40x.org");
    assert!(
        urls[1].starts_with("https://api.crossref.org/works?query.bibliographic=Radiolysis+of+water+%26+PFAS&rows=2")
    );
    assert!(urls[1].ends_with("&mailto=a%2Bb%40x.org"));
    assert_eq!(q.header(0, "user-agent").as_deref(), Some("Merlit/0.1 (mailto:a+b@x.org)"));
}

// scenario: external-services/Key gives Plus and keeps the e-mail
#[test]
fn plus_sends_the_documented_header() {
    let root = tmp("plushdr");
    let q = Queue::new(vec![ok(&work(DOI), &[])]);
    client(&root, &keys(&root, Some("k1"), &[]), &q).work(DOI, true).unwrap();
    assert_eq!(q.header(0, "crossref-api-key").as_deref(), Some("Bearer k1"));
    assert!(q.header(0, "crossref-plus-api-token").is_none());
}

// scenario: external-services/Rejected key falls back once
#[test]
fn a_rejected_key_falls_back_once_with_one_warning() {
    let root = tmp("rejected");
    set_mailto(&root, MACHINE, "me@example.org");
    let q = Queue::new(vec![status(401, &[]), ok(&work(DOI), &[]), ok(&work("10.1/b"), &[])]);
    let (mut c, w) = make(&root, &keys(&root, Some("bad-key"), &[]), &q, &FakeClock::new(), true);
    assert_eq!(s(&c.work(DOI, true).unwrap(), "DOI"), Value::str(DOI));
    c.work("10.1/b", true).unwrap();
    let with_key: Vec<bool> = (0..3).map(|i| q.header(i, "crossref-api-key").is_some()).collect();
    assert_eq!(with_key, [true, false, false]);
    assert!(q.urls().iter().all(|u| u.contains("mailto=")));
    assert!(c.mode() == crossref::Mode::Polite && c.key_rejected);
    let w = w.lock().unwrap();
    assert!(w.len() == 1 && w[0].contains("401") && !w[0].contains("bad-key"), "{w:?}");
}

// scenario: external-services/Rejected key falls back once
#[test]
fn a_401_without_a_key_is_an_error() {
    let root = tmp("401");
    let q = Queue::new(vec![status(401, &[])]);
    let e = client(&root, &keys(&root, None, &[]), &q).work(DOI, true).unwrap_err();
    assert_eq!(e.status, Some(401));
}

// scenario: external-services/Rate limit is retried with backoff
#[test]
fn backs_off_exponentially_on_429_and_gives_up() {
    let root = tmp("429");
    let clock = FakeClock::new();
    let q = Queue::new((0..5).map(|_| status(429, &[])).collect());
    let e = make(&root, &keys(&root, None, &[]), &q, &clock, true).0.work(DOI, true).unwrap_err();
    assert_eq!(e.kind, ErrorKind::RateLimited);
    assert_eq!((q.count(), clock.slept()), (5, vec![1.0, 2.0, 4.0, 8.0]));
}

// scenario: external-services/Rate limit is retried with backoff
#[test]
fn retry_after_is_honoured_and_capped() {
    let root = tmp("retryafter");
    let clock = FakeClock::new();
    let q = Queue::new(vec![
        status(429, &[("Retry-After", "3")]),
        status(429, &[("Retry-After", "120")]),
        ok(&work(DOI), &[]),
    ]);
    let mut c = make(&root, &keys(&root, None, &[]), &q, &clock, true).0;
    assert_eq!(s(&c.work(DOI, true).unwrap(), "DOI"), Value::str(DOI));
    assert_eq!(clock.slept(), [3.0, 60.0]);
}

// scenario: external-services/Rate limit is retried with backoff
#[test]
fn retries_503_then_an_error() {
    let root = tmp("503");
    let q = Queue::new((0..5).map(|_| status(503, &[])).collect());
    let e = client(&root, &keys(&root, None, &[]), &q).work(DOI, true).unwrap_err();
    assert_eq!((e.status, e.kind), (Some(503), ErrorKind::Other));
}

#[test]
fn other_errors_are_not_retried() {
    let root = tmp("500");
    let q = Queue::new(vec![status(500, &[])]);
    let e = client(&root, &keys(&root, None, &[]), &q).work(DOI, true).unwrap_err();
    assert_eq!((e.status, q.count()), (Some(500), 1));
}

#[test]
fn a_404_is_not_found() {
    let root = tmp("404");
    let q = Queue::new(vec![status(404, &[])]);
    let e = client(&root, &keys(&root, None, &[]), &q).bibtex(DOI, true).unwrap_err();
    assert_eq!(e.kind, ErrorKind::NotFound);
}

// scenario: external-services/Pacing follows the limits Crossref reports
#[test]
fn pacing_follows_the_rate_limit_headers() {
    let root = tmp("pacing");
    let clock = FakeClock::new();
    let limits = [("x-rate-limit-limit", "10"), ("x-rate-limit-interval", "1s"), ("x-api-pool", "polite-single")];
    let q = Queue::new(vec![ok(&work(DOI), &limits), ok(&work("10.1/b"), &limits)]);
    let mut c = make(&root, &keys(&root, None, &[]), &q, &clock, true).0;
    c.work(DOI, true).unwrap();
    c.work("10.1/b", true).unwrap();
    assert_eq!(clock.slept(), [0.1]);
    let last = c.last.clone().unwrap();
    assert_eq!(
        (last.pool.as_deref(), last.rate_limit.as_deref(), last.interval.as_deref(), last.concurrency),
        (Some("polite-single"), Some("10"), Some("1s"), None)
    );
}

// scenario: external-services/Pacing follows the limits Crossref reports
#[test]
fn public_limits_apply_before_any_header() {
    let root = tmp("publimits");
    let clock = FakeClock::new();
    let q = Queue::new(vec![ok(&work(DOI), &[]), ok(&work("10.1/b"), &[]), ok(r#"{"message": {"items": []}}"#, &[])]);
    let mut c = make(&root, &keys(&root, None, &[]), &q, &clock, true).0;
    c.work(DOI, true).unwrap();
    c.work("10.1/b", true).unwrap();
    c.search("title", 3, None, true).unwrap();
    assert_eq!(clock.slept(), [0.2, 1.0]); // 5/s for a DOI lookup, 1/s for a query
}

// ---- cache ----

fn cache_files(root: &Path) -> Vec<PathBuf> {
    match std::fs::read_dir(crossref::cache_dir(root)) {
        Ok(d) => d.map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect(),
        Err(_) => vec![],
    }
}

// scenario: external-services/Cached answer skips the network
#[test]
fn a_cached_answer_skips_the_network() {
    let root = tmp("cached");
    set_mailto(&root, MACHINE, "me@example.org");
    let q = Queue::new(vec![ok(&work(DOI), &[])]);
    let mut c = client(&root, &keys(&root, None, &[]), &q);
    assert_eq!(c.work(DOI, true).unwrap(), c.work(DOI, true).unwrap());
    assert_eq!(q.count(), 1);
    let files = cache_files(&root);
    assert!(files.len() == 1 && !std::fs::read_to_string(&files[0]).unwrap().contains("me@example.org"));
}

// scenario: external-services/Cached answer skips the network
#[test]
fn the_cache_key_ignores_the_mailto() {
    let root = tmp("cachemail");
    client(&root, &keys(&root, None, &[]), &Queue::new(vec![ok(&work(DOI), &[])])).work(DOI, true).unwrap(); // public
    let q = Queue::new(vec![]);
    let mut c = client(&root, &keys(&root, None, &[("CROSSREF_MAILTO", "me@example.org")]), &q);
    assert_eq!(s(&c.work(DOI, true).unwrap(), "DOI"), Value::str(DOI));
    assert_eq!(q.count(), 0);
}

// scenario: external-services/Cache expires and can be bypassed
#[test]
fn the_cache_expires_after_30_days() {
    let root = tmp("expires");
    let clock = FakeClock::new();
    let q = Queue::new(vec![ok(&work(DOI), &[]), ok(&work_doc(DOI, "New"), &[])]);
    let mut c = make(&root, &keys(&root, None, &[]), &q, &clock, true).0;
    c.work(DOI, true).unwrap();
    clock.advance_wall(29.0 * DAY);
    assert_eq!(s(&c.work(DOI, true).unwrap(), "title"), Value::Arr(vec![Value::str("A title")]));
    clock.advance_wall(2.0 * DAY);
    assert_eq!(s(&c.work(DOI, true).unwrap(), "title"), Value::Arr(vec![Value::str("New")]));
    assert_eq!(q.count(), 2);
}

// scenario: external-services/Cache expires and can be bypassed
#[test]
fn no_cache_bypasses_it() {
    let root = tmp("nocache");
    let k = keys(&root, None, &[]);
    let q = Queue::new(vec![ok(&work(DOI), &[]), ok(&work(DOI), &[])]);
    let mut c = make(&root, &k, &q, &FakeClock::new(), false).0;
    c.work(DOI, true).unwrap();
    c.work(DOI, true).unwrap();
    assert!(q.count() == 2 && !crossref::cache_dir(&root).exists());
    let q = Queue::new(vec![ok(&work(DOI), &[]), ok(&work(DOI), &[])]);
    let mut c = client(&root, &k, &q);
    c.work(DOI, false).unwrap();
    c.work(DOI, false).unwrap();
    assert_eq!(q.count(), 2);
}

// scenario: external-services/Only successful answers are cached
#[test]
fn only_200_answers_are_cached() {
    let root = tmp("only200");
    let q = Queue::new(vec![status(404, &[]), status(404, &[])]);
    let mut c = client(&root, &keys(&root, None, &[]), &q);
    for _ in 0..2 {
        assert_eq!(c.work(DOI, true).unwrap_err().kind, ErrorKind::NotFound);
    }
    assert_eq!(q.count(), 2);
}

// scenario: external-services/Format is part of the cache key
#[test]
fn accept_is_part_of_the_cache_key() {
    let root = tmp("accept");
    let q = Queue::new(vec![ok(&work(DOI), &[]), ok("@article{x, title={A}}", &[])]);
    let mut c = client(&root, &keys(&root, None, &[]), &q);
    c.work(DOI, true).unwrap();
    assert_eq!(c.bibtex(DOI, true).unwrap(), "@article{x, title={A}}");
    assert_eq!(q.header(1, "accept").as_deref(), Some("application/x-bibtex"));
    assert!(q.urls()[1].ends_with("/works/10.1000/xyz(1)/transform/application/x-bibtex"));
}

// scenario: external-services/Connection test checks the pool
#[test]
fn the_connection_test_never_uses_the_cache() {
    let root = tmp("testnocache");
    let q = Queue::new(vec![ok("{}", &[("x-api-pool", "public-list")]), ok("{}", &[("x-api-pool", "public-list")])]);
    let mut c = client(&root, &keys(&root, None, &[]), &q);
    c.test();
    c.test();
    assert!(q.count() == 2 && !crossref::cache_dir(&root).exists());
}

/// An entry as the former tools/base/crossref.py wrote it (sha256 of "<accept>\n<url>", compact JSON with a
/// float time stamp) is a cache hit: the two share the cache folder.
#[test]
fn a_cache_entry_written_by_crossref_py_is_read() {
    let root = tmp("pyentry");
    let url = "https://api.crossref.org/works/10.1000/xyz(1)";
    let accept = "application/json";
    let body = work(DOI);
    let digest = {
        use sha2::Digest;
        sha2::Sha256::digest(format!("{accept}\n{url}").as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    };
    let dir = crossref::cache_dir(&root);
    std::fs::create_dir_all(&dir).unwrap();
    let entry = Value::obj([
        ("url", Value::str(url)),
        ("accept", Value::str(accept)),
        ("fetched", Value::Float(1_800_000_000.123_456_7)),
        ("body", Value::str(&body)),
    ]);
    std::fs::write(dir.join(format!("{digest}.json")), entry.dumps()).unwrap();
    let q = Queue::new(vec![]);
    assert_eq!(s(&client(&root, &keys(&root, None, &[]), &q).work(DOI, true).unwrap(), "volume"), Value::str("12"));
    assert_eq!(q.count(), 0);
    // and an entry this client writes has that same name and layout
    let root = tmp("rsentry");
    client(&root, &keys(&root, None, &[]), &Queue::new(vec![ok(&body, &[])])).work(DOI, true).unwrap();
    let text = std::fs::read_to_string(crossref::cache_dir(&root).join(format!("{digest}.json"))).unwrap();
    let written = Value::obj([
        ("url", Value::str(url)),
        ("accept", Value::str(accept)),
        ("fetched", Value::Float(1_800_000_000.0)),
        ("body", Value::str(&body)),
    ]);
    assert_eq!(text, written.dumps());
    assert!(text.starts_with("{\"url\": \"https://api.crossref.org/works/10.1000/xyz(1)\", \"accept\": \"application/json\", \"fetched\": 1800000000.0, \"body\": \"{"));
}

// ---- redaction ----

// scenario: external-services/Error exits 1 without secrets
#[test]
fn errors_never_hold_the_key_or_the_mailto() {
    let root = tmp("redact");
    set_mailto(&root, MACHINE, "a+b@x.org");
    let k = keys(&root, Some("secret-key"), &[]);
    let q = Queue::new(vec![Err("refused: secret-key a+b@x.org a%2Bb%40x.org".into())]);
    let e = client(&root, &k, &q).work(DOI, true).unwrap_err();
    assert!(
        !e.message.contains("secret-key") && !e.message.contains("a+b@x.org") && !e.message.contains("a%2Bb%40x.org"),
        "{e}"
    );
    let q = Queue::new((0..5).map(|_| status(503, &[])).collect());
    let e = client(&root, &k, &q).search("t", 3, None, true).unwrap_err();
    assert!(!e.message.contains("mailto") && e.message.contains("query.bibliographic=t"), "{e}");
}

// ---- the connection test ----

// scenario: external-services/Connection test checks the pool
#[test]
fn the_connection_test_reports_the_pool() {
    let root = tmp("testpool");
    set_mailto(&root, MACHINE, "me@example.org");
    let hdrs = [
        ("x-api-pool", "polite-list"),
        ("x-rate-limit-limit", "3"),
        ("x-rate-limit-interval", "1s"),
        ("x-concurrency-limit", "3"),
    ];
    let q = Queue::new(vec![ok(r#"{"message": {"total-results": 1}}"#, &hdrs)]);
    let r = client(&root, &keys(&root, None, &[]), &q).test();
    assert_eq!(
        (s(&r, "ok"), s(&r, "mode"), s(&r, "pool"), s(&r, "status")),
        (Value::Bool(true), Value::str("polite"), Value::str("polite-list"), Value::Int(200))
    );
    assert_eq!(
        (s(&r, "rate_limit"), s(&r, "interval"), s(&r, "concurrency")),
        (Value::str("3"), Value::str("1s"), Value::str("3"))
    );
    assert_eq!(q.urls(), ["https://api.crossref.org/works?rows=0&mailto=me%40example.org"]);
}

// scenario: external-services/Connection test checks the pool
#[test]
fn the_connection_test_flags_another_pool() {
    let root = tmp("testother");
    set_mailto(&root, MACHINE, "me@example.org");
    let r =
        client(&root, &keys(&root, None, &[]), &Queue::new(vec![ok("{}", &[("x-api-pool", "public-list")])])).test();
    assert_eq!(s(&r, "ok"), Value::Bool(false));
    assert!(s(&r, "message").to_string().contains("Expected the Polite pool"));
}

// scenario: external-services/Connection test reports a rejected key
#[test]
fn the_connection_test_reports_a_rejected_key() {
    let root = tmp("testrejected");
    let q = Queue::new(vec![status(401, &[])]);
    let r = client(&root, &keys(&root, Some("bad-key"), &[]), &q).test();
    assert_eq!(
        (s(&r, "key_rejected"), s(&r, "ok"), s(&r, "status"), s(&r, "mode")),
        (Value::Bool(true), Value::Bool(false), Value::Int(401), Value::str("plus"))
    );
    let msg = s(&r, "message").to_string();
    assert!(msg.contains("rejected") && msg.contains("Public") && !r.dumps().contains("bad-key"));
    assert_eq!(q.count(), 1);
}

// scenario: external-services/Connection test checks the pool
#[test]
fn the_connection_test_does_not_retry() {
    let root = tmp("testnoretry");
    let q = Queue::new(vec![status(429, &[("x-api-pool", "public-list")])]);
    let r = client(&root, &keys(&root, None, &[]), &q).test();
    assert_eq!(
        (s(&r, "status"), s(&r, "ok"), s(&r, "pool"), q.count()),
        (Value::Int(429), Value::Bool(false), Value::str("public-list"), 1)
    );
}

#[test]
fn plus_matches_the_plus_pool() {
    let root = tmp("plusok");
    let r = client(&root, &keys(&root, Some("k"), &[]), &Queue::new(vec![ok("{}", &[("x-api-pool", "plus")])])).test();
    assert_eq!(s(&r, "ok"), Value::Bool(true));
}

// ---- the command (in process, as test_crossref.py's run_cli) ----

struct Ran {
    code: u8,
    out: String,
    err: String,
}

fn run_cli(
    root: &Path,
    k: Keys,
    machine: &str,
    command: Command,
    cache: bool,
    answers: Vec<Result<merlit_cli::net::Response, String>>,
) -> (Ran, Arc<Queue>) {
    let q = Queue::new(answers);
    let ctx = Context {
        root: root.to_path_buf(),
        machine: machine.into(),
        keys: k,
        transport: q.clone(),
        clock: FakeClock::new(),
        api_root: crossref::API_ROOT.into(),
        cache,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = crossref::run(&command, &ctx, &mut out, &mut err);
    (Ran { code, out: String::from_utf8(out).unwrap(), err: String::from_utf8(err).unwrap() }, q)
}

fn json(text: &str) -> serde_json::Value {
    serde_json::from_str(text).unwrap()
}

// scenario: external-services/Status names the pool and no secret
#[test]
fn cli_status_json() {
    let root = tmp("clistatus");
    set_mailto(&root, MACHINE, "me@example.org");
    let (r, _) = run_cli(&root, keys(&root, None, &[]), MACHINE, Command::Status { json: true }, true, vec![]);
    let st = json(&r.out);
    assert!(r.code == 0 && st["mode"] == "polite" && st["mailto_source"] == "settings", "{}", r.out);
    assert_eq!(
        r.out,
        "{\"mode\": \"polite\", \"label\": \"Polite\", \"mailto\": \"me@example.org\", \"mailto_source\": \"settings\", \
         \"mailto_env\": \"CROSSREF_MAILTO\", \"key_set\": false, \"key_source\": null, \"key_env\": \"CROSSREF_PLUS_TOKEN\", \
         \"warnings\": []}\n"
    );
}

// scenario: data-root/Each machine reads its own file
#[test]
fn cli_machine_names_the_settings_file() {
    let root = tmp("climachine");
    set_mailto(&root, "OTHER-PC", "other@example.org");
    let (r, _) = run_cli(&root, keys(&root, None, &[]), "OTHER-PC", Command::Status { json: true }, true, vec![]);
    assert!(r.code == 0 && json(&r.out)["mailto"] == "other@example.org");
    let (r, _) = run_cli(&root, keys(&root, None, &[]), MACHINE, Command::Status { json: true }, true, vec![]);
    assert!(json(&r.out)["mailto"].is_null());
}

// scenario: external-services/Status names the pool and no secret
#[test]
fn cli_status_text_without_anything() {
    let root = tmp("clitext");
    let (r, _) = run_cli(&root, keys(&root, None, &[]), MACHINE, Command::Status { json: false }, true, vec![]);
    assert_eq!(r.code, 0);
    assert_eq!(
        r.out,
        "Crossref pool: Public\nContact e-mail: not set (set `crossref_mailto` in the Dashboard, Settings, External services, \
         or the CROSSREF_MAILTO environment variable, for the free Polite pool)\nMetadata Plus API key: not set (optional)\n"
    );
    set_mailto(&root, MACHINE, "me@example.org");
    let (r, _) = run_cli(&root, keys(&root, Some("k"), &[]), MACHINE, Command::Status { json: false }, true, vec![]);
    assert_eq!(r.out, "Crossref pool: Metadata Plus\nContact e-mail: me@example.org (machine settings)\nMetadata Plus API key: set (keyring)\n");
}

// scenario: external-services/Work is trimmed unless full
#[test]
fn cli_work_is_trimmed_unless_full() {
    let root = tmp("cliwork");
    let cmd = Command::Work { doi: format!("https://doi.org/{DOI}"), full: false };
    let (r, _) = run_cli(&root, keys(&root, None, &[]), MACHINE, cmd, true, vec![ok(&work(DOI), &[])]);
    assert_eq!(r.code, 0);
    assert_eq!(
        json(&r.out),
        serde_json::json!({"DOI": DOI, "title": "A title",
            "authors": [{"family": "Cui", "given": "J.", "ORCID": "0000-0002-1825-0097"}], "year": 2020,
            "container": "J. Test", "volume": "12", "issue": "3", "page": "1-9", "publisher": "Pub",
            "URL": format!("https://doi.org/{DOI}"), "type": "journal-article"})
    );
    assert!(r.out.starts_with("{\n  \"DOI\": \"10.1000/xyz(1)\",\n  \"title\": \"A title\",\n  \"authors\": [\n    {\n      \"family\": \"Cui\""));
    assert!(crossref::cache_dir(&root).is_dir()); // the cache is on by default
    let root = tmp("cliworkfull");
    let cmd = Command::Work { doi: DOI.into(), full: true };
    let (r, _) = run_cli(&root, keys(&root, None, &[]), MACHINE, cmd, false, vec![ok(&work(DOI), &[])]);
    assert!(r.code == 0 && json(&r.out)["reference"].as_array().unwrap().len() == 50);
    assert!(!crossref::cache_dir(&root).exists()); // --no-cache
}

// scenario: external-services/Work is trimmed unless full
#[test]
fn cli_search_lists_candidates() {
    let root = tmp("clisearch");
    let items = r#"{"message": {"items": [{"DOI": "10.1/a", "title": ["Alpha"], "issued": {"date-parts": [[2021]]},
        "author": [{"family": "B", "sequence": "additional"}, {"family": "A", "sequence": "first"}], "container-title": ["J."]}]}}"#;
    let cmd = Command::Search { title: "Alpha".into(), rows: 1 };
    let (r, _) = run_cli(&root, keys(&root, None, &[]), MACHINE, cmd, true, vec![ok(items, &[])]);
    assert_eq!(r.code, 0);
    assert_eq!(
        json(&r.out),
        serde_json::json!([{"DOI": "10.1/a", "title": "Alpha", "year": 2021, "first_author": "A", "container": "J."}])
    );
}

#[test]
fn cli_search_selects_fields() {
    let root = tmp("cliselect");
    let cmd = Command::Search { title: "x".into(), rows: 3 };
    let (_, q) =
        run_cli(&root, keys(&root, None, &[]), MACHINE, cmd, true, vec![ok(r#"{"message": {"items": []}}"#, &[])]);
    let url = &q.urls()[0];
    assert!(url.contains("select=DOI%2Ctitle%2Cissued%2Cauthor%2Ccontainer-title") && url.contains("rows=3"), "{url}");
}

// scenario: external-services/Work is trimmed unless full
#[test]
fn cli_bibtex() {
    let root = tmp("clibib");
    let cmd = Command::Bibtex { doi: DOI.into() };
    let (r, _) =
        run_cli(&root, keys(&root, None, &[]), MACHINE, cmd, true, vec![ok(" @article{k,\n title={T}}\n", &[])]);
    assert_eq!((r.code, r.out.as_str()), (0, "@article{k,\n title={T}}\n"));
}

// scenario: external-services/Unknown DOI exits 3
#[test]
fn cli_not_found_exits_3() {
    let root = tmp("cli404");
    let cmd = Command::Bibtex { doi: DOI.into() };
    let (r, _) = run_cli(&root, keys(&root, None, &[]), MACHINE, cmd, true, vec![status(404, &[])]);
    assert_eq!(r.code, crossref::EXIT_NOT_FOUND);
    assert_eq!(crossref::EXIT_NOT_FOUND, 3);
    assert!(r.err.contains("doi.org"), "{}", r.err);
}

// scenario: external-services/Error exits 1 without secrets
#[test]
fn cli_error_exits_1_and_is_redacted() {
    let root = tmp("clierr");
    let cmd = Command::Work { doi: DOI.into(), full: false };
    let (r, _) =
        run_cli(&root, keys(&root, Some("cli-secret"), &[]), MACHINE, cmd, true, vec![Err("cli-secret down".into())]);
    assert_eq!(r.code, 1);
    assert!(!(r.out.clone() + &r.err).contains("cli-secret") && r.err.contains("error:"), "{}", r.err);
}

#[test]
fn cli_test_json_always_prints_and_exits_0() {
    let root = tmp("clitest");
    let (r, _) =
        run_cli(&root, keys(&root, None, &[]), MACHINE, Command::Test { json: true }, true, vec![status(500, &[])]);
    assert!(r.code == 0 && json(&r.out)["ok"] == false);
    let (r, _) =
        run_cli(&root, keys(&root, None, &[]), MACHINE, Command::Test { json: false }, true, vec![status(500, &[])]);
    assert!(r.code == 1 && r.out.starts_with("FAILED"), "{}", r.out);
}

#[test]
fn clean_doi() {
    assert_eq!(crossref::clean_doi(" https://dx.doi.org/10.1/X "), "10.1/X");
    assert_eq!(crossref::clean_doi("doi:10.1/X"), "10.1/X");
    assert_eq!(crossref::clean_doi("HTTPS://DOI.ORG/10.1/X"), "10.1/X");
}

// ---- the binary ----

fn base(name: &str) -> PathBuf {
    let root = tmp(name);
    std::fs::create_dir_all(root.join("papers")).unwrap();
    std::fs::write(root.join("tags.toml"), "[tags]\nflash = \"x\"\n").unwrap();
    root
}

/// The binary on `root`, with a keyring file, no key or mailto variables, and the mock server.
fn bin(root: &Path, api: &str, args: &[&str]) -> Output {
    Process::new(env!("CARGO_BIN_EXE_merlit"))
        .arg("--root")
        .arg(root)
        .args(args)
        .env("MERLIT_TEST_KEYRING", root.join("test-keyring.json"))
        .env("MERLIT_CROSSREF_API", api)
        .env("COMPUTERNAME", MACHINE)
        .env_remove("CROSSREF_MAILTO")
        .env_remove("CROSSREF_PLUS_TOKEN")
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[cfg(debug_assertions)]
#[test]
fn the_binary_asks_the_mock_server_with_the_documented_headers() {
    let root = base("binheaders");
    set_mailto(&root, MACHINE, "a+b@x.org");
    FileVault::new(root.join("test-keyring.json")).write_own(spec("crossref").unwrap(), "fake-plus-key").unwrap();
    let server = serve(vec![canned(200, &[("x-api-pool", "plus")], &work(DOI))]);
    let out = bin(&root, &server.root, &["crossref", "work", DOI, "--no-cache"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(json(&String::from_utf8(out.stdout).unwrap())["volume"], "12");
    let got = server.received.lock().unwrap()[0].clone();
    assert_eq!(got.line, "GET /works/10.1000/xyz(1)?mailto=a%2Bb%40x.org HTTP/1.1");
    assert_eq!(got.header("crossref-api-key"), Some("Bearer fake-plus-key"));
    assert_eq!(got.header("user-agent"), Some("Merlit/0.1 (mailto:a+b@x.org)"));
    assert_eq!(got.header("accept"), Some("application/json"));
}

#[cfg(debug_assertions)]
// scenario: external-services/Unknown DOI exits 3
#[test]
fn the_binary_prints_status_and_exits_3_for_an_unknown_doi() {
    let root = base("bin404");
    let server = serve(vec![canned(404, &[], "Resource not found.")]);
    let out = bin(&root, &server.root, &["crossref", "bibtex", "10.1/missing"]);
    assert_eq!(out.status.code(), Some(3));
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(
        err.starts_with("error: not on Crossref (HTTP 404): ") && err.contains("(try https://doi.org/<DOI>"),
        "{err}"
    );
    let out = bin(&root, &server.root, &["crossref", "status", "--json"]);
    assert!(out.status.success());
    assert_eq!(json(&String::from_utf8(out.stdout).unwrap())["mode"], "public");
}

// scenario: external-services/Error exits 1 without secrets
#[test]
fn the_binary_refuses_bad_usage_with_exit_2() {
    let root = base("binusage");
    for args in [&["crossref", "search", "x", "--rows", "0"][..], &["crossref", "nope"][..]] {
        let out = bin(&root, "http://127.0.0.1:9", args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
    }
}
