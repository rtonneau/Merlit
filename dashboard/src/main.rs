mod frontmatter;
mod issues;
mod papers;
mod search;
mod strip;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::{
    body::Body,
    extract::{Path as UrlPath, State},
    http::{header, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use clap::Parser;
use rust_embed::RustEmbed;
use serde_json::{json, Value};

#[derive(RustEmbed)]
#[folder = "web/dist"]
struct Assets;

#[derive(Parser)]
#[command(about = "Local dashboard for the LiterArthur knowledge base")]
struct Args {
    /// Port to listen on (127.0.0.1 only).
    #[arg(long, default_value_t = 7878)]
    port: u16,
    /// Repository root (default: current directory).
    #[arg(long)]
    root: Option<PathBuf>,
}

/// Environment variable naming the PDF store (read at startup).
const PDF_ROOT_VAR: &str = "LITERARTHUR_PDF_ROOT";

#[derive(Clone)]
struct AppState {
    root: Arc<PathBuf>,
    /// The PDF store, from `LITERARTHUR_PDF_ROOT`; None when unset or empty.
    pdf_root: Option<Arc<PathBuf>>,
    /// Full-text index of the base (kept current by a file watcher in `main`).
    search: Arc<search::SearchIndex>,
    /// Serialises ruling saves.
    write_lock: Arc<Mutex<()>>,
}

fn error(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "error": msg.into() }))).into_response()
}

async fn health(State(st): State<AppState>) -> Json<Value> {
    Json(json!({ "status": "ok", "root": st.root.display().to_string() }))
}

async fn list_papers(State(st): State<AppState>) -> Json<papers::Library> {
    let root = st.root.clone();
    let lib = tokio::task::spawn_blocking(move || papers::scan(&root))
        .await
        .unwrap_or_default();
    Json(lib)
}

#[derive(serde::Deserialize)]
struct SearchParams {
    q: Option<String>,
    limit: Option<usize>,
}

/// Default and largest number of hits one search returns.
const SEARCH_LIMIT: usize = 50;
const SEARCH_LIMIT_MAX: usize = 500;

async fn search(
    State(st): State<AppState>,
    axum::extract::Query(p): axum::extract::Query<SearchParams>,
) -> Response {
    let q = p.q.unwrap_or_default();
    let limit = p.limit.unwrap_or(SEARCH_LIMIT).min(SEARCH_LIMIT_MAX);
    let index = st.search.clone();
    match tokio::task::spawn_blocking(move || index.search(&q, limit)).await {
        Ok(r) => Json(r).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn list_issues(State(st): State<AppState>) -> Json<issues::IssueList> {
    let root = st.root.clone();
    let list = tokio::task::spawn_blocking(move || issues::list(&root))
        .await
        .unwrap_or_default();
    Json(list)
}

/// One issue plus the passage of its paper that it cites.
async fn get_issue(State(st): State<AppState>, UrlPath(id): UrlPath<String>) -> Response {
    let root = st.root.clone();
    let found = tokio::task::spawn_blocking(move || {
        issues::get(&root, &id).map(|i| {
            let ctx = issues::context(&root, &i);
            (i, ctx)
        })
    })
    .await
    .unwrap_or(None);
    match found {
        Some((issue, context)) => Json(json!({ "issue": issue, "context": context })).into_response(),
        None => error(StatusCode::NOT_FOUND, "no such issue"),
    }
}

#[derive(serde::Deserialize)]
struct Ruling {
    text: String,
}

async fn save_ruling(
    State(st): State<AppState>,
    UrlPath(id): UrlPath<String>,
    Json(ruling): Json<Ruling>,
) -> Response {
    let root = st.root.clone();
    let lock = st.write_lock.clone();
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let res = tokio::task::spawn_blocking(move || {
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        issues::decide(&root, &id, &ruling.text, &today)
    })
    .await;
    match res {
        Ok(Ok(issue)) => Json(json!({ "issue": issue })).into_response(),
        Ok(Err(issues::RulingError::NotFound)) => error(StatusCode::NOT_FOUND, "no such issue"),
        Ok(Err(issues::RulingError::Invalid(m))) => error(StatusCode::UNPROCESSABLE_ENTITY, m),
        Ok(Err(issues::RulingError::Io(m))) => error(StatusCode::INTERNAL_SERVER_ERROR, m),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// Stream a paper's PDF from the PDF store.
async fn get_pdf(State(st): State<AppState>, UrlPath(folder): UrlPath<String>) -> Response {
    let Some(pdf_root) = st.pdf_root.clone() else {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("{PDF_ROOT_VAR} is not set: set it to the PDF store folder and restart the dashboard"),
        );
    };
    let root = st.root.clone();
    let path = match tokio::task::spawn_blocking(move || issues::pdf_path(&root, &pdf_root, &folder))
        .await
    {
        Ok(Ok(p)) => p,
        Ok(Err((code, msg))) => {
            return error(StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_REQUEST), msg)
        }
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    let file = match tokio::fs::File::open(&path).await {
        Ok(f) => f,
        Err(e) => return error(StatusCode::NOT_FOUND, format!("cannot open the PDF: {e}")),
    };
    let len = file.metadata().await.map(|m| m.len()).ok();
    let body = Body::from_stream(tokio_util::io::ReaderStream::new(file));
    let mut res = Response::new(body);
    res.headers_mut()
        .insert(header::CONTENT_TYPE, "application/pdf".parse().unwrap());
    if let Some(len) = len {
        res.headers_mut().insert(header::CONTENT_LENGTH, len.into());
    }
    res
}

async fn static_handler(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    match Assets::get(path) {
        Some(file) => {
            let mime = mime_guess::from_path(path).first_or_octet_stream();
            ([(header::CONTENT_TYPE, mime.to_string())], file.data).into_response()
        }
        None if path.starts_with("api/") || path.contains('.') => {
            StatusCode::NOT_FOUND.into_response()
        }
        // SPA fallback.
        None => match Assets::get("index.html") {
            Some(f) => ([(header::CONTENT_TYPE, "text/html")], f.data).into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        },
    }
}

fn pdf_root_from_env() -> Option<PathBuf> {
    std::env::var_os(PDF_ROOT_VAR)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// The app with its own search index of `root` (no file watcher; `main` adds one).
#[cfg(test)]
fn app(root: PathBuf) -> Router {
    app_with(root, pdf_root_from_env())
}

#[cfg(test)]
fn app_with(root: PathBuf, pdf_root: Option<PathBuf>) -> Router {
    let index = Arc::new(search::SearchIndex::build(&root));
    router(root, pdf_root, index)
}

fn router(root: PathBuf, pdf_root: Option<PathBuf>, index: Arc<search::SearchIndex>) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/papers", get(list_papers))
        .route("/api/search", get(search))
        .route("/api/issues", get(list_issues))
        .route("/api/issues/{id}", get(get_issue))
        .route("/api/issues/{id}/ruling", post(save_ruling))
        .route("/api/pdf/{folder}", get(get_pdf))
        .fallback(static_handler)
        .with_state(AppState {
            root: Arc::new(root),
            pdf_root: pdf_root.map(Arc::new),
            search: index,
            write_lock: Arc::new(Mutex::new(())),
        })
}

#[tokio::main]
async fn main() {
    let args = Args::parse();
    let root = args
        .root
        .unwrap_or_else(|| std::env::current_dir().expect("current dir"));
    let root = root.canonicalize().unwrap_or(root);
    // Loopback only: no option for another host.
    let addr = SocketAddr::from(([127, 0, 0, 1], args.port));
    let listener = tokio::net::TcpListener::bind(addr).await.unwrap_or_else(|e| {
        eprintln!("cannot bind {addr}: {e}");
        std::process::exit(1);
    });
    println!(
        "LiterArthur dashboard on http://{addr} (root {})",
        root.display()
    );
    // Index the base, then keep the index current while the server runs.
    let index = Arc::new(search::SearchIndex::build(&root));
    println!("indexed {} files", index.file_count());
    let _watch = match search::watch(index.clone()) {
        Ok(w) => Some(w),
        Err(e) => {
            eprintln!("file watcher not started, the search index will not follow changes: {e}");
            None
        }
    };
    let router = router(root, pdf_root_from_env(), index);
    axum::serve(listener, router).await.expect("server");
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    #[tokio::test]
    async fn health_returns_root() {
        let res = app(PathBuf::from("/some/root"))
            .oneshot(Request::get("/api/health").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let v: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(v["root"], "/some/root");
    }

    #[tokio::test]
    async fn papers_endpoint_lists_cards() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf();
        let n = std::fs::read_dir(root.join("papers"))
            .unwrap()
            .flatten()
            .filter(|e| e.path().join("card.md").is_file())
            .count();
        let res = app(root)
            .oneshot(Request::get("/api/papers").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let v: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(v["papers"].as_array().unwrap().len(), n);
        assert!(v["errors"].as_array().unwrap().is_empty());
    }

    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    async fn call(router: Router, req: Request<Body>) -> (StatusCode, Vec<u8>, axum::http::HeaderMap) {
        let res = router.oneshot(req).await.unwrap();
        let status = res.status();
        let headers = res.headers().clone();
        let bytes = res.into_body().collect().await.unwrap().to_bytes().to_vec();
        (status, bytes, headers)
    }

    /// A repo with one paper (page markers 1 and 2) and one open issue citing p. 2.
    fn fixture(name: &str) -> PathBuf {
        let root = tmp(name);
        let p = root.join("papers/2099_T_p");
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(p.join("card.md"), "---\nkey: T_2099\ntitle: T\ntopic: UHDR\n---\n").unwrap();
        std::fs::write(p.join("2099_T_p.lite.md"), "<!-- page 1 -->\n\nFirst.\n\n<!-- page 2 -->\n\nSecond.\n").unwrap();
        std::fs::create_dir_all(root.join("issues")).unwrap();
        std::fs::write(
            root.join("issues/2026-01-01_x.md"),
            "---\nstatus: open\npaper: 2099_T_p\n---\n# Title\n\nSee PDF p. 2.\n",
        )
        .unwrap();
        std::fs::write(root.join("issues/README.md"), "# Issues\n").unwrap();
        root
    }

    #[tokio::test]
    async fn issues_endpoints_list_show_and_rule() {
        let root = fixture("api-issues");
        let r = || app_with(root.clone(), None);
        let (st, body, _) = call(r(), Request::get("/api/issues").body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::OK);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["issues"].as_array().unwrap().len(), 1);
        let i = &v["issues"][0];
        assert_eq!(i["status"], "open");
        assert_eq!(i["paper"], "2099_T_p");
        assert_eq!(i["title"], "Title");
        assert!(i["body"].as_str().unwrap().contains("PDF p. 2"));
        assert!(i["task"].is_null());

        let (st, body, _) = call(r(), Request::get("/api/issues/2026-01-01_x").body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::OK);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["context"]["page"], 2);
        assert_eq!(v["context"]["passage"], "Second.");
        assert_eq!(v["context"]["folder"], "2099_T_p");

        let (st, _, _) = call(r(), Request::get("/api/issues/nope").body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::NOT_FOUND);

        let rule = |text: &str| {
            Request::post("/api/issues/2026-01-01_x/ruling")
                .header("content-type", "application/json")
                .body(Body::from(json!({ "text": text }).to_string()))
                .unwrap()
        };
        let (st, _, _) = call(r(), rule("   ")).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        let (st, body, _) = call(r(), rule("Fix the card.")).await;
        assert_eq!(st, StatusCode::OK);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["issue"]["status"], "decided");
        let on_disk = std::fs::read_to_string(root.join("issues/2026-01-01_x.md")).unwrap();
        assert!(on_disk.contains("status: decided\n"));
        assert!(on_disk.contains("\n## Decision\n\n**Ruling (user, "));
        assert!(on_disk.ends_with("Fix the card.\n"));
        // a second ruling is refused
        let (st, _, _) = call(r(), rule("Again.")).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn pdf_endpoint_streams_and_refuses() {
        let root = fixture("api-pdf-repo");
        let store = tmp("api-pdf-store");
        // unset variable: a clear error
        let (st, body, _) = call(app_with(root.clone(), None), Request::get("/api/pdf/2099_T_p").body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);
        assert!(String::from_utf8_lossy(&body).contains("LITERARTHUR_PDF_ROOT"));

        let r = || app_with(root.clone(), Some(store.clone()));
        let get = |u: &str| Request::get(u).body(Body::empty()).unwrap();
        // store has no PDF yet
        let (st, _, _) = call(r(), get("/api/pdf/2099_T_p")).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let dir = store.join("papers/2099_T_p/not_to_use");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("2099_T_p.pdf"), b"%PDF-1.4 test").unwrap();
        // a file outside the store that traversal would reach
        std::fs::write(store.join("secret.pdf"), b"secret").unwrap();
        let (st, body, h) = call(r(), get("/api/pdf/2099_T_p")).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(body, b"%PDF-1.4 test");
        assert_eq!(h[header::CONTENT_TYPE], "application/pdf");
        assert_eq!(h[header::CONTENT_LENGTH], "13");
        for bad in ["/api/pdf/..", "/api/pdf/%2e%2e", "/api/pdf/..%2fsecret", "/api/pdf/..%5Csecret", "/api/pdf/unknown"] {
            let (st, body, _) = call(r(), get(bad)).await;
            assert_ne!(st, StatusCode::OK, "{bad}");
            assert_ne!(body, b"secret", "{bad}");
        }
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&store);
    }

    #[tokio::test]
    async fn pdfjs_is_vendored_and_served_as_javascript() {
        for f in ["/pdfjs/pdf.min.mjs", "/pdfjs/pdf.worker.min.mjs"] {
            let (st, body, h) = call(app_with(PathBuf::from("."), None), Request::get(f).body(Body::empty()).unwrap()).await;
            assert_eq!(st, StatusCode::OK, "{f}");
            assert!(body.len() > 100_000, "{f}");
            let ct = h[header::CONTENT_TYPE].to_str().unwrap().to_string();
            assert!(ct.contains("javascript"), "{f}: {ct}");
        }
    }

    #[tokio::test]
    async fn search_endpoint_finds_latex_written_text() {
        let root = fixture("api-search");
        std::fs::write(
            root.join("papers/2099_T_p/2099_T_p.lite.md"),
            "<!-- page 1 -->\n\nFirst.\n\n<!-- page 2 -->\n\nA 2 \\( \\mu \\) m foil.\n",
        )
        .unwrap();
        let r = || app_with(root.clone(), None);
        let get = |u: &str| Request::get(u).body(Body::empty()).unwrap();
        let (st, body, _) = call(r(), get("/api/search?q=2%20%C2%B5m")).await;
        assert_eq!(st, StatusCode::OK);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["total"], 1);
        let h = &v["hits"][0];
        assert_eq!(h["file"], "papers/2099_T_p/2099_T_p.lite.md");
        assert_eq!(h["paper"], "2099_T_p");
        assert_eq!(h["page"], 2);
        assert_eq!(h["matched"], "2 \\( \\mu \\) m");
        // case-insensitive, and no q is an empty result, not an error
        let (_, body, _) = call(r(), get("/api/search?q=FIRST")).await;
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["hits"][0]["page"], 1);
        let (st, body, _) = call(r(), get("/api/search")).await;
        assert_eq!(st, StatusCode::OK);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["total"], 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn serves_index() {
        let res = app(PathBuf::from("."))
            .oneshot(Request::get("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }
}
