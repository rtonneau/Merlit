//! The live check of the pane in a real Word (`tools/word-live-check.ps1`), in debug builds only: with
//! `merlit word serve --check <folder>` the page also runs the steps of `tools/word-live-check.js`, which use the
//! pane as a user does and report here. In the folder:
//!
//! - `manifest.xml`, written at the start: the manifest of this address under an id of its own, so that the check
//!   never meets the add-in of the user;
//! - `steps.js`, put there by the script;
//! - `report.jsonl`: what the steps report, one line each;
//! - `requests.log`: every request with its answer, to see what Word itself asks and what the guard says.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::Request;
use axum::http::{header, StatusCode};
use axum::middleware::Next;
use axum::response::Html;
use axum::routing::{get, post};
use axum::Router;
use merlit_cli::word::{self, manifest, Address};

const ID: &str = "6f1c3a52-7d0e-4b0c-9a57-2f1f5c0e8a03";

fn append(file: &Path, line: &str) {
    let written = OpenOptions::new().create(true).append(true).open(file).and_then(|mut f| writeln!(f, "{line}"));
    if let Err(e) = written {
        eprintln!("{}: {e}", file.display());
    }
}

/// The routes of the check, behind the guard as all others.
pub fn routes<S: Clone + Send + Sync + 'static>(dir: PathBuf, address: &Address) -> Result<Router<S>, String> {
    let file = dir.join("manifest.xml");
    std::fs::write(&file, manifest::text(address).replace(manifest::ID, ID))
        .map_err(|e| format!("{}: {e}", file.display()))?;
    let page = || async {
        let page = merlit_dashboard::web_file(word::PAGE).ok_or(StatusCode::NOT_FOUND)?;
        let page =
            axum::body::to_bytes(page.into_body(), usize::MAX).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let steps = "<script type=\"module\" src=\"/api/check/steps.js\"></script></body>";
        Ok::<_, StatusCode>(Html(String::from_utf8_lossy(&page).replace("</body>", steps)))
    };
    let steps = dir.join("steps.js");
    let steps = move || async move {
        let text = std::fs::read_to_string(steps).map_err(|e| (StatusCode::NOT_FOUND, e.to_string()))?;
        Ok::<_, (StatusCode, String)>(([(header::CONTENT_TYPE, "text/javascript")], text))
    };
    let report = move |body: String| async move {
        append(&dir.join("report.jsonl"), &body);
        StatusCode::OK
    };
    Ok(Router::new()
        .route(&format!("/{}", word::PAGE), get(page))
        .route("/api/check/steps.js", get(steps))
        .route("/api/check/report", post(report)))
}

/// Write each request and its answer to `requests.log`.
pub fn logged(router: Router, dir: &Path) -> Router {
    let file = Arc::new(dir.join("requests.log"));
    router.layer(axum::middleware::from_fn(move |request: Request, next: Next| {
        let file = file.clone();
        async move {
            let asked = {
                let header = |name: &str| {
                    request
                        .headers()
                        .get(name)
                        .map_or("-".into(), |v| String::from_utf8_lossy(v.as_bytes()).into_owned())
                };
                format!(
                    "{} {} site={} origin={}",
                    request.method(),
                    request.uri(),
                    header("sec-fetch-site"),
                    header("origin")
                )
            };
            let answer = next.run(request).await;
            append(&file, &format!("{} {asked}", answer.status().as_u16()));
            answer
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_check_never_takes_the_id_of_the_users_add_in() {
        let dir = std::env::temp_dir().join(format!("merlit-word-check-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let _ = routes::<()>(dir.clone(), &Address::default()).unwrap();
        let text = std::fs::read_to_string(dir.join("manifest.xml")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(text.contains(&format!("<Id>{ID}</Id>")) && !text.contains(manifest::ID), "{text}");
    }
}
