//! `merlit crossref status|test|work|search|bibtex`: the Crossref REST API client of the base.
//!
//! Crossref serves the same metadata from three pools, which differ only in their rate limits
//! (<https://www.crossref.org/documentation/retrieve-metadata/rest-api/access-and-authentication/>):
//!
//! ```text
//! plus     Metadata Plus: the Crossref API key (`merlit apikeys`, name `crossref`: the
//!          CROSSREF_PLUS_TOKEN environment variable, else the OS keyring; ADR 0005), sent as the
//!          header `crossref-api-key: Bearer <key>`. Paid and optional.
//! polite   a Contact e-mail sent as the `mailto` query parameter. Free, no account.
//! public   neither. The supported fallback.
//! ```
//!
//! The pool follows from what is set: the key gives plus, else a Contact e-mail gives polite, else
//! public. The Contact e-mail is the CROSSREF_MAILTO environment variable, else `crossref_mailto`
//! in the machine settings file (ADR 0006). An address not shaped local@domain.tld is ignored with
//! a warning and the next source is tried. When an address is set, every request carries
//! `mailto=<address>` (in plus mode too) and the User-Agent `Merlit/0.1 (mailto:<address>)`.
//!
//! `Client::fetch` sends one GET:
//! - a 401 while the key is in use prints one warning, drops the key for the rest of the client's
//!   life and sends the request again without it (polite or public): Metadata Plus is never required;
//! - a 429 or 503 is retried at most 4 times, after Retry-After seconds (at most 60), else 1, 2, 4,
//!   8 s; then a rate-limit error (429) or an error (503);
//! - a 404 is "not found"; any other HTTP, network or decoding failure is an error;
//! - pacing: requests run one at a time, and each waits interval / limit after the previous one,
//!   from the x-rate-limit-interval and x-rate-limit-limit headers of the last response of the same
//!   kind (DOI lookup or query); before the first, the public limits (5/s for a DOI lookup, 1/s for
//!   a query);
//! - cache: 2xx answers are kept 30 days in `cache/crossref/` of the state folder of the Data root, one
//!   `<sha256 of "<accept>\n<url>">.json` file each, keyed by the URL without `mailto` and by the
//!   Accept header; `--no-cache` bypasses it. The files are those the former `tools/base/crossref.py`
//!   wrote, so its cache is still read.
//!
//! No message, warning or output holds the key, and URLs are shown without `mailto`.
//!
//! Commands: `status [--json]` (the pool in use, the Contact e-mail and the key's source, never the
//! key), `test [--json]` (one uncached request; checks the pool Crossref reports in its x-api-pool
//! header), `work <DOI> [--full]` (the work's metadata as JSON, trimmed unless --full),
//! `search <title> [--rows N]` (candidate works, default 3) and `bibtex <DOI>`. Each takes
//! `--no-cache` and `--machine NAME` (whose machine settings to read; default this computer).
//! Exit 0 ok, 1 error, 2 usage error, 3 the DOI is not on Crossref (try https://doi.org/<DOI>:
//! DataCite DOIs are not on Crossref). `test` exits 1 when its report is not ok, except with
//! --json, which always prints it. The output is what the former `tools/base/crossref.py` printed.

use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::apikeys::Keys;
use crate::net::{self, Clock, Request, Response, Transport};
use crate::pyjson::Value;
use crate::settings;

pub const API_ROOT: &str = "https://api.crossref.org";
/// Debug builds only: another API root (the integration tests' mock server).
pub const API_ENV: &str = "MERLIT_CROSSREF_API";
pub const USER_AGENT: &str = "Merlit/0.1";
pub const TIMEOUT: Duration = Duration::from_secs(20);
/// The `merlit apikeys` name of the Metadata Plus API key.
pub const KEY_NAME: &str = "crossref";
/// Sent as `Bearer <key>`.
pub const KEY_HEADER: &str = "crossref-api-key";
pub const MAILTO_ENV: &str = "CROSSREF_MAILTO";
pub const MAILTO_SETTING: &str = "crossref_mailto";
/// Seconds a cached answer stays fresh.
pub const CACHE_TTL: f64 = 30.0 * 24.0 * 3600.0;
/// Retries after the first try, for a 429 or 503.
pub const RETRIES: u32 = 4;
/// Seconds: the cap on Retry-After.
pub const MAX_WAIT: f64 = 60.0;
pub const EXIT_NOT_FOUND: u8 = 3;
pub const SEARCH_SELECT: &str = "DOI,title,issued,author,container-title";

/// The cache folder, in the state folder of the Data root.
pub fn cache_dir(root: &Path) -> PathBuf {
    crate::dataroot::state_path(root, "cache/crossref")
}

/// The pool a client asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Plus,
    Polite,
    Public,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Plus => "plus",
            Mode::Polite => "polite",
            Mode::Public => "public",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Mode::Plus => "Metadata Plus",
            Mode::Polite => "Polite",
            Mode::Public => "Public",
        }
    }
}

/// The kind of a request, for pacing: a DOI lookup or a query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Single,
    List,
}

impl Kind {
    fn index(self) -> usize {
        self as usize
    }
    /// Requests per second before any rate-limit header (the public pool's limits).
    fn public_rate(self) -> f64 {
        match self {
            Kind::Single => 5.0,
            Kind::List => 1.0,
        }
    }
}

// ---- access: which pool, from what is set ----

/// What a client sends: the Metadata Plus key (private) and the Contact e-mail, with their sources.
#[derive(Clone, Default)]
pub struct Access {
    key: String,
    pub key_source: Option<&'static str>,
    pub mailto: String,
    pub mailto_source: Option<&'static str>,
    pub warnings: Vec<String>,
}

impl fmt::Debug for Access {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Access(mode={:?}, mailto_source={:?}, key_source={:?})",
            self.mode().name(),
            self.mailto_source,
            self.key_source
        )
    }
}

impl Access {
    pub fn new(
        key: &str,
        key_source: Option<&'static str>,
        mailto: &str,
        mailto_source: Option<&'static str>,
    ) -> Access {
        Access {
            key: key.to_string(),
            key_source: if key.is_empty() { None } else { key_source },
            mailto: mailto.to_string(),
            mailto_source: if mailto.is_empty() { None } else { mailto_source },
            warnings: Vec::new(),
        }
    }

    pub fn mode(&self) -> Mode {
        if !self.key.is_empty() {
            Mode::Plus
        } else if !self.mailto.is_empty() {
            Mode::Polite
        } else {
            Mode::Public
        }
    }

    pub fn has_key(&self) -> bool {
        !self.key.is_empty()
    }

    pub fn without_key(&self) -> Access {
        Access { key: String::new(), key_source: None, ..self.clone() }
    }

    /// The access as plain data for `status --json` and the Dashboard; never holds the key.
    pub fn status(&self) -> Value {
        let mode = self.mode();
        Value::obj([
            ("mode", Value::str(mode.name())),
            ("label", Value::str(mode.label())),
            ("mailto", if self.mailto.is_empty() { Value::Null } else { Value::str(&self.mailto) }),
            ("mailto_source", Value::opt(self.mailto_source)),
            ("mailto_env", Value::str(MAILTO_ENV)),
            ("key_set", Value::Bool(self.has_key())),
            ("key_source", Value::opt(self.key_source)),
            ("key_env", Value::str(crate::apikeys::spec(KEY_NAME).expect("a known key").env)),
            ("warnings", Value::Arr(self.warnings.iter().map(Value::str).collect())),
        ])
    }
}

/// `[^@\s]+@[^@\s]+\.[^@\s]+` as a full match (the shape authors.py checks).
pub fn is_email(s: &str) -> bool {
    if s.chars().any(merlit_core::pytext::is_space) {
        return false;
    }
    let Some((local, domain)) = s.split_once('@') else { return false };
    if local.is_empty() || domain.contains('@') {
        return false;
    }
    let n = domain.chars().count();
    domain.chars().enumerate().any(|(i, c)| c == '.' && i > 0 && i + 1 < n)
}

/// `crossref_mailto` of the machine settings as Python's `str(value or "").strip()` saw it.
fn mailto_setting(table: &toml::Table) -> String {
    let text = match table.get(MAILTO_SETTING) {
        None => String::new(),
        Some(toml::Value::String(s)) => s.clone(),
        Some(toml::Value::Integer(0)) | Some(toml::Value::Boolean(false)) => String::new(),
        Some(toml::Value::Float(f)) if *f == 0.0 => String::new(),
        Some(toml::Value::Array(a)) if a.is_empty() => String::new(),
        Some(toml::Value::Table(t)) if t.is_empty() => String::new(),
        Some(other) => other.to_string(),
    };
    merlit_core::pytext::strip(&text).to_string()
}

/// (address, source) of the Contact e-mail: CROSSREF_MAILTO ("env"), else `crossref_mailto` of the
/// machine settings ("settings"); ("", None) when neither holds a usable address. A malformed value
/// is reported to `warn` (without repeating it) and the next source is tried.
pub fn contact_email(
    root: &Path,
    machine: &str,
    keys: &Keys,
    warn: &mut dyn FnMut(String),
) -> (String, Option<&'static str>) {
    let env = keys.var(MAILTO_ENV).unwrap_or_default();
    let value = merlit_core::pytext::strip(&env);
    if !value.is_empty() {
        if is_email(value) {
            return (value.to_string(), Some("env"));
        }
        warn(format!("WARNING the {MAILTO_ENV} environment variable is not an e-mail address of the form local@domain.tld: ignored"));
    }
    let value = match settings::load_table(root, machine) {
        Ok(table) => mailto_setting(&table),
        Err(e) => {
            warn(format!("WARNING {e}: no Contact e-mail from the machine settings"));
            String::new()
        }
    };
    if !value.is_empty() {
        if is_email(&value) {
            return (value, Some("settings"));
        }
        warn(format!(
            "WARNING `{MAILTO_SETTING}` in {} is not an e-mail address of the form local@domain.tld: ignored",
            settings::path(root, machine).display()
        ));
    }
    (String::new(), None)
}

/// The Access this machine is set up for: the key from `keys` (environment, then keyring), the
/// Contact e-mail from `contact_email`. Warnings go to `warn` and are kept in `.warnings`.
pub fn access(root: &Path, machine: &str, keys: &Keys, warn: &mut dyn FnMut(String)) -> Access {
    let mut notes = Vec::new();
    let (key, key_source) = keys.lookup(KEY_NAME).unwrap_or_default();
    let (mailto, mailto_source) = contact_email(root, machine, keys, &mut |m: String| {
        notes.push(m.clone());
        warn(m);
    });
    Access { warnings: notes, ..Access::new(&key, key_source, &mailto, mailto_source) }
}

// ---- helpers ----

/// `https://doi.org/10.1/x` or `doi:10.1/x` → `10.1/x` (white space trimmed).
pub fn clean_doi(value: &str) -> String {
    let s = merlit_core::pytext::strip(value);
    let lower = s.to_ascii_lowercase();
    for prefix in ["https://dx.doi.org/", "http://dx.doi.org/", "https://doi.org/", "http://doi.org/", "doi:"] {
        if lower.starts_with(prefix) {
            return s[prefix.len()..].to_string();
        }
    }
    s.to_string()
}

pub fn quote_doi(doi: &str) -> String {
    net::quote(&clean_doi(doi), "/()")
}

/// `1s` → 1.0, `500ms` → 0.5, `1m` → 60.0; None when unreadable.
fn interval_seconds(text: &str) -> Option<f64> {
    let t = merlit_core::pytext::strip(text);
    let split = t.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(t.len());
    let (number, unit) = t.split_at(split);
    let valid = {
        let mut parts = number.splitn(2, '.');
        let whole = parts.next().unwrap_or("");
        let frac = parts.next();
        !whole.is_empty()
            && whole.chars().all(|c| c.is_ascii_digit())
            && frac.is_none_or(|f| !f.is_empty() && f.chars().all(|c| c.is_ascii_digit()))
    };
    if !valid {
        return None;
    }
    let factor = match merlit_core::pytext::strip(unit) {
        "ms" => 0.001,
        "s" | "" => 1.0,
        "m" => 60.0,
        _ => return None,
    };
    number.parse::<f64>().ok().map(|n| n * factor)
}

fn header(response: &Response, name: &str) -> Option<String> {
    response.header(name).map(|v| merlit_core::pytext::strip(v).to_string())
}

/// Python's `float(text)` for the header values (None when unreadable).
fn float(text: &str) -> Option<f64> {
    merlit_core::pytext::strip(text).parse::<f64>().ok()
}

// ---- errors ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// HTTP 404: the DOI (or path) is not on Crossref.
    NotFound,
    /// HTTP 429 after every retry.
    RateLimited,
    Other,
}

/// A failed Crossref request; `status` is the HTTP status, or None for a network failure.
#[derive(Debug, Clone, PartialEq)]
pub struct Error {
    pub status: Option<u16>,
    pub kind: ErrorKind,
    pub message: String,
}

impl Error {
    fn new(status: Option<u16>, message: impl Into<String>) -> Error {
        Error { status, kind: ErrorKind::Other, message: message.into() }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// The pool and the limits the last response reported.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Limits {
    pub pool: Option<String>,
    pub rate_limit: Option<String>,
    pub interval: Option<String>,
    pub concurrency: Option<String>,
}

/// Receives the warnings of a client (stderr in the CLI).
pub type Warn = Box<dyn FnMut(String) + Send>;

// ---- the client ----

/// Crossref GETs with the access of this machine (see the module doc).
pub struct Client {
    config: Access,
    cache_dir: Option<PathBuf>,
    transport: Arc<dyn Transport>,
    clock: Arc<dyn Clock>,
    warn: Warn,
    api_root: String,
    pub key_rejected: bool,
    /// The pool and limits of the last response that reported any; None before.
    pub last: Option<Limits>,
    intervals: [Option<f64>; 2],
    last_start: Option<f64>,
    secrets: Vec<String>,
}

impl Client {
    /// A client of `config`; `cache` false bypasses the disk cache under `root`.
    pub fn new(
        root: &Path,
        config: Access,
        cache: bool,
        transport: Arc<dyn Transport>,
        clock: Arc<dyn Clock>,
        warn: Warn,
    ) -> Client {
        let secrets = if config.key.is_empty() { vec![] } else { vec![config.key.clone()] };
        Client {
            config,
            cache_dir: cache.then(|| cache_dir(root)),
            transport,
            clock,
            warn,
            api_root: API_ROOT.to_string(),
            key_rejected: false,
            last: None,
            intervals: [None, None],
            last_start: None,
            secrets,
        }
    }

    /// The same client asking another API root (a mock server).
    pub fn with_api_root(mut self, api_root: &str) -> Client {
        self.api_root = api_root.trim_end_matches('/').to_string();
        self
    }

    pub fn mode(&self) -> Mode {
        self.config.mode()
    }

    pub fn config(&self) -> &Access {
        &self.config
    }

    /// The full URL of `path` (under the API root, or a full URL) with `params` and, when `mailto`
    /// and a Contact e-mail is set, `mailto=<address>` (URL-encoded).
    pub fn url(&self, path: &str, params: &[(String, String)], mailto: bool) -> String {
        let mut url = if path.starts_with("http://") || path.starts_with("https://") {
            path.to_string()
        } else {
            format!("{}{path}", self.api_root)
        };
        let mut query = params.to_vec();
        if mailto && !self.config.mailto.is_empty() {
            query.push(("mailto".into(), self.config.mailto.clone()));
        }
        if !query.is_empty() {
            url.push(if url.contains('?') { '&' } else { '?' });
            url.push_str(&net::urlencode(&query));
        }
        url
    }

    pub fn headers(&self, accept: &str) -> Vec<(String, String)> {
        let mailto = &self.config.mailto;
        let agent = if mailto.is_empty() { USER_AGENT.to_string() } else { format!("{USER_AGENT} (mailto:{mailto})") };
        let mut h = vec![("User-Agent".to_string(), agent), ("Accept".to_string(), accept.to_string())];
        if !self.config.key.is_empty() {
            h.push((KEY_HEADER.to_string(), format!("Bearer {}", self.config.key)));
        }
        h
    }

    /// `text` with the key and the Contact e-mail (plain or URL-encoded) replaced by `***`.
    pub fn redact(&self, text: &str) -> String {
        let mut values = self.secrets.clone();
        let m = &self.config.mailto;
        if !m.is_empty() {
            values.extend([m.clone(), net::quote(m, ""), net::quote_plus(m)]);
        }
        values.retain(|v| !v.is_empty());
        values.sort_by_key(|v| std::cmp::Reverse(v.len()));
        values.dedup();
        values.iter().fold(text.to_string(), |t, v| t.replace(v.as_str(), crate::apikeys::MASK))
    }

    // -- pacing and retries

    fn pace(&mut self, kind: Kind) {
        if let Some(start) = self.last_start {
            let interval = self.intervals[kind.index()].unwrap_or(1.0 / kind.public_rate());
            let wait = start + interval - self.clock.monotonic();
            if wait > 0.0 {
                self.clock.sleep(wait);
            }
        }
        self.last_start = Some(self.clock.monotonic());
    }

    /// Remember the pool and the limits a response reports; set the pace of `kind` from them.
    fn note(&mut self, response: &Response, kind: Kind) {
        let info = Limits {
            pool: header(response, "x-api-pool"),
            rate_limit: header(response, "x-rate-limit-limit"),
            interval: header(response, "x-rate-limit-interval"),
            concurrency: header(response, "x-concurrency-limit"),
        };
        let any = [&info.pool, &info.rate_limit, &info.interval, &info.concurrency]
            .iter()
            .any(|v| v.as_deref().is_some_and(|s| !s.is_empty()));
        let limit = info.rate_limit.as_deref().filter(|s| !s.is_empty()).and_then(float).unwrap_or(0.0);
        let seconds = info.interval.as_deref().and_then(interval_seconds);
        if any {
            self.last = Some(info);
        }
        if let Some(s) = seconds {
            if limit > 0.0 && s != 0.0 {
                self.intervals[kind.index()] = Some(s / limit);
            }
        }
    }

    fn backoff(response: &Response, attempt: u32) -> f64 {
        let after =
            header(response, "Retry-After").filter(|s| !s.is_empty()).map_or(Some(0.0), |s| float(&s)).unwrap_or(0.0);
        if after > 0.0 {
            after.min(MAX_WAIT)
        } else {
            2f64.powi(attempt as i32) // 1, 2, 4, 8 s
        }
    }

    fn drop_key(&mut self) {
        self.config = self.config.without_key();
        self.key_rejected = true;
        let label = self.mode().label();
        (self.warn)(format!(
            "WARNING Crossref rejected the Metadata Plus API key (HTTP 401): the rest of this run uses the {label} pool. \
             Replace or clear the key in the Dashboard (Settings, External services) or with `merlit apikeys clear crossref`."
        ));
    }

    /// The body (text) of one uncached GET, with pacing, the 401 fallback (unless `fallback` is
    /// false: then a rejected key is a 401 error) and up to `retries` retries on 429/503.
    pub fn fetch(
        &mut self,
        path: &str,
        params: &[(String, String)],
        accept: &str,
        kind: Kind,
        retries: u32,
        fallback: bool,
    ) -> Result<String, Error> {
        let shown = self.url(path, params, false);
        let mut attempt = 0;
        loop {
            self.pace(kind);
            let request = Request { url: self.url(path, params, true), headers: self.headers(accept) };
            let response = match self.transport.get(&request, TIMEOUT) {
                Ok(r) => r,
                Err(e) => {
                    let message = self.redact(&format!("Crossref is unreachable or sent bad data ({e}): {shown}"));
                    return Err(Error::new(None, message));
                }
            };
            self.note(&response, kind);
            if response.ok() {
                return String::from_utf8(response.body).map_err(|e| {
                    Error::new(
                        None,
                        self.redact(&format!(
                            "Crossref is unreachable or sent bad data (UnicodeDecodeError: {e}): {shown}"
                        )),
                    )
                });
            }
            let code = response.status;
            if code == 401 && self.config.has_key() {
                if !fallback {
                    return Err(Error::new(Some(401), "Crossref rejected the Metadata Plus API key (HTTP 401)"));
                }
                self.drop_key();
                continue;
            }
            if code == 404 {
                return Err(Error {
                    status: Some(404),
                    kind: ErrorKind::NotFound,
                    message: format!("not on Crossref (HTTP 404): {shown}"),
                });
            }
            if (code == 429 || code == 503) && attempt < retries {
                self.clock.sleep(Self::backoff(&response, attempt));
                attempt += 1;
                continue;
            }
            if code == 429 {
                return Err(Error {
                    status: Some(429),
                    kind: ErrorKind::RateLimited,
                    message: format!(
                        "Crossref is rate limiting this machine (HTTP 429, after {attempt} retries): {shown}"
                    ),
                });
            }
            return Err(Error::new(Some(code), format!("Crossref answered HTTP {code}: {shown}")));
        }
    }

    // -- the cache

    fn cache_file(dir: &Path, bare_url: &str, accept: &str) -> PathBuf {
        let digest = Sha256::digest(format!("{accept}\n{bare_url}").as_bytes());
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        dir.join(format!("{hex}.json"))
    }

    fn cache_read(&self, dir: &Path, bare_url: &str, accept: &str) -> Option<String> {
        let text = std::fs::read_to_string(Self::cache_file(dir, bare_url, accept)).ok()?;
        let entry = Value::parse(&text).ok()?;
        if entry.get("url")?.as_str()? != bare_url || entry.get("accept")?.as_str()? != accept {
            return None;
        }
        let fetched = match entry.get("fetched")? {
            Value::Float(f) => *f,
            Value::Int(i) => *i as f64,
            Value::Bool(b) => f64::from(u8::from(*b)),
            Value::Str(s) => float(s)?,
            _ => return None,
        };
        if self.clock.now() - fetched < CACHE_TTL {
            return entry.get("body")?.as_str().map(str::to_string);
        }
        None
    }

    fn cache_write(&self, dir: &Path, bare_url: &str, accept: &str, body: &str) {
        let path = Self::cache_file(dir, bare_url, accept);
        let entry = Value::obj([
            ("url", Value::str(bare_url)),
            ("accept", Value::str(accept)),
            ("fetched", Value::Float(self.clock.now())),
            ("body", Value::str(body)),
        ]);
        let tmp = path.with_extension("tmp");
        // the cache is best effort
        let _ = std::fs::create_dir_all(dir)
            .and_then(|_| std::fs::write(&tmp, entry.dumps()))
            .and_then(|_| std::fs::rename(&tmp, &path));
    }

    /// The body of GET path?params: from the cache when a fresh copy is there, else fetched (and
    /// cached when the answer is a success).
    pub fn get(
        &mut self,
        path: &str,
        params: &[(String, String)],
        accept: &str,
        kind: Kind,
        cache: bool,
    ) -> Result<String, Error> {
        let bare = self.url(path, params, false);
        let dir = if cache { self.cache_dir.clone() } else { None };
        if let Some(dir) = &dir {
            if let Some(hit) = self.cache_read(dir, &bare, accept) {
                return Ok(hit);
            }
        }
        let body = self.fetch(path, params, accept, kind, RETRIES, true)?;
        if let Some(dir) = &dir {
            self.cache_write(dir, &bare, accept, &body);
        }
        Ok(body)
    }

    pub fn get_json(
        &mut self,
        path: &str,
        params: &[(String, String)],
        kind: Kind,
        cache: bool,
    ) -> Result<Value, Error> {
        let body = self.get(path, params, "application/json", kind, cache)?;
        Value::parse(&body)
            .map_err(|_| Error::new(Some(200), format!("Crossref sent no JSON: {}", self.url(path, params, false))))
    }

    // -- the calls the base makes

    /// The Crossref record (the `message`) of a DOI.
    pub fn work(&mut self, doi: &str, cache: bool) -> Result<Value, Error> {
        let doc = self.get_json(&format!("/works/{}", quote_doi(doi)), &[], Kind::Single, cache)?;
        match doc.get("message") {
            Some(m @ Value::Obj(_)) => Ok(m.clone()),
            _ => Err(Error::new(Some(200), format!("Crossref sent no work record for {}", clean_doi(doi)))),
        }
    }

    /// The items of a `query.bibliographic` search (at most 500 characters of `title`).
    pub fn search(&mut self, title: &str, rows: u32, select: Option<&str>, cache: bool) -> Result<Vec<Value>, Error> {
        let mut params = vec![
            ("query.bibliographic".to_string(), title.chars().take(500).collect::<String>()),
            ("rows".to_string(), rows.to_string()),
        ];
        if let Some(s) = select.filter(|s| !s.is_empty()) {
            params.push(("select".into(), s.into()));
        }
        let doc = self.get_json("/works", &params, Kind::List, cache)?;
        match doc.get("message").and_then(|m| m.get("items")) {
            Some(Value::Arr(items)) => Ok(items.clone()),
            _ => Err(Error::new(Some(200), "Crossref sent no search results")),
        }
    }

    /// The BibTeX of a DOI (Crossref's transform).
    pub fn bibtex(&mut self, doi: &str, cache: bool) -> Result<String, Error> {
        let path = format!("/works/{}/transform/application/x-bibtex", quote_doi(doi));
        let body = self.get(&path, &[], "application/x-bibtex", Kind::Single, cache)?;
        Ok(merlit_core::pytext::strip(&body).to_string())
    }

    /// One uncached GET /works?rows=0 (no retry, no fallback): a report of the pool Crossref answers
    /// from. `{mode, label, expected, pool, ok, status, rate_limit, interval, concurrency,
    /// key_rejected, message}`: ok when the answer is 200 and the leading word of x-api-pool
    /// (public-single, polite-list, plus, ...) is the expected mode.
    pub fn test(&mut self) -> Value {
        let expected = self.mode();
        self.last = None;
        let mut key_rejected = false;
        let mut message = String::new();
        let status = match self.fetch(
            "/works",
            &[("rows".into(), "0".into())],
            "application/json",
            Kind::List,
            0,
            false,
        ) {
            Ok(_) => Some(200),
            Err(e) => {
                if e.status == Some(401) && self.config.has_key() {
                    key_rejected = true;
                    let rest = if self.config.mailto.is_empty() { Mode::Public } else { Mode::Polite };
                    message = format!(
                        "Crossref rejected the Metadata Plus API key (HTTP 401): fetches fall back to the {} pool. Replace or clear the key.",
                        rest.label()
                    );
                } else {
                    message = self.redact(&e.message);
                }
                e.status
            }
        };
        let last = self.last.clone().unwrap_or_default();
        let mut ok = false;
        if status == Some(200) {
            let pool = last.pool.clone().unwrap_or_default();
            let got = merlit_core::pytext::strip(pool.split('-').next().unwrap_or("")).to_lowercase();
            if pool.is_empty() {
                message = "Crossref answered but sent no x-api-pool header".into();
            } else if got == expected.name() {
                ok = true;
                message = format!("Crossref answered from the {} pool (x-api-pool: {pool})", expected.label());
            } else {
                message =
                    format!("Expected the {} pool, but Crossref answered with x-api-pool: {pool}", expected.label());
            }
        }
        Value::obj([
            ("mode", Value::str(expected.name())),
            ("label", Value::str(expected.label())),
            ("expected", Value::str(expected.name())),
            ("pool", Value::opt(last.pool.as_deref())),
            ("ok", Value::Bool(ok)),
            ("status", status.map_or(Value::Null, |s| Value::Int(s.into()))),
            ("rate_limit", Value::opt(last.rate_limit.as_deref())),
            ("interval", Value::opt(last.interval.as_deref())),
            ("concurrency", Value::opt(last.concurrency.as_deref())),
            ("key_rejected", Value::Bool(key_rejected)),
            ("message", Value::str(message)),
        ])
    }
}

// ---- trimmed records for agents ----

fn first(value: Option<&Value>) -> Value {
    match value {
        Some(Value::Arr(a)) => a.first().cloned().unwrap_or(Value::Null),
        Some(v) => v.clone(),
        None => Value::Null,
    }
}

fn index0(v: &Value) -> Option<&Value> {
    match v {
        Value::Arr(a) => a.first(),
        _ => None,
    }
}

fn year(msg: &Value) -> Value {
    for field in ["issued", "published-print", "published-online", "published", "created"] {
        let parts = msg.get(field).filter(|v| v.truthy()).and_then(|v| v.get("date-parts")).filter(|v| v.truthy());
        if let Some(y) = parts.and_then(index0).filter(|v| v.truthy()).and_then(index0).filter(|v| v.truthy()) {
            return y.clone();
        }
    }
    Value::Null
}

fn get(v: &Value, key: &str) -> Value {
    v.get(key).cloned().unwrap_or(Value::Null)
}

fn person(a: &Value) -> Value {
    let mut out: Vec<(String, Value)> = ["family", "given", "name"]
        .iter()
        .filter_map(|k| a.get(k).filter(|v| v.truthy()).map(|v| (k.to_string(), v.clone())))
        .collect();
    if let Some(orcid) = a.get("ORCID").filter(|v| v.truthy()) {
        let text = orcid.to_string();
        let trimmed = text.trim_end_matches('/');
        out.push(("ORCID".into(), Value::str(trimmed.rsplit('/').next().unwrap_or(trimmed))));
    }
    Value::Obj(out)
}

fn authors(item: &Value) -> Vec<&Value> {
    match item.get("author") {
        Some(Value::Arr(a)) => a.iter().filter(|a| matches!(a, Value::Obj(_))).collect(),
        _ => Vec::new(),
    }
}

/// The fields a card needs from a Crossref record: DOI, title, authors, year, container, volume,
/// issue, page, publisher, URL, type (absent ones are null).
pub fn trim_work(msg: &Value) -> Value {
    Value::obj([
        ("DOI", get(msg, "DOI")),
        ("title", first(msg.get("title"))),
        ("authors", Value::Arr(authors(msg).into_iter().map(person).collect())),
        ("year", year(msg)),
        ("container", first(msg.get("container-title"))),
        ("volume", get(msg, "volume")),
        ("issue", get(msg, "issue")),
        ("page", get(msg, "page")),
        ("publisher", get(msg, "publisher")),
        ("URL", get(msg, "URL")),
        ("type", get(msg, "type")),
    ])
}

/// A search candidate: DOI, title, year, first author's family name, container.
pub fn trim_candidate(item: &Value) -> Value {
    let list = authors(item);
    let lead =
        list.iter().find(|a| a.get("sequence").and_then(Value::as_str) == Some("first")).or(list.first()).copied();
    let first_author = match lead.filter(|a| a.truthy()) {
        Some(a) => match a.get("family").filter(|v| v.truthy()) {
            Some(f) => f.clone(),
            None => get(a, "name"),
        },
        None => Value::Null,
    };
    Value::obj([
        ("DOI", get(item, "DOI")),
        ("title", first(item.get("title"))),
        ("year", year(item)),
        ("first_author", first_author),
        ("container", first(item.get("container-title"))),
    ])
}

// ---- the command ----

/// One `merlit crossref` command.
#[derive(Debug, Clone)]
pub enum Command {
    Status { json: bool },
    Test { json: bool },
    Work { doi: String, full: bool },
    Search { title: String, rows: u32 },
    Bibtex { doi: String },
}

/// What a command runs with: the repository, the machine whose settings to read, the keys and
/// the network (fakes in tests).
pub struct Context {
    pub root: PathBuf,
    pub machine: String,
    pub keys: Keys,
    pub transport: Arc<dyn Transport>,
    pub clock: Arc<dyn Clock>,
    pub api_root: String,
    pub cache: bool,
}

impl Context {
    /// This machine: its keys, HTTPS, the system clock and Crossref's API root.
    pub fn system(root: PathBuf, machine: String, cache: bool) -> Context {
        Context {
            root,
            machine,
            keys: Keys::system(),
            transport: Arc::new(net::Https::new()),
            clock: Arc::new(net::SystemClock::default()),
            api_root: net::api_root(API_ENV, API_ROOT),
            cache,
        }
    }

    /// The access of this context; its warnings go to `warn`.
    pub fn access(&self, warn: &mut dyn FnMut(String)) -> Access {
        access(&self.root, &self.machine, &self.keys, warn)
    }

    /// A client of this context; its warnings (the access's included) go to `warn`.
    pub fn client(&self, mut warn: Warn) -> Client {
        let config = self.access(&mut warn);
        Client::new(&self.root, config, self.cache, self.transport.clone(), self.clock.clone(), warn)
            .with_api_root(&self.api_root)
    }
}

/// The `status` text.
pub fn status_text(st: &Access) -> String {
    let mut lines = vec![format!("Crossref pool: {}", st.mode().label())];
    if st.mailto.is_empty() {
        lines.push(format!(
            "Contact e-mail: not set (set `{MAILTO_SETTING}` in the Dashboard, Settings, External services, or the {MAILTO_ENV} \
             environment variable, for the free Polite pool)"
        ));
    } else {
        let place =
            if st.mailto_source == Some("env") { format!("env var {MAILTO_ENV}") } else { "machine settings".into() };
        lines.push(format!("Contact e-mail: {} ({place})", st.mailto));
    }
    lines.push(match st.key_source {
        Some(source) if st.has_key() => format!("Metadata Plus API key: set ({source})"),
        _ => "Metadata Plus API key: not set (optional)".into(),
    });
    lines.join("\n")
}

/// The `test` text: OK or FAILED and the message, then the limits Crossref reported.
pub fn test_text(report: &Value) -> String {
    let field = |k: &str| report.get(k).cloned().unwrap_or(Value::Null);
    let ok = field("ok").truthy();
    let mut lines = vec![format!("{}{}", if ok { "OK " } else { "FAILED " }, field("message"))];
    if field("rate_limit").truthy() || field("concurrency").truthy() {
        lines.push(format!(
            "rate limit {} per {}, concurrency {}",
            field("rate_limit"),
            field("interval"),
            field("concurrency")
        ));
    }
    lines.join("\n")
}

/// Run a command; prints to `out` and `err` as crossref.py did and returns the exit code.
pub fn run(command: &Command, ctx: &Context, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let warnings = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = warnings.clone();
    let flush = |err: &mut dyn Write| {
        for w in warnings.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
            let _ = writeln!(err, "{w}");
        }
    };
    if let Command::Status { json } = command {
        let st = ctx.access(&mut |m| sink.lock().unwrap_or_else(|e| e.into_inner()).push(m));
        flush(err);
        let text = if *json { st.status().dumps() } else { status_text(&st) };
        let _ = writeln!(out, "{text}");
        return 0;
    }
    let mut client = ctx.client(Box::new(move |m| sink.lock().unwrap_or_else(|e| e.into_inner()).push(m)));
    let result = match command {
        Command::Status { .. } => unreachable!("handled above"),
        Command::Test { json } => {
            let report = client.test();
            flush(err);
            let ok = report.get("ok").is_some_and(Value::truthy);
            let _ = writeln!(out, "{}", if *json { report.dumps() } else { test_text(&report) });
            return if ok || *json { 0 } else { 1 };
        }
        Command::Work { doi, full } => {
            client.work(doi, true).map(|msg| if *full { msg.dumps_indent() } else { trim_work(&msg).dumps_indent() })
        }
        Command::Search { title, rows } => client
            .search(title, *rows, Some(SEARCH_SELECT), true)
            .map(|items| Value::Arr(items.iter().map(trim_candidate).collect()).dumps_indent()),
        Command::Bibtex { doi } => client.bibtex(doi, true),
    };
    flush(err);
    match result {
        Ok(text) => {
            let _ = writeln!(out, "{text}");
            0
        }
        Err(e) if e.kind == ErrorKind::NotFound => {
            let _ = writeln!(
                err,
                "error: {} (try https://doi.org/<DOI>: it may be a DataCite DOI)",
                client.redact(&e.message)
            );
            EXIT_NOT_FOUND
        }
        Err(e) => {
            let _ = writeln!(err, "error: {}", client.redact(&e.message));
            1
        }
    }
}
