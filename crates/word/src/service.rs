//! `merlit word serve`: the listener and the routes. Answers are JSON but for the files of the page; a refusal
//! is `{"error": "<why>"}`.
//!
//! - `GET /api/health`: which service this is and the Data root it reads.
//! - `GET /api/search?q=&limit=`: see [`library::search`].
//! - `GET /api/styles`: the styles to choose from.
//! - `POST /api/styles?file=`, the body is a CSL file: see [`styles::add`].
//! - `POST /api/format`: a whole document, see [`library::format`].
//! - `POST /api/references`: see [`library::add`].
//! - `POST /api/convert/preview`, the body is a Word file: see [`convert::preview`].
//! - `POST /api/convert?preview=<id>`, the same: see [`convert::confirm`].
//! - `POST /api/open`: the App window opens on a work of the base, `{"key": ...}`.

use std::ffi::OsString;
use std::future::{Future, IntoFuture};
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, JsonRejection};
use axum::extract::{DefaultBodyLimit, Query, State};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use merlit_cli::dataroot;
use merlit_cli::open::{self, Target};
use merlit_cli::source::DiskSource;
use merlit_cli::word::{self, Address, CertFiles, Scheme};
use merlit_core::document_citation::WorkDetails;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, OwnedSemaphorePermit, Semaphore};
use tokio::time::Sleep;
use tokio_rustls::rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
use tokio_rustls::rustls::{crypto, ServerConfig};
use tokio_rustls::server::TlsStream;
use tokio_rustls::TlsAcceptor;

use crate::docx::FILE_MAX;
use crate::{convert, guard, library, styles};

/// Largest request: some thousand citations, each with a copy of its works' details.
const BODY_MAX: usize = 8 * 1024 * 1024;
/// Largest body with one work to add or to open.
const WORK_MAX: usize = 256 * 1024;
/// How long a client may take to agree on the encryption.
const HANDSHAKE: Duration = Duration::from_secs(10);
/// How long an open connection may be silent before it is closed.
const IDLE: Duration = Duration::from_secs(60);
/// Most connections open at once, those still agreeing on the encryption included.
const CONNECTIONS: usize = 64;

pub fn run(address: Address, router: Router) -> Result<(), String> {
    let files = word::cert_files()?;
    let tls = match address.scheme {
        Scheme::Https => Some(certificate(&files)?),
        #[cfg(debug_assertions)]
        Scheme::Http => None,
    };
    let held = |e: io::Error| -> Result<(), String> {
        if e.kind() != io::ErrorKind::AddrInUse {
            return Err(format!("cannot listen on {}: {e}", address.socket()));
        }
        if word::identifies(&address, &files.cert) {
            println!("the Word service already runs on {}", address.origin());
            return Ok(());
        }
        let program = word::port_program(address.port).unwrap_or_else(|| "another program".into());
        Err(format!("port {} of the Word service is used by {program}; close it and start again", address.port))
    };
    let listener = match std::net::TcpListener::bind(address.socket()) {
        Ok(l) => l,
        Err(e) => return held(e),
    };
    // `localhost` may also be `::1`; a machine without IPv6 cannot listen there and needs no more
    let v6 = match std::net::TcpListener::bind(address.socket_v6()) {
        Ok(l) => Some(l),
        Err(e) if e.kind() == io::ErrorKind::AddrInUse => {
            // else this process would answer, and be named, as the one that holds the port
            drop(listener);
            return held(e);
        }
        Err(_) => None,
    };
    let failed = |e: io::Error| format!("cannot start the Word service: {e}");
    // one user, one pane: two threads are enough
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().map_err(failed)?;
    runtime
        .block_on(async {
            let mut listeners = Vec::new();
            for l in std::iter::once(listener).chain(v6) {
                l.set_nonblocking(true)?;
                listeners.push(TcpListener::from_std(l)?);
            }
            println!("Word service on {}", address.origin());
            serve(listeners, tls, router).await
        })
        .map_err(failed)
}

/// The certificate and the key that turning the Word pane on has made.
fn certificate(files: &CertFiles) -> Result<Arc<ServerConfig>, String> {
    const ENABLE: &str = "turn the Word pane on with `merlit word enable`";
    if let Some(missing) = [&files.cert, &files.key].into_iter().find(|f| !f.is_file()) {
        return Err(format!("the certificate of the Word pane is missing ({}); {ENABLE}", missing.display()));
    }
    let unusable = |why: String| {
        format!("the certificate of the Word pane cannot be used ({}: {why}); {ENABLE} again", files.cert.display())
    };
    let chain = CertificateDer::pem_file_iter(&files.cert)
        .and_then(Iterator::collect::<Result<Vec<_>, _>>)
        .map_err(|e| unusable(e.to_string()))?;
    let key = PrivateKeyDer::from_pem_file(&files.key).map_err(|e| unusable(format!("its key: {e}")))?;
    let config = ServerConfig::builder_with_provider(Arc::new(crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .and_then(|b| b.with_no_client_auth().with_single_cert(chain, key))
        .map_err(|e| unusable(e.to_string()))?;
    Ok(Arc::new(config))
}

/// Serve on every listener; the first one decides when it ends.
async fn serve(mut listeners: Vec<TcpListener>, tls: Option<Arc<ServerConfig>>, router: Router) -> io::Result<()> {
    let first = listeners.remove(0);
    let Some(config) = tls else {
        for l in listeners {
            tokio::spawn(axum::serve(l, router.clone()).into_future());
        }
        return axum::serve(first, router).await;
    };
    let address = first.local_addr()?;
    let (ready, incoming) = mpsc::channel(16);
    let (acceptor, permits) = (TlsAcceptor::from(config), Arc::new(Semaphore::new(CONNECTIONS)));
    for l in std::iter::once(first).chain(listeners) {
        tokio::spawn(accept(l, acceptor.clone(), ready.clone(), permits.clone()));
    }
    drop(ready);
    axum::serve(Encrypted { incoming, address }, router).await
}

type Connection = (Held<TlsStream<TcpStream>>, SocketAddr);

/// Accept connections and agree on the encryption of each on a task of its own, so that a client that says
/// nothing holds up no other. At most [`CONNECTIONS`] are open at once: a client that opens more waits.
async fn accept(
    listener: TcpListener,
    acceptor: TlsAcceptor,
    ready: mpsc::Sender<Connection>,
    permits: Arc<Semaphore>,
) {
    while !ready.is_closed() {
        let Ok(permit) = permits.clone().acquire_owned().await else { return };
        let Ok((stream, from)) = listener.accept().await else {
            // a client that left, or no handle free: go on
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let (handshake, ready) = (acceptor.accept(stream), ready.clone());
        tokio::spawn(async move {
            // a client that does not trust the certificate ends here
            if let Ok(Ok(stream)) = tokio::time::timeout(HANDSHAKE, handshake).await {
                let _ = ready.send((Held::new(stream, permit, IDLE), from)).await;
            }
        });
    }
}

/// A connection that holds its place among the open ones for as long as it lives, and fails when nothing is
/// read or written for `idle`.
struct Held<S> {
    stream: S,
    _permit: OwnedSemaphorePermit,
    idle: Duration,
    deadline: Pin<Box<Sleep>>,
}

impl<S> Held<S> {
    fn new(stream: S, permit: OwnedSemaphorePermit, idle: Duration) -> Self {
        Held { stream, _permit: permit, idle, deadline: Box::pin(tokio::time::sleep(idle)) }
    }

    /// Did the read or write give anything? Else, has the connection been quiet for too long?
    fn watch<T>(&mut self, cx: &mut Context<'_>, polled: Poll<io::Result<T>>) -> Poll<io::Result<T>> {
        match polled {
            Poll::Ready(done) => {
                let next = tokio::time::Instant::now() + self.idle;
                self.deadline.as_mut().reset(next);
                Poll::Ready(done)
            }
            Poll::Pending if self.deadline.as_mut().poll(cx).is_ready() => {
                Poll::Ready(Err(io::ErrorKind::TimedOut.into()))
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Held<S> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let polled = Pin::new(&mut self.stream).poll_read(cx, buf);
        self.watch(cx, polled)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Held<S> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        let polled = Pin::new(&mut self.stream).poll_write(cx, buf);
        self.watch(cx, polled)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

/// The connections of [`accept`], for axum.
struct Encrypted {
    incoming: mpsc::Receiver<Connection>,
    address: SocketAddr,
}

impl axum::serve::Listener for Encrypted {
    type Io = Held<TlsStream<TcpStream>>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> Connection {
        match self.incoming.recv().await {
            Some(connection) => connection,
            None => std::future::pending().await,
        }
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        Ok(self.address)
    }
}

/// `--data`, when given.
pub type Data = Arc<Option<PathBuf>>;

/// `more`: routes besides these, behind the same guard (the live check of debug builds).
pub fn router(data: Option<PathBuf>, address: Address, more: Router<Data>) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/search", get(search))
        .route(
            "/api/styles",
            get(list_styles).merge(post(add_style).layer(DefaultBodyLimit::max(merlit_cite::styles::SIZE_MAX))),
        )
        .route("/api/format", post(format))
        .route("/api/references", post(add_work).layer(DefaultBodyLimit::max(WORK_MAX)))
        .route("/api/open", post(open_work).layer(DefaultBodyLimit::max(WORK_MAX)))
        .route("/api/convert/preview", post(preview_conversion).layer(DefaultBodyLimit::max(FILE_MAX)))
        .route("/api/convert", post(confirm_conversion).layer(DefaultBodyLimit::max(FILE_MAX)))
        .merge(more)
        .fallback(file)
        .with_state(Arc::new(data))
        .layer(DefaultBodyLimit::max(BODY_MAX))
        // Added last, so it runs first and covers every route above.
        .layer(axum::middleware::from_fn_with_state(address, guard::guard))
}

pub fn error(status: StatusCode, why: impl Into<String>) -> Response {
    (status, Json(merlit_core::api::ApiError { error: why.into() })).into_response()
}

/// The pane's page and what it loads; not the Dashboard's page.
async fn file(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let served =
        path == word::PAGE || path == "merlit-icon.svg" || path.starts_with("assets/") || path.starts_with("word/");
    served
        .then(|| merlit_dashboard::web_file(path))
        .flatten()
        .unwrap_or_else(|| error(StatusCode::NOT_FOUND, "no such page"))
}

/// The Data root as it is set now.
fn root_of(data: &Data) -> Result<PathBuf, String> {
    let root = dataroot::resolve(data.as_deref())?;
    if !root.is_dir() {
        return Err(format!("the library folder {} is not there", root.display()));
    }
    Ok(root)
}

/// Why a request gets no answer.
#[derive(Debug)]
pub struct Refusal {
    pub status: StatusCode,
    pub why: String,
    /// The base has a work with this title and year: the user can accept it.
    pub likely: bool,
}

impl Refusal {
    pub fn new(status: StatusCode, why: String) -> Refusal {
        Refusal { status, why, likely: false }
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        #[derive(Serialize)]
        struct No {
            error: String,
            #[serde(skip_serializing_if = "std::ops::Not::not")]
            likely: bool,
        }
        (self.status, Json(No { error: self.why, likely: self.likely })).into_response()
    }
}

/// Work on the Data root on a blocking thread; 503 when there is none.
async fn on_root<T: Serialize + Send + 'static>(
    data: Data,
    op: impl FnOnce(&Path) -> Result<T, Refusal> + Send + 'static,
) -> Response {
    let answer = tokio::task::spawn_blocking(move || {
        let root = root_of(&data).map_err(|why| Refusal::new(StatusCode::SERVICE_UNAVAILABLE, why))?;
        op(&root)
    });
    match answer.await {
        Ok(Ok(answer)) => Json(answer).into_response(),
        Ok(Err(no)) => no.into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Serialize)]
struct Health {
    service: &'static str,
    version: &'static str,
    /// The Data root; None with the reason in `problem`.
    root: Option<String>,
    problem: Option<String>,
}

async fn health(State(data): State<Data>) -> Json<Health> {
    // reads the disk
    let root = tokio::task::spawn_blocking(move || root_of(&data)).await.unwrap_or_else(|e| Err(e.to_string()));
    let (root, problem) = match root {
        Ok(root) => (Some(root.display().to_string()), None),
        Err(why) => (None, Some(why)),
    };
    Json(Health { service: word::SERVICE, version: merlit_cli::VERSION, root, problem })
}

#[derive(Deserialize)]
struct SearchParams {
    #[serde(default)]
    q: String,
    limit: Option<usize>,
}

/// Default and largest number of works one search gives.
const SEARCH_LIMIT: usize = 50;
const SEARCH_LIMIT_MAX: usize = 500;

async fn search(State(data): State<Data>, Query(p): Query<SearchParams>) -> Response {
    let limit = p.limit.unwrap_or(SEARCH_LIMIT).min(SEARCH_LIMIT_MAX);
    on_root(data, move |root| Ok(library::search(root, &p.q, limit))).await
}

#[derive(Serialize)]
struct Styles {
    styles: Vec<merlit_cite::StyleInfo>,
    /// The files of `styles/` that cannot be used.
    unusable: Vec<UnusableStyle>,
}

#[derive(Serialize)]
struct UnusableStyle {
    file: String,
    why: String,
}

async fn list_styles(State(data): State<Data>) -> Response {
    on_root(data, |root| {
        let (styles, unusable) = merlit_cite::styles::list(&DiskSource::new(root));
        Ok(Styles { styles, unusable: unusable.into_iter().map(|(file, why)| UnusableStyle { file, why }).collect() })
    })
    .await
}

#[derive(Deserialize)]
struct AddedStyle {
    /// The name of the user's file: only a hint for the one in `styles/`.
    #[serde(default)]
    file: String,
}

async fn add_style(
    State(data): State<Data>,
    Query(p): Query<AddedStyle>,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    on_file(data, body, "the file is too large for a CSL style", move |root, file| styles::add(root, &p.file, file))
        .await
}

/// Work on the Data root with the file that is the body.
async fn on_file<T: Serialize + Send + 'static>(
    data: Data,
    body: Result<Bytes, BytesRejection>,
    too_large: &str,
    op: impl FnOnce(&Path, &[u8]) -> Result<T, Refusal> + Send + 'static,
) -> Response {
    match body {
        Ok(bytes) => on_root(data, move |root| op(root, &bytes)).await,
        Err(why) if why.status() == StatusCode::PAYLOAD_TOO_LARGE => error(why.status(), too_large),
        Err(why) => error(why.status(), why.body_text()),
    }
}

const DOCUMENT_TOO_LARGE: &str = "the document is too large to convert";

async fn preview_conversion(State(data): State<Data>, body: Result<Bytes, BytesRejection>) -> Response {
    on_file(data, body, DOCUMENT_TOO_LARGE, convert::preview).await
}

#[derive(Deserialize)]
struct Confirmed {
    /// The id of the preview.
    preview: String,
}

async fn confirm_conversion(
    State(data): State<Data>,
    Query(p): Query<Confirmed>,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    on_file(data, body, DOCUMENT_TOO_LARGE, move |root, file| convert::confirm(root, file, &p.preview)).await
}

#[derive(Deserialize)]
struct AddedWork {
    key: String,
    work: WorkDetails,
    /// Also when the base has a work with this title and year: the user was told.
    #[serde(default)]
    accept_likely: bool,
}

async fn add_work(State(data): State<Data>, body: Result<Json<AddedWork>, JsonRejection>) -> Response {
    match body {
        Ok(Json(b)) => on_root(data, move |root| library::add(root, &b.key, &b.work, b.accept_likely)).await,
        Err(why) => error(why.status(), why.body_text()),
    }
}

#[derive(Deserialize)]
struct OpenedWork {
    key: String,
}

/// Starts `merlit app`: it opens the window, or brings the open one forward, on the work. It outlives this service.
/// The key only picks a work of the base: nothing of the request gets to the command line. 404: no such work.
async fn open_work(State(data): State<Data>, body: Result<Json<OpenedWork>, JsonRejection>) -> Response {
    let key = match body {
        Ok(Json(b)) => b.key,
        Err(why) => return error(why.status(), why.body_text()),
    };
    on_root(data.clone(), move |root| {
        let target = library::target(root, &key)
            .ok_or_else(|| Refusal::new(StatusCode::NOT_FOUND, "this work is not in your library any more".into()))?;
        std::env::current_exe()
            .and_then(|merlit| merlit_cli::spawn::gui(&merlit, app_arguments(data.as_deref(), &target)))
            .map_err(|e| Refusal::new(StatusCode::INTERNAL_SERVER_ERROR, format!("Merlit cannot be started: {e}")))
    })
    .await
}

/// `data`: the `--data` of this service, if any; else the window finds the library as this service does.
fn app_arguments(data: Option<&Path>, target: &Target) -> Vec<OsString> {
    let mut arguments = vec!["app".into()];
    if let Some(data) = data {
        arguments.extend(["--data".into(), data.into()]);
    }
    arguments.push(format!("{}{target}", open::OPTION).into());
    arguments
}

/// 404: the style is not on this computer or cannot be used; 422: the document cannot be formatted.
async fn format(State(data): State<Data>, body: Result<Json<library::Document>, JsonRejection>) -> Response {
    let document = match body {
        Ok(Json(document)) => document,
        Err(why) => return error(why.status(), why.body_text()),
    };
    on_root(data, move |root| {
        let style = merlit_cite::styles::load(&DiskSource::new(root), &document.style)
            .map_err(|why| Refusal::new(StatusCode::NOT_FOUND, why))?;
        library::format(root, &style, &document.citations)
            .map_err(|why| Refusal::new(StatusCode::UNPROCESSABLE_ENTITY, why))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{HeaderMap, Request};
    use http_body_util::BodyExt;
    use serde_json::{json, Value};
    use tower::ServiceExt;

    fn fixture() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixture")
    }

    async fn ask(root: PathBuf, request: Request<Body>) -> (StatusCode, HeaderMap, String) {
        let answer = router(Some(root), Address::default(), Router::new()).oneshot(request).await.unwrap();
        let (status, headers) = (answer.status(), answer.headers().clone());
        (status, headers, String::from_utf8_lossy(&answer.into_body().collect().await.unwrap().to_bytes()).into_owned())
    }

    /// A request of the pane.
    fn own(method: &str, path: &str, body: impl Into<Body>) -> Request<Body> {
        let address = Address::default();
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", address.host())
            .header("origin", address.origin());
        request.header("content-type", "application/json").body(body.into()).unwrap()
    }

    // scenario: word-citations/Pane works with the Dashboard closed
    #[tokio::test]
    async fn search_styles_and_formatting_answer_from_the_data_root() {
        let (status, _, body) = ask(fixture(), own("GET", "/api/search?q=testauthor%20synthetic", "")).await;
        let found: Value = serde_json::from_str(&body).unwrap();
        assert_eq!((status, &found["hits"][0]["key"]), (StatusCode::OK, &json!("Testauthor_2099")), "{body}");

        let (_, _, body) = ask(fixture(), own("GET", "/api/styles", "")).await;
        let styles: Value = serde_json::from_str(&body).unwrap();
        assert!(styles["styles"].as_array().unwrap().iter().any(|s| s["id"] == "apa"), "{body}");

        let document =
            json!({ "style": "apa", "citations": [{ "items": [{ "key": "Testauthor_2099", "page": "3" }] }] });
        let (status, _, body) = ask(fixture(), own("POST", "/api/format", document.to_string())).await;
        let text: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            (status, &text["citations"][0]["runs"][0]["text"]),
            (StatusCode::OK, &json!("(Testauthor & Example, 2099, p. 3)")),
            "{body}"
        );
    }

    #[tokio::test]
    async fn refusals_say_why() {
        let style = json!({ "style": "nope", "citations": [] });
        let unknown = json!({ "style": "apa", "citations": [{ "items": [{ "key": "Nobody_1900" }] }] });
        let cases = [
            (fixture(), own("POST", "/api/format", style.to_string()), StatusCode::NOT_FOUND, "nope"),
            (
                fixture(),
                own("POST", "/api/format", unknown.to_string()),
                StatusCode::UNPROCESSABLE_ENTITY,
                "Nobody_1900",
            ),
            (fixture(), own("POST", "/api/format", "{"), StatusCode::BAD_REQUEST, "JSON"),
            (fixture(), own("POST", "/api/format", " ".repeat(BODY_MAX + 1)), StatusCode::PAYLOAD_TOO_LARGE, "limit"),
            (
                fixture(),
                own("POST", "/api/styles?file=x.csl", "<html/>"),
                StatusCode::UNPROCESSABLE_ENTITY,
                "x.csl cannot be used",
            ),
            (
                fixture(),
                own("POST", "/api/styles?file=x.csl", " ".repeat(merlit_cite::styles::SIZE_MAX + 1)),
                StatusCode::PAYLOAD_TOO_LARGE,
                "too large for a CSL style",
            ),
            (
                fixture(),
                own("POST", "/api/references", " ".repeat(WORK_MAX + 1)),
                StatusCode::PAYLOAD_TOO_LARGE,
                "limit",
            ),
            (
                fixture(),
                own("POST", "/api/references", r#"{"key":"X","work":{"kind":"misc","fields":{}}}"#),
                StatusCode::UNPROCESSABLE_ENTITY,
                "no title",
            ),
            (
                fixture(),
                own("POST", "/api/open", r#"{"key":"--data=x"}"#),
                StatusCode::NOT_FOUND,
                "not in your library",
            ),
            (fixture(), own("POST", "/api/open", r#"{"target":"paper:x"}"#), StatusCode::UNPROCESSABLE_ENTITY, "key"),
            (
                fixture(),
                own("POST", "/api/convert/preview", "PK"),
                StatusCode::UNPROCESSABLE_ENTITY,
                "not a Word document",
            ),
            (
                fixture(),
                own("POST", "/api/convert/preview", vec![0; FILE_MAX + 1]),
                StatusCode::PAYLOAD_TOO_LARGE,
                "too large to convert",
            ),
            (
                fixture(),
                own("POST", "/api/convert?preview=x", convert::tests::document(false)),
                StatusCode::CONFLICT,
                "changed since the preview",
            ),
            (fixture().join("gone"), own("GET", "/api/search?q=a", ""), StatusCode::SERVICE_UNAVAILABLE, "gone"),
            (fixture(), own("GET", "/api/nothing", ""), StatusCode::NOT_FOUND, "no such page"),
        ];
        for (root, request, expected, why) in cases {
            let (status, _, body) = ask(root, request).await;
            let error = serde_json::from_str::<Value>(&body).unwrap()["error"].as_str().unwrap().to_string();
            assert!(status == expected && error.contains(why), "{expected} {why}: {status} {body}");
        }
    }

    #[tokio::test]
    async fn an_added_style_and_an_added_work_are_there_for_the_next_request() {
        let root = std::env::temp_dir().join(format!("merlit-word-added-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let (status, _, body) =
            ask(root.clone(), own("POST", "/api/styles?file=..%2Fmine.csl", crate::styles::tests::PLAIN)).await;
        assert_eq!(
            (status, &serde_json::from_str::<Value>(&body).unwrap()["id"]),
            (StatusCode::OK, &json!("mine.csl")),
            "{body}"
        );
        let work = json!({ "kind": "misc", "fields": { "title": "Far away", "year": "1999" } });
        let mut add = json!({ "key": "Far_1999", "work": work });
        assert_eq!(ask(root.clone(), own("POST", "/api/references", add.to_string())).await.0, StatusCode::OK);
        let document =
            json!({ "style": "mine.csl", "citations": [{ "items": [{ "key": "Far_1999", "work": work }] }] });
        let (_, _, body) = ask(root.clone(), own("POST", "/api/format", document.to_string())).await;
        let text: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            (&text["citations"][0]["runs"][0]["text"], &text["works"][0]["shown"]["source"]),
            (&json!("<Far away>"), &json!("listed")),
            "{body}"
        );
        add["key"] = json!("Other");
        let (status, _, body) = ask(root.clone(), own("POST", "/api/references", add.to_string())).await;
        assert!(status == StatusCode::UNPROCESSABLE_ENTITY && body.ends_with(",\"likely\":true}"), "{body}");
        std::fs::remove_dir_all(&root).unwrap();
    }

    // scenario: word-citations/Confirmed conversion
    #[tokio::test]
    async fn a_document_larger_than_other_requests_is_converted_after_its_preview() {
        let root = convert::tests::base("route");
        // stands for the images of a document: bytes before the zip are no part of it
        let file = [vec![0; BODY_MAX + 1], convert::tests::document(false)].concat();
        let (status, _, body) = ask(root.clone(), own("POST", "/api/convert/preview", file.clone())).await;
        let seen: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            (status, &seen["to_add"][0]["key"], &seen["converted"]),
            (StatusCode::OK, &json!("Doe_2019"), &json!(1)),
            "{body}"
        );
        let confirm = format!("/api/convert?preview={}", seen["id"].as_str().unwrap());
        let (status, _, body) = ask(root.clone(), own("POST", &confirm, file)).await;
        assert!(status == StatusCode::OK && body.starts_with("{\"document\":\""), "{}", &body[..200.min(body.len())]);
        assert!(root.join("references.bib").is_file());
        std::fs::remove_dir_all(&root).unwrap();
        // the pane refuses a larger file before it reads it
        assert!(include_str!("../../../dashboard/web/src/word/service.ts")
            .contains(&format!("DOCUMENT_MAX = {} * 1024 * 1024;", FILE_MAX >> 20)));
    }

    // scenario: word-citations/Pane opens the paper in Merlit
    #[test]
    fn the_window_is_started_with_one_argument_for_the_work() {
        let target = Target::Paper("--data x \"y".into());
        assert_eq!(app_arguments(None, &target), ["app", "--open=paper:--data x \"y"]);
        assert_eq!(
            app_arguments(Some(Path::new("D:\\base")), &target),
            ["app", "--data", "D:\\base", "--open=paper:--data x \"y"]
        );
    }

    // scenario: word-citations/Foreign page is refused
    #[tokio::test]
    async fn a_foreign_page_gets_nothing_from_any_route() {
        let routes = [
            ("GET", "/word.html"),
            ("GET", "/merlit-icon.svg"),
            ("GET", "/api/health"),
            ("GET", "/api/search?q=testauthor"),
            ("GET", "/api/styles"),
            ("POST", "/api/styles?file=x.csl"),
            ("POST", "/api/references"),
            ("POST", "/api/open"),
            ("POST", "/api/convert/preview"),
            ("POST", "/api/convert?preview=x"),
            ("POST", "/api/format"),
            ("OPTIONS", "/api/format"),
            ("GET", "/nothing"),
        ];
        for (method, path) in routes {
            for (name, value) in
                [("host", "evil.example"), ("origin", "https://evil.example"), ("sec-fetch-site", "cross-site")]
            {
                let mut request = own(method, path, "{}");
                request.headers_mut().insert(name, value.parse().unwrap());
                let (status, headers, body) = ask(fixture(), request).await;
                assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path} {name}");
                assert!(
                    body.starts_with("{\"error\":\"only the Word pane")
                        && !headers.contains_key("access-control-allow-origin"),
                    "{body}"
                );
            }
        }
    }

    #[tokio::test]
    async fn the_page_is_served_with_its_policy_and_the_dashboard_is_not() {
        let (status, headers, page) = ask(fixture(), own("GET", "/word.html", "")).await;
        assert_eq!(status, StatusCode::OK);
        assert!(page.contains("https://appsforoffice.microsoft.com/lib/1/hosted/office.js"), "{page}");
        assert!(headers["content-type"].to_str().unwrap().starts_with("text/html"));
        assert!(headers["content-security-policy"].to_str().unwrap().contains("default-src 'none'"));
        // the policy runs no code written in the page
        assert_eq!(page.matches("<script").count(), page.matches(" src=\"").count(), "{page}");
        for path in ["/", "/index.html", "/pdfjs/pdf.mjs"] {
            assert_eq!(ask(fixture(), own("GET", path, "")).await.0, StatusCode::NOT_FOUND, "{path}");
        }
        assert_eq!(headers["cache-control"], "no-store");
        assert_eq!(ask(fixture(), own("GET", "/api/styles", "")).await.1["cache-control"], "no-store");
        for icon in [16, 32, 64, 80] {
            let (status, headers, _) = ask(fixture(), own("GET", &format!("/word/icon-{icon}.png"), "")).await;
            assert_eq!(status, StatusCode::OK);
            assert!(
                !headers.contains_key("cache-control"),
                "Office shows a generic image for an icon sent with no-store"
            );
        }
    }

    /// A certificate for localhost that cannot sign others, in a folder of the test.
    fn made(name: &str) -> CertFiles {
        let dir = std::env::temp_dir().join(format!("merlit-word-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let made = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
        let files = CertFiles { cert: dir.join("cert.pem"), key: dir.join("key.pem") };
        std::fs::write(&files.cert, made.cert.pem()).unwrap();
        std::fs::write(&files.key, made.signing_key.serialize_pem()).unwrap();
        files
    }

    #[test]
    fn a_client_that_trusts_only_the_certificate_is_answered_and_another_is_refused() {
        let (files, other) = (made("trusted"), made("other"));
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let listener = runtime.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
        let address = Address { port: listener.local_addr().unwrap().port(), ..Address::default() };
        let config = certificate(&files).unwrap();
        runtime.spawn(serve(vec![listener], Some(config), router(Some(fixture()), address, Router::new())));
        // a client that never speaks holds up nobody
        let _silent = std::net::TcpStream::connect(address.socket()).unwrap();

        assert!(word::answers(&address, &files.cert));
        assert!(!word::answers(&address, &other.cert), "the certificate of another program");

        let client = |trusted: Option<&Path>| {
            let mut b = reqwest::blocking::Client::builder()
                .no_proxy()
                .tls_built_in_root_certs(false)
                .resolve("localhost", address.socket());
            if let Some(cert) = trusted {
                b = b.add_root_certificate(reqwest::Certificate::from_pem(&std::fs::read(cert).unwrap()).unwrap());
            }
            b.build().unwrap()
        };
        let url = format!("{}/{}", address.origin(), word::PAGE);
        let page = client(Some(&files.cert)).get(&url).send().unwrap();
        assert!(page.status().is_success() && page.text().unwrap().contains("office.js"));
        assert!(client(None).get(&url).send().unwrap_err().is_connect());
        assert!(client(None).get(url.replace("https://", "http://")).send().is_err(), "no plain HTTP");
        for f in [files, other] {
            std::fs::remove_dir_all(f.cert.parent().unwrap()).unwrap();
        }
    }

    #[tokio::test]
    async fn a_silent_connection_ends_and_gives_its_place_back() {
        use tokio::io::AsyncReadExt;
        let permits = Arc::new(Semaphore::new(1));
        let (client, server) = tokio::io::duplex(64);
        let mut held = Held::new(server, permits.clone().acquire_owned().await.unwrap(), Duration::from_millis(50));
        assert_eq!(permits.available_permits(), 0, "the place is taken");
        let error = held.read(&mut [0u8; 8]).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        drop(held);
        assert_eq!(permits.available_permits(), 1, "the place is free again");
        drop(client);
    }

    #[test]
    fn a_missing_or_broken_certificate_is_explained() {
        let files = made("broken");
        std::fs::write(&files.key, "no key").unwrap();
        let why = certificate(&files).unwrap_err();
        assert!(why.contains("cannot be used") && why.contains("`merlit word enable`"), "{why}");
        std::fs::remove_file(&files.key).unwrap();
        let why = certificate(&files).unwrap_err();
        assert!(why.contains("is missing") && why.contains("key.pem"), "{why}");
        std::fs::remove_dir_all(files.cert.parent().unwrap()).unwrap();
    }
}
