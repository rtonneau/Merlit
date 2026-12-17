//! The Mistral API as `merlit ocr` uses it (the calls the former mistral-ocr.py made through
//! the `mistralai` SDK): check the key (`GET /v1/models`, free), upload the PDF (`POST /v1/files`,
//! purpose `ocr`), run the OCR on the upload (`POST /v1/ocr`), delete the upload
//! (`DELETE /v1/files/<id>`). Behind the [`Mistral`] trait, so that tests answer from memory.
//!
//! A failed call is reported from its HTTP status alone, never its body (which may hold
//! credentials or document details), and no message holds the key. A debug build (the tests'
//! binary) asks the API root named by `MERLIT_MISTRAL_API` instead of Mistral's.

use std::time::Duration;

use merlit_core::pytext::{int_of_digits, is_word, py_regex};

use crate::net;
use crate::pyjson::Value;

pub const API_ROOT: &str = "https://api.mistral.ai";
/// Debug builds only: another API root (the integration tests' mock server).
pub const API_ENV: &str = "MERLIT_MISTRAL_API";
pub const USER_AGENT: &str = "Merlit/0.1";
/// The whole of a short call (key check, delete): the SDK's 300 s. reqwest's blocking client has
/// only a total deadline, not httpx's per-operation one, hence the longer [`TRANSFER_TIMEOUT`].
pub const TIMEOUT: Duration = Duration::from_secs(300);
/// Connecting to the API, for every call.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// The whole of the upload and of the OCR call, body download included: a slow download of a paid
/// response must not be cut off at the short calls' deadline.
pub const TRANSFER_TIMEOUT: Duration = Duration::from_secs(3600);
/// mistralkey.py's message when no key is set.
pub const MISSING: &str =
    "No Mistral API key: set MISTRAL_API_KEY, or store it in the OS keyring with: python -m keyring set mistral api_key";
pub const OCR_FAILED: &str = "Mistral OCR failed. Check the model name, page range and PDF.";
pub const OCR_UNREADABLE: &str = "Mistral returned an unreadable OCR response.";

/// A failed call: its HTTP status, or None when no answer came.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApiError {
    pub status: Option<u16>,
}

/// mistral-ocr.py `api_error`: the message of a failed call, from its HTTP status alone.
pub fn api_error(err: ApiError, what: &str) -> String {
    match err.status {
        Some(401) => {
            "Mistral rejected the API key (HTTP 401). Store a valid key with python -m keyring set mistral api_key, \
                      or check MISTRAL_API_KEY, which wins when set."
                .to_string()
        }
        Some(status) => format!("{what} failed (HTTP {status})."),
        None => format!("{what} failed. Check connectivity."),
    }
}

/// The pages of one OCR request: the user's `--pages` spec (`0-5`, `0,2-4`, sent as written), or
/// a list of 0-based page indexes (the duplicate guard's).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pages {
    Spec(String),
    List(Vec<usize>),
}

/// The calls of a conversion, on a client whose key was accepted.
pub trait Mistral {
    /// Upload a PDF for OCR; the id of the upload.
    fn upload(&mut self, name: &str, data: &[u8]) -> Result<String, ApiError>;
    /// The OCR response of an upload, as decoded JSON; Err is [`OCR_FAILED`] or [`OCR_UNREADABLE`].
    fn ocr(&mut self, file_id: &str, model: &str, pages: Option<&Pages>) -> Result<Value, String>;
    /// Delete an upload.
    fn delete(&mut self, file_id: &str) -> Result<(), ApiError>;
}

/// The OCR request body (mistral-ocr.py `request_ocr`).
pub fn ocr_request(file_id: &str, model: &str, pages: Option<&Pages>) -> Value {
    let mut body = Value::obj([
        ("model", Value::str(model)),
        ("document", Value::obj([("type", Value::str("file")), ("file_id", Value::str(file_id))])),
        ("include_image_base64", Value::Bool(true)),
        ("extract_header", Value::Bool(true)),
        ("extract_footer", Value::Bool(true)),
    ]);
    match pages {
        Some(Pages::Spec(s)) if !s.is_empty() => body.set("pages", Value::str(s.as_str())),
        Some(Pages::List(l)) if !l.is_empty() => {
            body.set("pages", Value::Arr(l.iter().map(|n| Value::Int(*n as i128)).collect()))
        }
        _ => {}
    }
    body
}

/// The real API over HTTPS (reqwest with rustls, no redirect followed: the key never leaves Mistral).
pub struct Https {
    client: reqwest::blocking::Client,
    root: String,
    key: String,
}

impl Https {
    /// A client for `key` (not checked yet: see [`Https::check_key`]).
    pub fn new(key: &str) -> Result<Https, String> {
        let client = reqwest::blocking::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(TIMEOUT)
            .build()
            .map_err(|_| "cannot start the HTTPS client".to_string())?;
        Ok(Https { client, root: net::api_root(API_ENV, API_ROOT), key: key.to_string() })
    }

    fn send(&self, builder: reqwest::blocking::RequestBuilder) -> Result<Vec<u8>, ApiError> {
        let response = builder
            .header("Authorization", format!("Bearer {}", self.key))
            .header("Accept", "application/json")
            .header("User-Agent", USER_AGENT)
            .send()
            .map_err(|_| ApiError { status: None })?;
        let status = response.status().as_u16();
        let body = response.bytes().map_err(|_| ApiError { status: None })?.to_vec();
        if (200..300).contains(&status) {
            Ok(body)
        } else {
            Err(ApiError { status: Some(status) })
        }
    }

    /// The free `GET /v1/models`: Ok when the key is accepted.
    pub fn check_key(&self) -> Result<(), ApiError> {
        self.send(self.client.get(format!("{}/v1/models", self.root))).map(|_| ())
    }
}

/// A `multipart/form-data` body: the fields `purpose=ocr` and `file` (the PDF, named `name`).
pub fn upload_body(boundary: &str, name: &str, data: &[u8]) -> Vec<u8> {
    // a file name as browsers write it: `"`, CR and LF percent-encoded
    let name = name.replace('"', "%22").replace('\r', "%0D").replace('\n', "%0A");
    let mut body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"purpose\"\r\n\r\nocr\r\n--{boundary}\r\n\
         Content-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/pdf\r\n\r\n"
    )
    .into_bytes();
    body.extend_from_slice(data);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

impl Mistral for Https {
    fn upload(&mut self, name: &str, data: &[u8]) -> Result<String, ApiError> {
        let boundary = format!("merlit-{:x}", chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0));
        let request = self
            .client
            .post(format!("{}/v1/files", self.root))
            .header("Content-Type", format!("multipart/form-data; boundary={boundary}"))
            .timeout(TRANSFER_TIMEOUT)
            .body(upload_body(&boundary, name, data));
        let body = self.send(request)?;
        let doc = Value::parse(&String::from_utf8_lossy(&body)).map_err(|_| ApiError { status: Some(200) })?;
        doc.get("id").and_then(Value::as_str).map(str::to_string).ok_or(ApiError { status: Some(200) })
    }

    fn ocr(&mut self, file_id: &str, model: &str, pages: Option<&Pages>) -> Result<Value, String> {
        let request = self
            .client
            .post(format!("{}/v1/ocr", self.root))
            .header("Content-Type", "application/json")
            .timeout(TRANSFER_TIMEOUT)
            .body(ocr_request(file_id, model, pages).dumps());
        let body = self.send(request).map_err(|_| OCR_FAILED.to_string())?;
        match Value::parse(&String::from_utf8_lossy(&body)) {
            Ok(doc @ Value::Obj(_)) => Ok(doc),
            _ => Err(OCR_UNREADABLE.to_string()),
        }
    }

    fn delete(&mut self, file_id: &str) -> Result<(), ApiError> {
        let url = format!("{}/v1/files/{}", self.root, net::quote(file_id, ""));
        self.send(self.client.delete(url)).map(|_| ())
    }
}

// ---- joining two responses ----

/// `str(item.get("id") or "")` of every figure, then every table, of a page.
fn page_ids(page: &Value) -> Vec<String> {
    let mut ids = Vec::new();
    for kind in ["images", "tables"] {
        for item in page.get(kind).and_then(Value::as_arr).map(Vec::as_slice).unwrap_or(&[]) {
            match item.get("id") {
                Some(v) if v.truthy() => ids.push(v.to_string()),
                _ => ids.push(String::new()),
            }
        }
    }
    ids
}

/// mistral-ocr.py's `OCR_ID`: (prefix, number, suffix) of `img-3.jpeg` or `tbl-0.md`.
fn ocr_id(id: &str) -> Option<(String, u64, String)> {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| py_regex(r"\A((?:img|tbl)-)(\d+)(\.\w+)\z"));
    let c = re.captures(id)?;
    Some((c[1].to_string(), int_of_digits(&c[2])?, c[3].to_string()))
}

/// `re.sub(r"(?<![\w-])(?:<ids>)(?!\w)", ...)`: every old id (in `names` order, the first that
/// fits at a place wins) replaced by its new name, in one pass.
fn replace_in(text: &str, names: &[(String, String)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let mut prev: Option<char> = None;
    'outer: while i < text.len() {
        if prev.is_none_or(|c| !(is_word(c) || c == '-')) {
            for (old, new) in names {
                if text[i..].starts_with(old.as_str())
                    && text[i + old.len()..].chars().next().is_none_or(|c| !is_word(c))
                {
                    out.push_str(new);
                    i += old.len();
                    prev = old.chars().next_back();
                    continue 'outer;
                }
            }
        }
        let c = text[i..].chars().next().expect("a char at a char boundary");
        out.push(c);
        prev = Some(c);
        i += c.len_utf8();
    }
    out
}

/// `replace_ids`: the value with every old id replaced in all its strings, but an image's
/// `image_base64` (which holds no id).
fn replace_ids(value: &Value, names: &[(String, String)]) -> Value {
    match value {
        Value::Str(s) => Value::Str(replace_in(s, names)),
        Value::Arr(items) => Value::Arr(items.iter().map(|v| replace_ids(v, names)).collect()),
        Value::Obj(items) => Value::Obj(
            items
                .iter()
                .map(|(k, v)| (k.clone(), if k == "image_base64" { v.clone() } else { replace_ids(v, names) }))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn list_of(v: &Value, key: &str) -> Vec<Value> {
    v.get(key).and_then(Value::as_arr).cloned().unwrap_or_default()
}

/// mistral-ocr.py `merge_responses`: one response from two requests on the same PDF. Mistral
/// numbers figures and tables from 0 in each response, so the second's numbers are moved after
/// the first's, as in a single response; `usage_info.pages_processed` is summed.
pub fn merge_responses(first: &Value, rest: &Value) -> Value {
    let mut following: Vec<(String, u64)> = Vec::new();
    for page in list_of(first, "pages") {
        for (prefix, number, _) in page_ids(&page).iter().filter_map(|id| ocr_id(id)) {
            match following.iter_mut().find(|(p, _)| *p == prefix) {
                Some(slot) => slot.1 = slot.1.max(number + 1),
                None => following.push((prefix, number + 1)),
            }
        }
    }
    let offset = |prefix: &str| following.iter().find(|(p, _)| p == prefix).map_or(0, |(_, n)| *n);
    let mut pages = list_of(first, "pages");
    for page in list_of(rest, "pages") {
        let mut names: Vec<(String, String)> = Vec::new();
        for id in page_ids(&page) {
            if let Some((prefix, number, suffix)) = ocr_id(&id) {
                let new = format!("{prefix}{}{suffix}", number + offset(&prefix));
                match names.iter_mut().find(|(o, _)| *o == id) {
                    Some(slot) => slot.1 = new,
                    None => names.push((id, new)),
                }
            }
        }
        pages.push(if names.is_empty() { page } else { replace_ids(&page, &names) });
    }
    let mut merged = first.clone();
    if !matches!(merged, Value::Obj(_)) {
        merged = Value::Obj(Vec::new());
    }
    merged.set("pages", Value::Arr(pages));
    let usage = first.get("usage_info").filter(|u| u.truthy());
    if let Some(Value::Obj(items)) = usage {
        let processed = |v: Option<&Value>| match v {
            Some(Value::Int(i)) => Value::Int(*i),
            Some(Value::Float(f)) if *f != 0.0 => Value::Float(*f),
            _ => Value::Int(0),
        };
        let more = rest.get("usage_info");
        let sum = match (
            processed(usage.and_then(|u| u.get("pages_processed"))),
            processed(more.and_then(|m| m.get("pages_processed"))),
        ) {
            (Value::Int(a), Value::Int(b)) => Value::Int(a + b),
            (a, b) => {
                let f = |v: Value| match v {
                    Value::Int(i) => i as f64,
                    Value::Float(f) => f,
                    _ => 0.0,
                };
                Value::Float(f(a) + f(b))
            }
        };
        let mut usage = Value::Obj(items.clone());
        usage.set("pages_processed", sum);
        merged.set("usage_info", usage);
    }
    merged
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// tests/test_dedup.py `doc`: pages with `images` figures each, numbered on from 0.
    pub(crate) fn doc(markdowns: &[&str], start: usize, images: usize) -> Value {
        let mut n = 0;
        let pages = markdowns
            .iter()
            .enumerate()
            .map(|(i, markdown)| {
                let mut markdown = markdown.to_string();
                let mut found = Vec::new();
                for _ in 0..images {
                    let name = format!("img-{n}.jpeg");
                    n += 1;
                    markdown.push_str(&format!("\n\n![{name}]({name})"));
                    found.push(Value::obj([("id", Value::str(name)), ("image_base64", Value::str("aGVsbG8="))]));
                }
                Value::obj([
                    ("index", Value::Int((start + i) as i128)),
                    ("markdown", Value::str(markdown)),
                    ("images", Value::Arr(found)),
                ])
            })
            .collect::<Vec<_>>();
        let count = pages.len();
        Value::obj([
            ("pages", Value::Arr(pages)),
            ("model", Value::str("m")),
            (
                "usage_info",
                Value::obj([("pages_processed", Value::Int(count as i128)), ("doc_size_bytes", Value::Int(9))]),
            ),
        ])
    }

    // test_dedup.py test_merge_renumbers_the_second_responses_figures
    #[test]
    fn merge_renumbers_the_second_responses_figures() {
        let (first, rest) = (doc(&["one"], 0, 2), doc(&["two", "three"], 1, 2));
        let merged = merge_responses(&first, &rest);
        let pages = merged.get("pages").and_then(Value::as_arr).unwrap();
        let ids: Vec<String> = pages
            .iter()
            .flat_map(|p| {
                p.get("images").and_then(Value::as_arr).unwrap().iter().map(|i| i.get("id").unwrap().to_string())
            })
            .collect();
        assert_eq!(ids, (0..6).map(|n| format!("img-{n}.jpeg")).collect::<Vec<_>>());
        let md = pages[1].get("markdown").unwrap().to_string();
        assert!(md.contains("![img-2.jpeg](img-2.jpeg)") && md.contains("![img-3.jpeg](img-3.jpeg)"), "{md}");
        assert_eq!(merged.get("usage_info").unwrap().dumps(), r#"{"pages_processed": 3, "doc_size_bytes": 9}"#);
        let index: Vec<String> = pages.iter().map(|p| p.get("index").unwrap().to_string()).collect();
        assert_eq!(index, ["0", "1", "2"]);
        // the inputs are untouched
        let rest_id =
            rest.get("pages").and_then(Value::as_arr).unwrap()[0].get("images").and_then(Value::as_arr).unwrap()[0]
                .get("id")
                .unwrap()
                .to_string();
        assert_eq!(rest_id, "img-0.jpeg");
    }

    #[test]
    fn an_id_is_replaced_only_as_a_whole_word() {
        let names = [("img-0.jpeg".to_string(), "img-4.jpeg".to_string())];
        assert_eq!(
            replace_in("![a](img-0.jpeg) ximg-0.jpeg -img-0.jpeg img-0.jpegs (img-0.jpeg)", &names),
            "![a](img-4.jpeg) ximg-0.jpeg -img-0.jpeg img-0.jpegs (img-4.jpeg)"
        );
    }

    #[test]
    fn the_request_holds_the_sdks_fields() {
        let body = ocr_request("file-1", "mistral-ocr-latest", Some(&Pages::List(vec![0, 1, 2])));
        assert_eq!(
            body.dumps(),
            r#"{"model": "mistral-ocr-latest", "document": {"type": "file", "file_id": "file-1"}, "include_image_base64": true, "extract_header": true, "extract_footer": true, "pages": [0, 1, 2]}"#
        );
        assert_eq!(ocr_request("f", "m", Some(&Pages::Spec("0-5".into()))).get("pages").unwrap().to_string(), "0-5");
        assert!(ocr_request("f", "m", None).get("pages").is_none());
    }

    #[test]
    fn errors_name_the_status_only() {
        assert!(api_error(ApiError { status: Some(401) }, "x").contains("HTTP 401"));
        assert_eq!(
            api_error(ApiError { status: Some(500) }, "Upload to Mistral"),
            "Upload to Mistral failed (HTTP 500)."
        );
        assert_eq!(
            api_error(ApiError { status: None }, "Upload to Mistral"),
            "Upload to Mistral failed. Check connectivity."
        );
    }
}
