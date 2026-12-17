//! The Dashboard server's URL and the HTTP client of the bridge: a loopback URL only, one
//! HTTP/1.1 request per connection over a plain `TcpStream` to 127.0.0.1 (no proxy from the
//! environment, no redirect followed, no name resolved), with the Host header the server's guard
//! expects and the agent header on every request.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use merlit_core::pytext;
use unicode_normalization::UnicodeNormalization;

use super::render::{cut, py_repr, refusal};
use super::{Fail, AGENT_HEADER, BODY_MAX, CONNECT_TIMEOUT, DEFAULT_URL, NAME, R, URL_ENV, VERSION};
use crate::pyjson::Value as V;

/// Where the Dashboard server is: `url` as the messages name it, the address connected to (always
/// 127.0.0.1), the Host header and the port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub url: String,
    pub address: String,
    pub host_header: String,
    pub port: u16,
}

/// The Target of a loopback URL: http, host 127.0.0.1 or localhost (connected to as 127.0.0.1),
/// an explicit port, nothing else. Any other URL is refused with the reason, in the words
/// dashboard_mcp.py used (including Python's `urlsplit` errors).
pub fn parse_url(text: &str) -> Result<Target, String> {
    let bad = |why: &str| {
        format!(
            "{URL_ENV}={} is not accepted: {why}. Give a loopback URL such as {DEFAULT_URL} (http, host 127.0.0.1 or \
             localhost, with its port, nothing else).",
            pytext::repr_str(text)
        )
    };
    if text.is_empty() {
        return Err(bad("it is empty"));
    }
    if text.chars().any(|c| pytext::is_space(c) || (c as u32) < 32 || c as u32 == 127) {
        return Err(bad("it holds white space or control characters"));
    }
    if text.contains('\\') || text.contains('%') {
        return Err(bad("it holds a backslash or a percent escape"));
    }
    let parts = urlsplit(text).map_err(|e| bad(&e))?;
    let port = parts.port().map_err(|e| bad(&e))?;
    if parts.scheme.to_lowercase() != "http" {
        return Err(bad("only http is served by the Dashboard"));
    }
    if parts.netloc.contains('@') {
        return Err(bad("it names a user"));
    }
    if !(parts.path.is_empty() || parts.path == "/")
        || !parts.query.is_empty()
        || !parts.fragment.is_empty()
        || text.ends_with('?')
        || text.ends_with('#')
    {
        return Err(bad("it has a path, query or fragment"));
    }
    let host = parts.hostname();
    if host == "::1" {
        return Err(bad("the Dashboard listens on 127.0.0.1 only, not on [::1]; use http://127.0.0.1:<port>"));
    }
    let netloc = parts.netloc.to_lowercase();
    let netloc_host = netloc.rsplit_once(':').map_or(netloc.as_str(), |(h, _)| h);
    let name = match host.as_str() {
        "127.0.0.1" | "localhost" if netloc_host == host => host.clone(),
        _ => return Err(bad("the host must be 127.0.0.1 or localhost")),
    };
    let port = match port {
        Some(p) if (1..65536).contains(&p) => p as u16,
        _ => return Err(bad("it needs a port")),
    };
    Ok(Target {
        url: format!("http://{name}:{port}"),
        address: "127.0.0.1".into(),
        host_header: format!("{name}:{port}"),
        port,
    })
}

/// The Target of `MERLIT_DASHBOARD_URL` (unset or empty: the default URL).
pub fn configured_target(value: Option<&str>) -> Result<Target, String> {
    parse_url(value.filter(|v| !v.is_empty()).unwrap_or(DEFAULT_URL))
}

/// What Python's `urllib.parse.urlsplit` gives (its scheme, netloc, path, query, fragment).
struct Split {
    scheme: String,
    netloc: String,
    path: String,
    query: String,
    fragment: String,
}

const SCHEME_CHARS: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789+-.";

/// `urllib.parse.urlsplit` for a text without white space or control characters (Python 3.14).
fn urlsplit(text: &str) -> Result<Split, String> {
    let mut url = text;
    let mut scheme = String::new();
    if let Some(i) = url.find(':') {
        let first = url.chars().next().unwrap_or(' ');
        if i > 0 && first.is_ascii_alphabetic() && url[..i].chars().all(|c| SCHEME_CHARS.contains(c)) {
            scheme = url[..i].to_lowercase();
            url = &url[i + 1..];
        }
    }
    let mut netloc = String::new();
    if let Some(rest) = url.strip_prefix("//") {
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        netloc = rest[..end].to_string();
        url = &rest[end..];
        if netloc.contains('[') != netloc.contains(']') {
            return Err("Invalid IPv6 URL".into());
        }
        if netloc.contains('[') && netloc.contains(']') {
            check_bracketed_netloc(&netloc)?;
        }
    }
    let (mut path, mut query, mut fragment) = (url.to_string(), String::new(), String::new());
    if let Some((p, f)) = path.clone().split_once('#') {
        path = p.to_string();
        fragment = f.to_string();
    }
    if let Some((p, q)) = path.clone().split_once('?') {
        path = p.to_string();
        query = q.to_string();
    }
    check_netloc(&netloc)?;
    Ok(Split { scheme, netloc, path, query, fragment })
}

fn check_bracketed_netloc(netloc: &str) -> Result<(), String> {
    let hostport = netloc.rsplit_once('@').map_or(netloc, |(_, h)| h);
    let hostname = match hostport.split_once('[') {
        Some((before, bracketed)) => {
            if !before.is_empty() {
                return Err("Invalid IPv6 URL".into());
            }
            let (hostname, port) = bracketed.split_once(']').unwrap_or((bracketed, ""));
            if !port.is_empty() && !port.starts_with(':') {
                return Err("Invalid IPv6 URL".into());
            }
            hostname
        }
        None => hostport.split_once(':').map_or(hostport, |(h, _)| h),
    };
    if hostname.starts_with(['v', 'V']) {
        let ok = hostname.len() > 1 && {
            let rest = &hostname[1..];
            let hex = rest.chars().take_while(char::is_ascii_hexdigit).count();
            hex > 0 && rest[hex..].starts_with('.') && rest[hex..].chars().count() > 1
        };
        return if ok { Ok(()) } else { Err("IPvFuture address is invalid".into()) };
    }
    if hostname.parse::<Ipv4Addr>().is_ok() {
        return Err("An IPv4 address cannot be in brackets".into());
    }
    if hostname.parse::<Ipv6Addr>().is_ok() {
        return Ok(());
    }
    Err(format!("{} does not appear to be an IPv4 or IPv6 address", pytext::repr_str(hostname)))
}

/// `_checknetloc`: a non-ASCII netloc whose NFKC form brings in `/?#@:` is refused.
fn check_netloc(netloc: &str) -> Result<(), String> {
    if netloc.is_ascii() {
        return Ok(());
    }
    let n: String = netloc.chars().filter(|c| !matches!(c, '@' | ':' | '#' | '?')).collect();
    let nfkc: String = n.nfkc().collect();
    if n == nfkc || !nfkc.contains(['/', '?', '#', '@', ':']) {
        return Ok(());
    }
    Err(format!("netloc '{netloc}' contains invalid characters under NFKC normalization"))
}

impl Split {
    /// `_hostinfo`: the host and the port text (None when empty).
    fn hostinfo(&self) -> (String, Option<String>) {
        let hostinfo = self.netloc.rsplit_once('@').map_or(self.netloc.as_str(), |(_, h)| h);
        let (hostname, port) = match hostinfo.split_once('[') {
            Some((_, bracketed)) => {
                let (h, rest) = bracketed.split_once(']').unwrap_or((bracketed, ""));
                (h, rest.split_once(':').map_or("", |(_, p)| p))
            }
            None => hostinfo.split_once(':').unwrap_or((hostinfo, "")),
        };
        (hostname.to_string(), (!port.is_empty()).then(|| port.to_string()))
    }

    /// `.hostname` (lower-cased; "" for none).
    fn hostname(&self) -> String {
        self.hostinfo().0.to_lowercase()
    }

    /// `.port`, with Python's errors.
    fn port(&self) -> Result<Option<u32>, String> {
        let Some(port) = self.hostinfo().1 else { return Ok(None) };
        if !port.chars().all(|c| c.is_ascii_digit()) {
            return Err(format!("Port could not be cast to integer value as {}", pytext::repr_str(&port)));
        }
        let digits = port.trim_start_matches('0');
        match digits.parse::<u32>() {
            _ if digits.is_empty() => Ok(Some(0)),
            Ok(p) if p <= 65535 => Ok(Some(p)),
            _ => Err("Port out of range 0-65535".into()),
        }
    }
}

/// What the start hint says: how to start the app or the Dashboard server, on the Data root `data`
/// (None: none is set yet, and `merlit app` asks for one).
pub fn start_hint(data: Option<&Path>, target_url: &str) -> String {
    let data = data.map_or_else(String::new, |d| format!(" --data \"{}\"", d.display()));
    format!(
        "Ask the user to start Merlit: `merlit app{data}` opens it in its own window (Windows and macOS), \
         `merlit dashboard{data}` serves it to a browser (add `--port N` for another port, and set {URL_ENV} to \
         match). Screen tools and Confirm requests also need that window, or the Dashboard open in a browser at {target_url}."
    )
}

/// One URL path segment, percent-encoded; refuses empty, `.`, `..`, control characters and
/// (unless `slash`) a slash or backslash.
pub fn segment(value: &V, what: &str, slash: bool) -> R<String> {
    let s = match value {
        V::Str(s) if !s.is_empty() => s,
        _ => return Err(Fail::Refused(format!("{what}: give a non-empty string"))),
    };
    if s == "." || s == ".." || s.chars().any(|c| (c as u32) < 32 || c as u32 == 127) {
        return Err(Fail::Refused(format!("{what} {} is not a valid name", pytext::repr_str(s))));
    }
    if !slash && (s.contains('/') || s.contains('\\')) {
        return Err(Fail::Refused(format!(
            "{what} {} is not a valid name: it may not hold / or \\",
            pytext::repr_str(s)
        )));
    }
    Ok(quote(s, false))
}

/// `urllib.parse.quote(s, safe="")` (`plus`: `quote_plus`, a space as `+`).
pub fn quote(s: &str, plus: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => out.push(b as char),
            b' ' if plus => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// `/api/<parts>`, each part already a segment or a fixed word; `query` as `urlencode` writes it.
pub fn api(parts: &[&str], query: &[(&str, String)]) -> String {
    let mut path = format!("/api/{}", parts.join("/"));
    if !query.is_empty() {
        let q: Vec<String> = query.iter().map(|(k, v)| format!("{}={}", quote(k, true), quote(v, true))).collect();
        path.push('?');
        path.push_str(&q.join("&"));
    }
    path
}

/// The HTTP client of one request at a time to the Dashboard server.
pub struct Client {
    pub target: Target,
    /// The Data root the start hint names.
    pub repo: Option<PathBuf>,
    /// The largest answer read, in bytes.
    pub body_max: usize,
}

/// A failure of the exchange: a timeout, or another error (its text).
enum Io {
    Timeout,
    Other(String),
}

fn io_kind(e: &std::io::Error) -> Io {
    match e.kind() {
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => Io::Timeout,
        _ => Io::Other(e.to_string()),
    }
}

/// `e.strerror or e` of Python for a connect error: the OS text without Rust's ` (os error N)` and
/// without the trailing dot Python strips; `timed out` for a timeout.
fn strerror(e: &std::io::Error) -> String {
    if matches!(io_kind(e), Io::Timeout) {
        return "timed out".into();
    }
    let text = e.to_string();
    let text = match (e.raw_os_error(), text.rfind(" (os error ")) {
        (Some(_), Some(i)) => text[..i].to_string(),
        _ => text,
    };
    text.trim_end_matches(|c: char| c.is_whitespace() || c == '.').to_string()
}

/// The status, the headers and the body (at most `limit` bytes) of an answer.
struct Answer {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Client {
    pub fn new(target: Target, repo: impl Into<Option<PathBuf>>) -> Client {
        let repo = repo.into();
        Client { target, repo, body_max: BODY_MAX }
    }

    /// The status and parsed answer of a request; Err when there is no usable answer, and for an
    /// error answer (with the server's reason). `timeout` (seconds) bounds each read and write.
    pub fn request(&self, method: &str, path: &str, body: Option<&V>, timeout: u64) -> R<(u16, V)> {
        let t = &self.target;
        let addr = SocketAddr::from(([127, 0, 0, 1], t.port));
        let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(CONNECT_TIMEOUT)).map_err(|e| {
            Fail::Refused(format!(
                "The Dashboard server is not running at {} ({}). {}",
                t.url,
                strerror(&e),
                start_hint(self.repo.as_deref(), &t.url)
            ))
        })?;
        let wait = Some(Duration::from_secs(timeout.max(1)));
        let _ = stream.set_read_timeout(wait);
        let _ = stream.set_write_timeout(wait);
        let data = body.map(|b| b.dumps().into_bytes());
        let mut head = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nAccept-Encoding: identity\r\n{AGENT_HEADER}: 1\r\nAccept: application/json\r\nUser-Agent: {NAME}/{VERSION}\r\n",
            t.host_header
        );
        match &data {
            Some(d) => head.push_str(&format!("Content-Type: application/json\r\nContent-Length: {}\r\n", d.len())),
            None if method == "POST" || method == "PUT" => head.push_str("Content-Length: 0\r\n"),
            None => {}
        }
        head.push_str("Connection: close\r\n\r\n");
        let mut bytes = head.into_bytes();
        bytes.extend(data.unwrap_or_default());
        let failed = |e: Io, sent: bool| {
            let unsure = sent && method != "GET";
            Fail::Refused(match e {
                Io::Timeout => format!(
                    "No answer from the Dashboard server within {timeout} s ({method} {path}). {}",
                    if unsure { "It may or may not have done it: see link_status (activity)." } else { "Try again." }
                ),
                Io::Other(why) => format!(
                    "The connection to the Dashboard server at {} failed ({method} {path}: {why}){}",
                    t.url,
                    if unsure { "; it may or may not have done it: see link_status (activity)." } else { "." }
                ),
            })
        };
        stream.write_all(&bytes).and_then(|()| stream.flush()).map_err(|e| failed(io_kind(&e), false))?;
        let answer = read_answer(&mut BufReader::new(stream), self.body_max + 1).map_err(|e| failed(e, true))?;
        if answer.body.len() > self.body_max {
            return Err(Fail::Refused(format!(
                "The Dashboard's answer is larger than {} bytes; ask for less.",
                self.body_max
            )));
        }
        let text = String::from_utf8_lossy(&answer.body).into_owned();
        let value = if pytext::strip(&text).is_empty() {
            V::Null
        } else {
            match V::parse(&text) {
                Ok(v) => v,
                Err(e) if e.contains("recursion limit exceeded") => {
                    return Err(Fail::Bug("maximum recursion depth exceeded while decoding a JSON document".into()))
                }
                Err(_) => V::Str(text),
            }
        };
        if (300..400).contains(&answer.status) {
            let location =
                answer.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("location")).map(|(_, v)| v.as_str());
            return Err(Fail::Refused(format!(
                "The server at {} answered {} (a redirect to {}), which the bridge does not follow: it is not the \
                 Dashboard, or {URL_ENV} is wrong.",
                t.url,
                answer.status,
                location.map_or("None".into(), pytext::repr_str)
            )));
        }
        if answer.status >= 400 {
            return Err(Fail::Refused(refusal(answer.status, &value)));
        }
        Ok((answer.status, value))
    }
}

/// http.client's limits: the longest line of the head (`_MAXLINE`), the most header lines of one
/// answer (`_MAXHEADERS`, the blank line that ends them counted) and the most `100 Continue` answers
/// skipped before the final one (`_MAXINTERIMRESPONSES`).
const MAX_LINE: usize = 65_536;
const MAX_HEADERS: usize = 100;
const MAX_INTERIM: usize = 100;

/// One line of the head as read, line break included (empty at the end of the connection); a line
/// over `MAX_LINE` bytes fails as http.client's `LineTooLong(what)`.
fn raw_line<B: BufRead>(r: &mut B, what: &str) -> Result<Vec<u8>, Io> {
    let mut buf = Vec::new();
    r.by_ref().take(MAX_LINE as u64 + 1).read_until(b'\n', &mut buf).map_err(|e| io_kind(&e))?;
    if buf.len() > MAX_LINE {
        return Err(Io::Other(format!("got more than {MAX_LINE} bytes when reading {what}")));
    }
    Ok(buf)
}

/// One line of the head, without its line break.
fn line<B: BufRead>(r: &mut B, what: &str) -> Result<String, Io> {
    let buf = raw_line(r, what)?;
    Ok(String::from_utf8_lossy(&buf).trim_end_matches(['\r', '\n']).to_string())
}

/// The status of an answer's status line.
fn read_status<B: BufRead>(r: &mut B) -> Result<u16, Io> {
    let raw = raw_line(r, "status line")?;
    if raw.is_empty() {
        return Err(Io::Other("Remote end closed connection without response".into()));
    }
    let status_line = String::from_utf8_lossy(&raw).trim_end_matches(['\r', '\n']).to_string();
    let mut words = status_line.splitn(3, ' ');
    let version = words.next().unwrap_or("");
    let status = words.next().and_then(|s| s.parse::<u16>().ok());
    status
        .filter(|_| version.starts_with("HTTP/"))
        .ok_or_else(|| Io::Other(format!("BadStatusLine({})", cut(&py_repr(&V::Str(status_line.clone())), 200))))
}

/// The header lines up to the blank line that ends them, at most `MAX_HEADERS` lines (that blank
/// line counted, as http.client's `_read_headers` counts it).
fn read_headers<B: BufRead>(r: &mut B) -> Result<Vec<(String, String)>, Io> {
    let mut headers = Vec::new();
    let mut lines = 0;
    loop {
        let raw = raw_line(r, "header line")?;
        lines += 1;
        if lines > MAX_HEADERS {
            return Err(Io::Other(format!("got more than {MAX_HEADERS} headers")));
        }
        if raw.is_empty() || raw == b"\n" || raw == b"\r\n" {
            return Ok(headers);
        }
        let h = String::from_utf8_lossy(&raw).trim_end_matches(['\r', '\n']).to_string();
        if let Some((k, v)) = h.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
}

/// Reads one HTTP/1.x answer: the status line, the headers, then at most `limit` bytes of the body
/// (by Content-Length, chunked, or up to the end of the connection). `100 Continue` answers before
/// it are skipped, as http.client skips them; any other status, 1xx included, is the final answer.
fn read_answer<B: BufRead>(r: &mut B, limit: usize) -> Result<Answer, Io> {
    let mut interim = 0;
    let status = loop {
        let status = read_status(r)?;
        if status != 100 {
            break status;
        }
        read_headers(r)?;
        interim += 1;
        if interim == MAX_INTERIM {
            return Err(Io::Other(format!("got more than {MAX_INTERIM} interim responses")));
        }
    };
    let headers = read_headers(r)?;
    let header = |name: &str| headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.clone());
    let mut body = Vec::new();
    if status == 204 || status == 304 || (100..200).contains(&status) {
        return Ok(Answer { status, headers, body });
    }
    if header("transfer-encoding").is_some_and(|v| v.to_ascii_lowercase().contains("chunked")) {
        while body.len() < limit {
            let size_line = line(r, "chunk size")?;
            let size = usize::from_str_radix(size_line.split(';').next().unwrap_or("").trim(), 16).map_err(|_| {
                Io::Other(format!("IncompleteRead: bad chunk size {}", py_repr(&V::Str(size_line.clone()))))
            })?;
            if size == 0 {
                break;
            }
            let want = size.min(limit - body.len());
            let mut chunk = vec![0; want];
            r.read_exact(&mut chunk).map_err(|e| io_kind(&e))?;
            body.extend(chunk);
            if want < size {
                break;
            }
            r.read_exact(&mut [0; 2]).map_err(|e| io_kind(&e))?; // the chunk's CRLF, as `_safe_read(2)`
        }
    } else if let Some(n) = header("content-length").and_then(|v| v.parse::<usize>().ok()) {
        let mut chunk = vec![0; n.min(limit)];
        r.read_exact(&mut chunk).map_err(|e| io_kind(&e))?;
        body = chunk;
    } else {
        r.take(limit as u64).read_to_end(&mut body).map_err(|e| io_kind(&e))?;
    }
    Ok(Answer { status, headers, body })
}
