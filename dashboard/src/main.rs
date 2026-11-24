mod frontmatter;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use axum::{
    extract::State,
    http::{header, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::get,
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

#[derive(Clone)]
struct AppState {
    root: Arc<PathBuf>,
}

async fn health(State(st): State<AppState>) -> Json<Value> {
    Json(json!({ "status": "ok", "root": st.root.display().to_string() }))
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

fn app(root: PathBuf) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .fallback(static_handler)
        .with_state(AppState {
            root: Arc::new(root),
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
    axum::serve(listener, app(root)).await.expect("server");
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
    async fn serves_index() {
        let res = app(PathBuf::from("."))
            .oneshot(Request::get("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }
}
