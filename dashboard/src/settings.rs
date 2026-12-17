//! Machine settings, server side. Reading, writing and the `Settings` type are the CLI crate's
//! `merlit_cli::settings` (`env/<MACHINE>/settings.toml`, ADR 0002), shared with the
//! `merlit settings` command; what is here is the validation the Settings view needs. The
//! file is read on every request, so an edit (from the Settings view or by hand) applies without a
//! restart. Writing it never commits.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use merlit_cli::word::setup::{Action, Status};

use crate::dto::{sorted, WordPaneView};

pub use merlit_cli::settings::{
    load, machine_name, save, Settings, DEFAULT_INGEST_BUDGET, DEFAULT_PDFCRAFT, ENV_DIR, FILE_NAME, PDFCRAFT,
    SIDE_BAR_ENTRIES, SYSTEM, THEMES,
};
// Only the tests build a `Viewer` or ask where the file is.
#[cfg(test)]
pub use merlit_cli::settings::{path, Viewer};

/// Problems with the values, as (field, message); empty when all set values are usable.
pub fn validate(s: &Settings) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    if let Some(exe) = s.pdfcraft_exe() {
        if !exe.is_file() {
            out.push(("pdfcraft_exe", format!("{} is not a file", exe.display())));
        }
    }
    if let Some(exe) = s.digiplot_exe() {
        if !exe.is_file() {
            out.push(("digiplot_exe", format!("{} is not a file", exe.display())));
        }
    }
    let mut names = std::collections::HashSet::new();
    for v in &s.viewers {
        let name = v.name.trim();
        if name.is_empty() {
            out.push(("viewers", "a viewer has no name".to_string()));
        } else if name.eq_ignore_ascii_case(PDFCRAFT) || name.eq_ignore_ascii_case(SYSTEM) {
            out.push(("viewers", format!("{name} is a built-in entry; pick another name")));
        } else if !names.insert(name.to_lowercase()) {
            out.push(("viewers", format!("two viewers are named {name}")));
        } else if !Path::new(v.exe.trim()).is_file() {
            out.push(("viewers", format!("{name}: {} is not a file", v.exe.trim())));
        }
    }
    if let Some(b) = s.ingest_budget_usd {
        if !(b > 0.0 && b <= 100.0) {
            out.push(("ingest_budget_usd", format!("{b} is not between 0 and 100 USD")));
        }
    }
    if let Some(theme) = s.theme() {
        if !THEMES.contains(&theme) {
            out.push(("theme", format!("{theme} is not one of system, light, dark")));
        }
    }
    for entry in &s.side_bar_hidden {
        if !SIDE_BAR_ENTRIES.contains(&entry.as_str()) {
            out.push(("side_bar_hidden", format!("{entry} is not a side bar entry: all, recent or uncollected")));
        }
    }
    if let Some(mailto) = s.crossref_mailto() {
        if crate::authors::check_email(mailto).is_err() {
            out.push(("crossref_mailto", format!("{mailto} is not an e-mail address of the form local@domain.tld")));
        }
    }
    out
}

// ---- The Word pane (Settings view): `merlit_cli::word::setup`, the function of `merlit word` ----

/// Turns the Word pane on or off, or looks at it. Turning it on can wait for minutes on a question of Windows.
pub type WordSetup = fn(Action) -> Result<Status, String>;

#[cfg(not(test))]
const WORD_SETUP: WordSetup = merlit_cli::word::setup::run;
/// In tests: never the account of the user.
#[cfg(test)]
const WORD_SETUP: WordSetup = |_| Err("the tests have no Word pane".into());

pub struct WordPane {
    setup: WordSetup,
    /// Word and its pane are on Windows only; elsewhere the Settings view does not show them.
    available: bool,
    /// It is being turned on or off.
    busy: AtomicBool,
}

impl Default for WordPane {
    fn default() -> Self {
        WordPane { setup: WORD_SETUP, available: cfg!(windows), busy: AtomicBool::new(false) }
    }
}

/// The only change that runs; its end lets the next one start, also when it panics.
struct Change(Arc<WordPane>);

impl Change {
    fn begin(pane: &Arc<WordPane>) -> Option<Change> {
        (!pane.busy.swap(true, Ordering::AcqRel)).then(|| Change(pane.clone()))
    }
}

impl Drop for Change {
    fn drop(&mut self) {
        self.0.busy.store(false, Ordering::Release);
    }
}

fn word_view(pane: &WordPane, s: Option<Status>, busy: bool) -> WordPaneView {
    WordPaneView {
        available: pane.available,
        busy,
        turned_on: s.as_ref().is_some_and(Status::turned_on),
        complete: s.as_ref().is_some_and(Status::on),
        certificate: s.as_ref().is_some_and(|s| s.certificate),
        registered: s.as_ref().is_some_and(|s| s.registered),
        sign_in: s.as_ref().is_some_and(|s| s.sign_in),
        running: s.as_ref().is_some_and(|s| s.running),
        ends_soon: s.as_ref().is_some_and(|s| s.ends_soon),
        expires: s.as_ref().and_then(|s| s.expires).map(|end| end.format("%Y-%m-%d").to_string()),
        notes: s.map(|s| s.notes).unwrap_or_default(),
    }
}

fn word_answer(view: Result<Result<WordPaneView, String>, tokio::task::JoinError>) -> Response {
    match view.unwrap_or_else(|e| Err(e.to_string())) {
        Ok(view) => sorted(&view).into_response(),
        Err(why) => crate::error(StatusCode::INTERNAL_SERVER_ERROR, why),
    }
}

/// The Word pane as it is now.
pub async fn word_pane(State(pane): State<Arc<WordPane>>) -> Response {
    let look = move || {
        // not looked at during a change: its parts come and go
        let busy = pane.busy.load(Ordering::Acquire);
        let status = if pane.available && !busy { Some((pane.setup)(Action::Status)?) } else { None };
        Ok(word_view(&pane, status, busy))
    };
    word_answer(tokio::task::spawn_blocking(look).await)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WordBody {
    on: bool,
}

/// Turn the Word pane on (also to renew or repair it) or off; refused (409) while a change runs. The change goes on
/// to its end when the page stops waiting.
pub async fn set_word_pane(State(pane): State<Arc<WordPane>>, Json(body): Json<WordBody>) -> Response {
    let Some(change) = Change::begin(&pane) else {
        return crate::error(
            StatusCode::CONFLICT,
            "the Word pane is being turned on or off already; answer the window of Windows first",
        );
    };
    let run = move || {
        let change = change;
        let status = (change.0.setup)(if body.on { Action::Enable } else { Action::Disable })?;
        Ok(word_view(&change.0, Some(status), false))
    };
    word_answer(tokio::task::spawn_blocking(run).await)
}

// ---- External services (Settings view): API keys, Crossref, OpenAlex (`merlit_cli`) ----

/// A transport for one request handler. The reqwest client is built and dropped in the blocking
/// thread that uses it (a blocking client must not be dropped inside the async runtime).
pub type NetFactory = fn() -> std::sync::Arc<dyn merlit_cli::net::Transport>;

/// The API keys the server reads and writes: the OS keyring and the process environment.
#[cfg(not(test))]
pub fn keys(_root: &Path) -> merlit_cli::apikeys::Keys {
    merlit_cli::apikeys::Keys::system()
}

/// In tests: a keyring file under the root and no environment, so no test touches the real keyring
/// or reads the developer's keys.
#[cfg(test)]
pub fn keys(root: &Path) -> merlit_cli::apikeys::Keys {
    let vault = merlit_cli::apikeys::FileVault::new(root.join(".scratch").join("test-keyring.json"));
    merlit_cli::apikeys::Keys::new(std::sync::Arc::new(vault), std::sync::Arc::new(|_| None))
}

#[cfg(not(test))]
fn https() -> std::sync::Arc<dyn merlit_cli::net::Transport> {
    std::sync::Arc::new(merlit_cli::net::Https::new())
}

/// The network of this build: HTTPS, or in tests canned answers (never the network).
#[cfg(not(test))]
pub const NET: NetFactory = https;
#[cfg(test)]
pub const NET: NetFactory = test_net::factory;

#[cfg(test)]
pub mod test_net {
    use merlit_cli::net::{Request, Response, Transport};
    use std::sync::Arc;

    /// Crossref's `/works?rows=0` answers from the pool the request asks for (plus with the key
    /// header, polite with a mailto, else public); OpenAlex answers a key with its budget and an
    /// unauthenticated request with the shared one. The work of the fixture's DOI
    /// `10.0000/fixture.2099.001` (author Alice Testauthor) is on both services; any other DOI is
    /// a 404.
    pub struct Canned;

    pub fn factory() -> Arc<dyn Transport> {
        Arc::new(Canned)
    }

    impl Transport for Canned {
        fn get(&self, request: &Request, _timeout: std::time::Duration) -> Result<Response, String> {
            let header = |k: &str, v: &str| (k.to_string(), v.to_string());
            let url = &request.url;
            let ok = |headers: Vec<(String, String)>, body: &str| Response {
                status: 200,
                reason: "OK".into(),
                headers,
                body: body.into(),
            };
            if url.starts_with("https://api.crossref.org/works?rows=0") {
                let pool = if request.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("crossref-api-key")) {
                    "plus"
                } else if url.contains("mailto=") {
                    "polite-list"
                } else {
                    "public-list"
                };
                return Ok(ok(vec![header("x-api-pool", pool)], "{}"));
            }
            if url.starts_with("https://api.openalex.org/rate-limit?api_key=") {
                let body = r#"{"rate_limit": {"daily_budget_usd": 1, "daily_remaining_usd": 0.5, "resets_at": "2026-12-07T00:00:00Z"}}"#;
                return Ok(ok(vec![], body));
            }
            let not_found = || Response { status: 404, reason: "Not Found".into(), headers: vec![], body: "{}".into() };
            if let Some(doi) = url.strip_prefix("https://api.openalex.org/works/doi:") {
                if !doi.starts_with("10.0000/fixture.2099.001") {
                    return Ok(not_found());
                }
                let body = r#"{"authorships": [{"author": {"display_name": "Alice Testauthor", "orcid": "https://orcid.org/0000-0002-1825-0097"},
                    "institutions": [{"display_name": "Univ.  Test", "country_code": "FR"}]}]}"#;
                return Ok(ok(vec![], body));
            }
            // the References view: a work to add, a search, and a Crossref that cannot be reached
            if url.starts_with("https://api.crossref.org/works/10.1234/listed.2020") {
                let body = r#"{"message": {"DOI": "10.1234/listed.2020", "type": "journal-article", "title": ["A listed work"], "container-title": ["J. Listed"],
                    "author": [{"family": "Listed", "given": "Jane Quinn"}], "issued": {"date-parts": [[2020]]}, "volume": "3", "page": "1-9", "publisher": "P"}}"#;
                return Ok(ok(vec![], body));
            }
            if url.starts_with("https://api.crossref.org/works/10.9999/down") {
                return Err("connection refused".into());
            }
            if url.starts_with("https://api.crossref.org/works?query.bibliographic=") {
                let body = r#"{"message": {"items": [{"DOI": "10.1234/listed.2020", "title": ["A listed work"], "issued": {"date-parts": [[2020]]},
                    "author": [{"family": "Listed", "given": "Jane Quinn", "sequence": "first"}], "container-title": ["J. Listed"]}, {"title": ["No DOI"]}]}}"#;
                return Ok(ok(vec![], body));
            }
            if let Some(doi) = url.strip_prefix("https://api.crossref.org/works/10.") {
                if !doi.starts_with("0000/fixture.2099.001") {
                    return Ok(not_found());
                }
                let body = r#"{"message": {"author": [{"family": "Testauthor", "given": "Alice", "ORCID": "http://orcid.org/0000-0002-1825-0097"}]}}"#;
                return Ok(ok(vec![], body));
            }
            if url.starts_with("https://api.openalex.org/works?") {
                return Ok(ok(
                    vec![header("X-RateLimit-Limit-USD", "0.1"), header("X-RateLimit-Remaining-USD", "0.05")],
                    "{}",
                ));
            }
            Err(format!("no canned answer for {url}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("merlit-settings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn pane_state(on: bool) -> Status {
        Status {
            certificate: on,
            expires: None,
            ends_soon: false,
            registered: on,
            sign_in: on,
            running: on,
            present: on,
            notes: vec![],
        }
    }

    fn word_app(setup: WordSetup, available: bool) -> axum::Router {
        let pane = Arc::new(WordPane { setup, available, busy: AtomicBool::new(false) });
        axum::Router::new().route("/w", axum::routing::get(word_pane).put(set_word_pane)).with_state(pane)
    }

    async fn word_call(app: &axum::Router, on: Option<bool>) -> (StatusCode, serde_json::Value) {
        use http_body_util::BodyExt;
        use tower::ServiceExt;
        let req = axum::http::Request::builder().uri("/w").header("content-type", "application/json");
        let req = match on {
            Some(on) => req.method("PUT").body(axum::body::Body::from(format!("{{\"on\":{on}}}"))),
            None => req.body(axum::body::Body::empty()),
        };
        let res = app.clone().oneshot(req.unwrap()).await.unwrap();
        let status = res.status();
        (status, serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap())
    }

    // scenario: word-citations/Enabling sets everything up
    // scenario: word-citations/Disabling removes everything
    #[tokio::test]
    async fn the_word_switch_calls_the_one_function_and_shows_its_state_and_its_failure() {
        let app = word_app(
            |action| match action {
                Action::Enable => Ok(pane_state(true)),
                Action::Disable => Err("the certificate is still trusted".into()),
                Action::Status => Ok(Status {
                    certificate: false,
                    ends_soon: true,
                    expires: Some(Default::default()),
                    ..pane_state(true)
                }),
            },
            true,
        );
        let (st, v) = word_call(&app, Some(true)).await;
        assert_eq!(
            (st, &v["turned_on"], &v["complete"], &v["busy"]),
            (StatusCode::OK, &true.into(), &true.into(), &false.into())
        );
        let (st, v) = word_call(&app, Some(false)).await;
        assert_eq!((st, &v["error"]), (StatusCode::INTERNAL_SERVER_ERROR, &"the certificate is still trusted".into()));
        // a failed change does not block the next look; a certificate close to its end is still a pane that is on
        let (_, v) = word_call(&app, None).await;
        assert_eq!(
            (&v["turned_on"], &v["complete"], &v["ends_soon"], &v["expires"]),
            (&true.into(), &false.into(), &true.into(), &"1970-01-01".into())
        );
    }

    #[tokio::test]
    async fn the_word_pane_is_not_looked_for_on_another_system() {
        let (st, v) = word_call(&word_app(|_| panic!("looked at"), false), None).await;
        assert_eq!((st, &v["available"]), (StatusCode::OK, &false.into()));
    }

    #[tokio::test]
    async fn one_word_change_at_a_time_and_it_goes_on_without_the_page() {
        use std::sync::{Condvar, Mutex};
        /// (the change has begun, Windows is answered)
        static ASKED: (Mutex<(bool, bool)>, Condvar) = (Mutex::new((false, false)), Condvar::new());
        let app = word_app(
            |action| {
                if action == Action::Enable {
                    let mut asked = ASKED.0.lock().unwrap();
                    asked.0 = true;
                    let _answered = ASKED.1.wait_while(asked, |a| !a.1).unwrap();
                }
                Ok(pane_state(true))
            },
            true,
        );
        let first = tokio::spawn({
            let app = app.clone();
            async move { word_call(&app, Some(true)).await }
        });
        while !ASKED.0.lock().unwrap().0 {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        // the server answers others meanwhile
        assert_eq!(word_call(&app, None).await.1["busy"], true);
        // the page that asked is gone: the change is not
        first.abort();
        let _ = first.await;
        for on in [true, false] {
            let (st, v) = word_call(&app, Some(on)).await;
            assert!(st == StatusCode::CONFLICT && v["error"].as_str().unwrap().contains("already"), "{v}");
        }
        ASKED.0.lock().unwrap().1 = true;
        ASKED.1.notify_all();
        while word_call(&app, None).await.1["busy"] == true {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert_eq!(word_call(&app, Some(true)).await.0, StatusCode::OK);
    }

    // scenario: dashboard/Bad setting is refused
    #[test]
    fn missing_file_is_empty_and_save_round_trips() {
        let root = tmp("roundtrip");
        assert_eq!(load(&root, "PC").unwrap(), Settings::default());
        let s = Settings {
            pdfcraft_exe: Some("  ".into()),
            digiplot_exe: Some("  ".into()),
            default_ocr_cap: Some(5),
            ingest_budget_usd: Some(2.5),
            theme: Some("dark".into()),
            viewers: vec![Viewer { name: " Acrobat ".into(), exe: r"C:\A\acro.exe".into() }],
            last_viewer: Some("Acrobat".into()),
            crossref_mailto: Some(" me+lit@example.org ".into()),
            side_bar_hidden: vec!["uncollected".into()],
        };
        save(&root, "PC", &s).unwrap();
        let back = load(&root, "PC").unwrap();
        assert_eq!(back.pdfcraft_exe, None);
        assert_eq!(back.digiplot_exe, None);
        assert_eq!(back.side_bar_hidden, vec!["uncollected".to_string()]);
        assert_eq!(back.default_ocr_cap, Some(5));
        assert_eq!(back.ingest_budget_usd, Some(2.5));
        assert_eq!(back.ingest_budget(), 2.5);
        assert_eq!(Settings::default().ingest_budget(), DEFAULT_INGEST_BUDGET);
        let bad = Settings { ingest_budget_usd: Some(0.0), ..Default::default() };
        assert!(validate(&bad).iter().any(|(k, _)| *k == "ingest_budget_usd"));
        assert_eq!(back.theme(), Some("dark"));
        assert_eq!(back.viewers, vec![Viewer { name: "Acrobat".into(), exe: r"C:\A\acro.exe".into() }]);
        assert_eq!(back.last_viewer(), Some("Acrobat"));
        assert_eq!(back.crossref_mailto.as_deref(), Some("me+lit@example.org"));
        assert!(root.join("env/PC/settings.toml").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Bad setting is refused
    #[test]
    fn crossref_mailto_is_optional_and_must_be_an_address() {
        let mut s = Settings::default();
        assert!(!toml::to_string(&s).unwrap().contains("crossref_mailto"));
        for ok in ["me@example.org", "a+b@x.co.uk", "  "] {
            s.crossref_mailto = Some(ok.into());
            assert!(validate(&s).is_empty(), "{ok}");
        }
        for bad in ["me", "me@example", "me@.org", "a b@x.org", "a@b@x.org"] {
            s.crossref_mailto = Some(bad.into());
            assert_eq!(validate(&s)[0].0, "crossref_mailto", "{bad}");
        }
    }

    // scenario: dashboard/Bad setting is refused
    #[test]
    fn validation_names_the_bad_field() {
        let root = tmp("validate");
        assert!(validate(&Settings::default()).is_empty());
        let s = Settings { pdfcraft_exe: Some(root.join("nope.exe").display().to_string()), ..Default::default() };
        assert_eq!(validate(&s)[0].0, "pdfcraft_exe");
        let s = Settings { digiplot_exe: Some(root.join("nope.exe").display().to_string()), ..Default::default() };
        assert_eq!(validate(&s)[0].0, "digiplot_exe");
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Bad setting is refused
    #[test]
    fn theme_is_optional_and_must_be_known() {
        let mut s = Settings::default();
        assert!(validate(&s).is_empty());
        assert!(!toml::to_string(&s).unwrap().contains("theme"));
        for ok in THEMES {
            s.theme = Some(ok.into());
            assert!(validate(&s).is_empty(), "{ok}");
        }
        s.theme = Some("blue".into());
        assert_eq!(validate(&s)[0].0, "theme");
        s.theme = Some("  ".into());
        assert!(validate(&s).is_empty());
    }

    // scenario: dashboard/Fixed entries can be hidden
    #[test]
    fn side_bar_hides_only_the_fixed_entries_it_names() {
        let mut s = Settings::default();
        assert!(validate(&s).is_empty());
        assert!(!toml::to_string(&s).unwrap().contains("side_bar_hidden"));
        s.side_bar_hidden = SIDE_BAR_ENTRIES.iter().map(|e| e.to_string()).collect();
        assert!(validate(&s).is_empty());
        s.side_bar_hidden = vec!["recent".into(), "Recent".into()];
        assert_eq!(validate(&s)[0].0, "side_bar_hidden");
    }

    // scenario: dashboard/Bad setting is refused
    #[test]
    fn viewers_need_a_free_name_and_a_file() {
        let root = tmp("viewers");
        let exe = root.join("v.exe");
        std::fs::write(&exe, b"").unwrap();
        let v = |n: &str, e: &Path| Viewer { name: n.into(), exe: e.display().to_string() };
        let mut s = Settings { viewers: vec![v("Acrobat", &exe)], ..Default::default() };
        assert!(validate(&s).is_empty());
        let no = root.join("no.exe");
        for bad in [vec![v("", &exe)], vec![v("System", &exe)], vec![v("A", &exe), v("a", &exe)], vec![v("A", &no)]] {
            s.viewers = bad;
            assert_eq!(validate(&s)[0].0, "viewers");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn bad_toml_is_an_error() {
        let root = tmp("bad");
        std::fs::create_dir_all(root.join("env/PC")).unwrap();
        std::fs::write(root.join("env/PC/settings.toml"), "theme = [").unwrap();
        assert!(load(&root, "PC").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
