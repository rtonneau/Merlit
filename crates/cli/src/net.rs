//! The network side of `merlit crossref` and `merlit openalex`: one blocking HTTPS GET
//! (reqwest with rustls), behind a `Transport` so that tests answer from memory, and a `Clock` so
//! that tests decide how time passes. No other module of the CLI reaches the network, and the core
//! never does.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// One GET: the full URL and the request headers.
#[derive(Debug, Clone)]
pub struct Request {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

/// An HTTP answer of any status.
#[derive(Debug, Clone, Default)]
pub struct Response {
    pub status: u16,
    /// The reason phrase of the status (`Unauthorized`), "" when unknown.
    pub reason: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    /// The first header named `name` (any case).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// A 2xx answer, as urllib returns it without raising.
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// Sends a GET; Err is a network failure (no answer, a timeout, unreadable bytes), never an
/// HTTP status. The text of an Err never holds the URL.
pub trait Transport: Send + Sync {
    fn get(&self, request: &Request, timeout: Duration) -> Result<Response, String>;
}

/// The real transport: reqwest's blocking client over rustls (the bundled web PKI roots and the OS
/// certificate store, as Python's urllib used), proxies from the environment, redirects followed
/// within the same host only: a redirect to another host is not followed, so a key sent in a header
/// never leaves the service it is meant for. The client is built on the first request.
#[derive(Default)]
pub struct Https {
    client: std::sync::OnceLock<Result<reqwest::blocking::Client, String>>,
}

impl Https {
    pub fn new() -> Https {
        Https::default()
    }
}

/// Follow at most 10 redirects, and none to another host (the answer is then the redirect itself).
fn same_host_redirects() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        let first = attempt.previous().first().and_then(|u| u.host_str().map(str::to_owned));
        if first.as_deref() != attempt.url().host_str() {
            attempt.stop()
        } else if attempt.previous().len() > 10 {
            attempt.error("too many redirects")
        } else {
            attempt.follow()
        }
    })
}

/// An error and its causes, one after the other, without the URL.
fn describe(e: reqwest::Error) -> String {
    let e = e.without_url();
    let mut text = e.to_string();
    let mut source = std::error::Error::source(&e);
    while let Some(s) = source {
        text.push_str(&format!(": {s}"));
        source = s.source();
    }
    text
}

impl Transport for Https {
    fn get(&self, request: &Request, timeout: Duration) -> Result<Response, String> {
        let client = self
            .client
            .get_or_init(|| {
                reqwest::blocking::Client::builder().redirect(same_host_redirects()).build().map_err(describe)
            })
            .as_ref()
            .map_err(Clone::clone)?;
        let mut builder = client.get(&request.url).timeout(timeout);
        for (k, v) in &request.headers {
            builder = builder.header(k.as_str(), v.as_str());
        }
        let response = builder.send().map_err(describe)?;
        let status = response.status();
        let headers = response
            .headers()
            .iter()
            .map(|(k, v)| (k.as_str().to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
            .collect();
        let body = response.bytes().map_err(describe)?.to_vec();
        Ok(Response {
            status: status.as_u16(),
            reason: status.canonical_reason().unwrap_or("").to_string(),
            headers,
            body,
        })
    }
}

/// Time as the clients see it: a monotonic clock for pacing, the wall clock (Unix seconds) for
/// the cache, and sleeping.
pub trait Clock: Send + Sync {
    fn monotonic(&self) -> f64;
    fn now(&self) -> f64;
    fn sleep(&self, seconds: f64);
}

pub struct SystemClock {
    start: Instant,
}

impl Default for SystemClock {
    fn default() -> SystemClock {
        SystemClock { start: Instant::now() }
    }
}

impl Clock for SystemClock {
    fn monotonic(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }
    fn now(&self) -> f64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
    }
    fn sleep(&self, seconds: f64) {
        if seconds > 0.0 && seconds.is_finite() {
            std::thread::sleep(Duration::from_secs_f64(seconds));
        }
    }
}

/// `urllib.parse.quote(s, safe)`: every byte of the UTF-8 text but letters, digits, `_.-~` and the
/// characters of `safe` written `%XX`.
pub fn quote(s: &str, safe: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"_.-~".contains(&b) || (b.is_ascii() && safe.as_bytes().contains(&b)) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `urllib.parse.quote_plus(s)`: as `quote(s, "")`, with a space written `+`.
pub fn quote_plus(s: &str) -> String {
    quote(s, " ").replace(' ', "+")
}

/// `urllib.parse.urlencode(pairs)`.
pub fn urlencode(pairs: &[(String, String)]) -> String {
    pairs.iter().map(|(k, v)| format!("{}={}", quote_plus(k), quote_plus(v))).collect::<Vec<_>>().join("&")
}

/// The API root of a service: `default`, or in a debug build (the tests' binary) the environment
/// variable `var`, so that integration tests can point the binary at a local mock server. A
/// release build (`cargo install`) always uses `default`.
pub fn api_root(var: &str, default: &str) -> String {
    if cfg!(debug_assertions) {
        if let Ok(v) = std::env::var(var) {
            if !v.trim().is_empty() {
                return v.trim().trim_end_matches('/').to_string();
            }
        }
    }
    default.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_is_urllibs() {
        assert_eq!(quote("10.1000/xyz(1) é", "/()"), "10.1000/xyz(1)%20%C3%A9");
        assert_eq!(quote_plus("a+b@x.org"), "a%2Bb%40x.org");
        assert_eq!(quote_plus("Radiolysis of water & PFAS"), "Radiolysis+of+water+%26+PFAS");
        let pairs = [("select".to_string(), "DOI,title".to_string()), ("rows".to_string(), "3".to_string())];
        assert_eq!(urlencode(&pairs), "select=DOI%2Ctitle&rows=3");
    }

    #[test]
    fn headers_are_found_in_any_case() {
        let r = Response { status: 200, headers: vec![("X-Api-Pool".into(), "plus".into())], ..Default::default() };
        assert_eq!(r.header("x-api-pool"), Some("plus"));
        assert!(r.ok() && !Response { status: 404, ..Default::default() }.ok());
    }
}
