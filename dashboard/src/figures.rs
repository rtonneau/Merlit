//! The Figures tab of the paper view: a paper's Figure list with how far each Figure has come, and
//! the three buttons that act on it. The work is `merlit_cli::figures` (the commands'
//! own code): `open` (prepare the Working project and start digiplot), `import` (method manual,
//! by the user) and `verify` (Mark verified). Each button writes through the write lock and
//! leaves the files uncommitted, as every Dashboard write does.
//!
//! The three buttons are the user's: the agent gate (`link.rs`) closes their routes, and Mark
//! verified in particular has no Confirm request, because the user's own comparison of the Overlay
//! with the PDF page is what it records.

use std::collections::BTreeSet;
use std::path::Path;

use axum::{
    extract::{Path as UrlPath, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use merlit_cli::figures as cli;
use merlit_core::figures::{Digitisation, FigureList};
use serde::Deserialize;

use crate::dto::{self, DigitisationView, FigurePart, FigureStatus, FigureView, FiguresView};
use crate::{error, locked, AppState};

/// How digiplot is started: the detached launcher, or in tests a recorder (a line per start in a
/// file of the temp directory, so no test ever starts a program).
pub type Launch = fn(&Path, &[&std::ffi::OsStr]) -> std::io::Result<()>;

#[cfg(not(test))]
pub const LAUNCH: Launch = start;
#[cfg(test)]
pub const LAUNCH: Launch = test_launch;

#[cfg(not(test))]
fn start(exe: &Path, args: &[&std::ffi::OsStr]) -> std::io::Result<()> {
    merlit_cli::spawn::gui(exe, args)
}

/// The file the tests' launcher appends to.
#[cfg(test)]
pub fn test_launch_log() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("merlit-test-launch-{}.txt", std::process::id()))
}

#[cfg(test)]
fn test_launch(exe: &Path, args: &[&std::ffi::OsStr]) -> std::io::Result<()> {
    use std::io::Write;
    let line: Vec<String> = std::iter::once(exe.as_os_str())
        .chain(args.iter().copied())
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    writeln!(std::fs::OpenOptions::new().create(true).append(true).open(test_launch_log())?, "{}", line.join("\t"))
}

/// What a Figure's part has reached, from its stored block and the Working project.
fn status(block: Option<&Digitisation>, ready: bool) -> FigureStatus {
    match block {
        Some(b) if b.verified.is_some() => FigureStatus::Verified,
        Some(_) => FigureStatus::Digitised,
        None if ready => FigureStatus::Ready,
        None => FigureStatus::Tagged,
    }
}

fn axis(a: &merlit_core::figures::Axis) -> String {
    if a.unit.is_empty() {
        a.quantity.clone()
    } else {
        format!("{} ({})", a.quantity, a.unit)
    }
}

/// The Figure list as the tab shows it: `list` None is a paper with no figures.yaml; `ready` the
/// slugs of the Working project's Figures that have a Calibration and points.
pub fn view(list: Option<&FigureList>, ready: &BTreeSet<String>) -> FiguresView {
    let Some(list) = list else { return FiguresView { figures: Vec::new(), screened: None } };
    let figures = list
        .figures
        .iter()
        .map(|f| {
            let panels: Vec<Option<&String>> =
                if f.panels.is_empty() { vec![None] } else { f.panels.iter().map(Some).collect() };
            let parts = panels
                .into_iter()
                .map(|panel| {
                    let block = f.digitised.iter().find(|b| b.panel.as_ref() == panel);
                    let ready = ready.contains(&cli::figure_slug(&f.id, panel.map(String::as_str)));
                    FigurePart {
                        digitisation: block.map(|b| DigitisationView {
                            by: b.by.clone(),
                            date: b.date.clone(),
                            export: b.export.clone(),
                            method: b.method.clone(),
                            note: b.note.clone(),
                            overlay: b.overlay.clone(),
                            records: b.records.clone(),
                            tool: b.tool.clone(),
                            verified: b.verified.clone(),
                            x: axis(&b.x),
                            y: axis(&b.y),
                        }),
                        panel: panel.cloned(),
                        ready,
                        status: status(block, ready),
                    }
                })
                .collect();
            FigureView {
                id: f.id.clone(),
                hint: f.hint.clone(),
                kind: f.kind.clone(),
                name: f.name.clone(),
                page: f.page,
                parts,
                source: f.source.clone(),
            }
        })
        .collect();
    FiguresView { figures, screened: list.screened.clone() }
}

/// A refusal of a button: 404 for a paper that is not there, else 422 with the command's message.
fn refused(message: String) -> Response {
    let code = if message.starts_with("no paper") { StatusCode::NOT_FOUND } else { StatusCode::UNPROCESSABLE_ENTITY };
    error(code, message)
}

/// `folder` as a paper folder name (never a path), or the 404.
#[allow(clippy::result_large_err)] // the error is an axum response, returned as is
fn paper(st: &AppState, folder: &str) -> Result<(), Response> {
    if merlit_core::issues::safe_name(folder) && st.root.join("papers").join(folder).join("card.md").is_file() {
        Ok(())
    } else {
        Err(error(StatusCode::NOT_FOUND, "no such paper"))
    }
}

fn done(message: String) -> Response {
    dto::sorted(&dto::FigureDone { message }).into_response()
}

/// `GET /api/papers/<folder>/figures`.
pub async fn list(State(st): State<AppState>, UrlPath(folder): UrlPath<String>) -> Response {
    if let Err(r) = paper(&st, &folder) {
        return r;
    }
    let root = st.root.clone();
    let read =
        move || cli::read_list(&root, &folder).map(|list| view(list.as_ref(), &cli::ready_slugs(&root, &folder)));
    match tokio::task::spawn_blocking(read).await {
        Ok(Ok(v)) => dto::sorted(&v).into_response(),
        Ok(Err(e)) => refused(e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// `GET /api/papers/<folder>/digitised/<file>`: a file of the paper's `digitised/` folder (an Overlay).
pub async fn digitised(State(st): State<AppState>, UrlPath((folder, file)): UrlPath<(String, String)>) -> Response {
    let Some(path) = crate::papers::digitised_path(&st.root, &folder, &file) else {
        return error(StatusCode::NOT_FOUND, "no such file");
    };
    match tokio::fs::read(&path).await {
        Ok(data) => ([(header::CONTENT_TYPE, mime_guess::from_path(&path).first_or_octet_stream().to_string())], data)
            .into_response(),
        Err(e) => error(StatusCode::NOT_FOUND, format!("cannot read the file: {e}")),
    }
}

#[derive(Deserialize, Default)]
pub struct OpenBody {
    /// The image to pick in digiplot (all the Figures are in the Working project).
    #[serde(default)]
    id: Option<String>,
}

/// `POST /api/papers/<folder>/figures/open`: prepare the Working project and start digiplot on it.
pub async fn open(
    State(st): State<AppState>,
    UrlPath(folder): UrlPath<String>,
    body: Option<Json<OpenBody>>,
) -> Response {
    if let Err(r) = paper(&st, &folder) {
        return r;
    }
    let ids: Vec<String> = body.and_then(|b| b.0.id).into_iter().collect();
    locked(st, move |st| match cli::open(&st.root, &st.machine, &folder, &ids, &mut |exe, args| LAUNCH(exe, args)) {
        Ok(opened) => {
            let warnings: String = opened.prepared.warnings.iter().map(|w| format!("warning: {w}\n")).collect();
            done(format!("{}{warnings}", opened.report()))
        }
        Err(e) => refused(e),
    })
    .await
}

#[derive(Deserialize)]
pub struct FigureBody {
    /// The image id (`img-3.jpeg`).
    id: String,
    /// The panel, for a Figure that lists panels.
    #[serde(default)]
    panel: Option<String>,
}

/// `POST /api/papers/<folder>/figures/import`: the Working project's Figure becomes the paper's
/// Digitisation (method manual, by the user); a guarded re-import is refused with its reasons.
pub async fn import(
    State(st): State<AppState>,
    UrlPath(folder): UrlPath<String>,
    Json(b): Json<FigureBody>,
) -> Response {
    if let Err(r) = paper(&st, &folder) {
        return r;
    }
    locked(st, move |st| {
        let args = cli::ImportArgs {
            paper: folder,
            id: b.id,
            panel: b.panel,
            method: "manual".into(),
            by: Some("user".into()),
            ..Default::default()
        };
        match cli::import(&st.root, &args) {
            Ok(imported) => done(imported.report()),
            Err(e) => refused(e),
        }
    })
    .await
}

/// `POST /api/papers/<folder>/figures/verify`: Mark verified. Only the user's click gets here (the
/// agent gate closes the route).
pub async fn verify(
    State(st): State<AppState>,
    UrlPath(folder): UrlPath<String>,
    Json(b): Json<FigureBody>,
) -> Response {
    if let Err(r) = paper(&st, &folder) {
        return r;
    }
    locked(st, move |st| match cli::verify(&st.root, &folder, &b.id, b.panel.as_deref()) {
        Ok(message) => done(message),
        Err(e) => refused(e),
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use digiplot_core::{CalibrationPoint, CalibrationSlot::*, ProjectFile, XCondition};
    use http_body_util::BodyExt;
    use serde_json::{json, Value};
    use std::path::PathBuf;
    use tower::ServiceExt;

    const FOLDER: &str = "2099_Testauthor_synthetic_paper";
    const KEY: &str = "Testauthor_2099";

    const LIST: &str = "schema_version: 1\nscreened: 2026-12-10\nfigures:\n  - id: img-0.jpeg\n    page: 2\n    name: \"Fig. 1\"\n    kind: line\n    panels: [\"a\", \"b\"]\n    hint: gvalue\n  - id: img-1.jpeg\n    page: 2\n    name: \"Fig. 2\"\n    kind: scatter\n    hint: none\n";

    /// The fixture paper with `LIST` and its Working project (Figures `img-0-a`, `img-0-b`, `img-1`).
    fn repo(name: &str) -> PathBuf {
        fn copy(from: &Path, to: &Path) {
            std::fs::create_dir_all(to).unwrap();
            for e in std::fs::read_dir(from).unwrap().flatten() {
                let dest = to.join(e.file_name());
                if e.file_type().unwrap().is_dir() {
                    copy(&e.path(), &dest);
                } else {
                    std::fs::copy(e.path(), dest).unwrap();
                }
            }
        }
        let root = std::env::temp_dir().join(format!("merlit-dashfig-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        copy(&Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("tests").join("fixture"), &root);
        let paper = root.join("papers").join(FOLDER);
        std::fs::write(paper.join("figures.yaml"), LIST).unwrap();
        for id in ["img-0.jpeg", "img-1.jpeg"] {
            std::fs::write(paper.join("assets").join(id), hayro::vello_cpu::Pixmap::new(120, 80).into_png().unwrap())
                .unwrap();
        }
        cli::prepare(&root, KEY, &[]).unwrap();
        root
    }

    /// Calibrate Figure `slug` of the Working project and trace three points, as the window would.
    fn digitise(root: &Path, slug: &str) {
        let (mut file, mut p) = ProjectFile::open(&cli::working_dir(root).join(format!("{FOLDER}.digiplot"))).unwrap();
        let f = p.figures.iter_mut().find(|f| f.slug == slug).unwrap();
        for (slot, px, py, value) in
            [(X1, 10.0, 70.0, 0.0), (X2, 110.0, 70.0, 10.0), (Y1, 10.0, 70.0, 0.0), (Y2, 10.0, 10.0, 6.0)]
        {
            f.calibration.set_point(slot, CalibrationPoint { px, py, value }).unwrap();
        }
        f.metadata.x_condition = Some(XCondition::Dose);
        f.metadata.x_unit = Some("Gy".into());
        f.metadata.y_unit = Some("molecules/100 eV".into());
        let d = f.add_dataset("OH").unwrap();
        for (x, y) in [(20.0, 60.0), (60.0, 40.0), (100.0, 20.0)] {
            f.add_point(d, x, y).unwrap();
        }
        file.save_checked(&p).unwrap();
    }

    async fn send(root: &Path, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Vec<u8>) {
        let mut req = Request::builder().method(method).uri(uri);
        if body.is_some() {
            req = req.header("content-type", "application/json");
        }
        let req = req.body(body.map_or_else(Body::empty, |b| Body::from(b.to_string()))).unwrap();
        let res = crate::app_with(root.to_path_buf()).oneshot(req).await.unwrap();
        (res.status(), res.into_body().collect().await.unwrap().to_bytes().to_vec())
    }

    async fn json_of(root: &Path, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let (st, bytes) = send(root, method, uri, body).await;
        (st, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    fn url(rest: &str) -> String {
        format!("/api/papers/{FOLDER}/{rest}")
    }

    fn texts(root: &Path) -> (String, String) {
        let read = |n: &str| std::fs::read_to_string(root.join("papers").join(FOLDER).join(n)).unwrap_or_default();
        (read("records.yaml"), read("figures.yaml"))
    }

    // scenario: dashboard/Each figure shows its state
    #[test]
    fn a_part_is_tagged_ready_digitised_or_verified() {
        let mut list = merlit_core::figures::load(LIST, Some(KEY)).unwrap();
        let ready: BTreeSet<String> = ["img-0-b".to_string()].into();
        let v = view(Some(&list), &ready);
        let states = |v: &FiguresView| {
            v.figures
                .iter()
                .flat_map(|f| f.parts.iter().map(|p| (p.panel.clone(), p.status, p.ready)))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            states(&v),
            [
                (Some("a".into()), FigureStatus::Tagged, false),
                (Some("b".into()), FigureStatus::Ready, true),
                (None, FigureStatus::Tagged, false)
            ]
        );
        assert_eq!(v.screened.as_deref(), Some("2026-12-10"));
        // a stored block makes a part digitised, a verified one verified, ready or not
        let block = merlit_core::figures::Digitisation {
            panel: Some("a".into()),
            export: "fig-1-a.json".into(),
            overlay: "fig-1-a.overlay.png".into(),
            figure_json: "fig-1-a.figure.json".into(),
            image: "fig-1-a.png".into(),
            method: "manual".into(),
            by: "user".into(),
            tool: "digiplot 1.0.0".into(),
            date: "2026-12-11".into(),
            x: merlit_core::figures::Axis { quantity: "dose".into(), unit: "Gy".into() },
            y: merlit_core::figures::Axis { quantity: "g".into(), unit: String::new() },
            conditions: Vec::new(),
            note: None,
            records: Vec::new(),
            verified: None,
        };
        list.figures[0].digitised.push(block);
        let v = view(Some(&list), &ready);
        assert_eq!(states(&v)[0], (Some("a".into()), FigureStatus::Digitised, false));
        let shown = v.figures[0].parts[0].digitisation.as_ref().unwrap();
        assert_eq!(
            (shown.x.as_str(), shown.y.as_str(), shown.overlay.as_str()),
            ("dose (Gy)", "g", "fig-1-a.overlay.png")
        );
        list.figures[0].digitised[0].verified = Some("2026-12-12".into());
        assert_eq!(states(&view(Some(&list), &ready))[0].1, FigureStatus::Verified);
        // no list: nothing screened, nothing listed
        let none = view(None, &BTreeSet::new());
        assert!(none.figures.is_empty() && none.screened.is_none());
    }

    // scenario: dashboard/Each figure shows its state
    // scenario: dashboard/Paper not screened is said
    #[tokio::test]
    async fn the_list_endpoint_shows_the_figures_their_status_and_not_screened() {
        let root = repo("list");
        let (st, v) = json_of(&root, "GET", &url("figures"), None).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(v["screened"], "2026-12-10");
        assert_eq!(v["figures"][0]["id"], "img-0.jpeg");
        let parts: Vec<(Value, Value)> = v["figures"][0]["parts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| (p["panel"].clone(), p["status"].clone()))
            .collect();
        assert_eq!(parts, [(json!("a"), json!("tagged")), (json!("b"), json!("tagged"))]);
        // the Working project has a Calibration and points for panel a
        digitise(&root, "img-0-a");
        let (_, v) = json_of(&root, "GET", &url("figures"), None).await;
        assert_eq!(
            (&v["figures"][0]["parts"][0]["status"], &v["figures"][0]["parts"][0]["ready"]),
            (&json!("ready"), &json!(true))
        );
        assert_eq!(v["figures"][0]["parts"][1]["status"], "tagged");
        // no figures.yaml: not screened
        std::fs::remove_file(root.join("papers").join(FOLDER).join("figures.yaml")).unwrap();
        let (st, v) = json_of(&root, "GET", &url("figures"), None).await;
        assert_eq!((st, &v["screened"], v["figures"].as_array().unwrap().len()), (StatusCode::OK, &Value::Null, 0));
        // a broken list is a 422 with the reason, an unknown paper or a path a 404
        std::fs::write(root.join("papers").join(FOLDER).join("figures.yaml"), "schema_version: 9\n").unwrap();
        let (st, v) = json_of(&root, "GET", &url("figures"), None).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        for bad in ["/api/papers/nope/figures", "/api/papers/..%2f/figures"] {
            assert_eq!(send(&root, "GET", bad, None).await.0, StatusCode::NOT_FOUND, "{bad}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Figure is imported, compared, then verified
    #[tokio::test]
    async fn import_then_overlay_then_mark_verified_end_to_end() {
        let root = repo("flow");
        digitise(&root, "img-0-a");
        let body = json!({ "id": "img-0.jpeg", "panel": "a" });
        // Mark verified before an import: nothing to verify
        let (st, v) = json_of(&root, "POST", &url("figures/verify"), Some(body.clone())).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(v["error"].as_str().unwrap().contains("no Digitisation to verify"), "{v}");

        // Import: method manual, by the user; the records stay unverified
        let (st, v) = json_of(&root, "POST", &url("figures/import"), Some(body.clone())).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert!(v["message"].as_str().unwrap().contains("imported img-0-a as digitised/fig-1-a.json"), "{v}");
        let list = merlit_cli::figures::read_list(&root, KEY).unwrap().unwrap();
        let block = &list.figures[0].digitised[0];
        assert_eq!((block.method.as_str(), block.by.as_str(), block.verified.clone()), ("manual", "user", None));
        let (records, _) = texts(&root);
        assert!(records.contains("gvalue-3") && !records.contains("verified"), "{records}");
        let (_, v) = json_of(&root, "GET", &url("figures"), None).await;
        assert_eq!(v["figures"][0]["parts"][0]["status"], "digitised");
        let overlay = v["figures"][0]["parts"][0]["digitisation"]["overlay"].as_str().unwrap().to_string();

        // the Overlay is served from digitised/ and nothing else is
        let (st, bytes) = send(&root, "GET", &url(&format!("digitised/{overlay}")), None).await;
        assert_eq!(st, StatusCode::OK);
        assert!(bytes.starts_with(b"\x89PNG"));
        for bad in ["card.md", "..%2fcard.md", "..", "nope.png"] {
            assert_eq!(
                send(&root, "GET", &url(&format!("digitised/{bad}")), None).await.0,
                StatusCode::NOT_FOUND,
                "{bad}"
            );
        }

        // Mark verified: the block and its three records, then the check agrees
        let (st, v) = json_of(&root, "POST", &url("figures/verify"), Some(body.clone())).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let (records, figures) = texts(&root);
        assert_eq!(records.matches(&format!("verified: {{date: {today}, page: 2}}")).count(), 3, "{records}");
        assert!(figures.contains(&format!("verified: {{date: {today}}}")), "{figures}");
        let (_, v) = json_of(&root, "GET", &url("figures"), None).await;
        assert_eq!(v["figures"][0]["parts"][0]["status"], "verified");
        let errors = merlit_cli::check::check(&root).errors;
        assert!(errors.is_empty(), "{}", serde_json::to_string(&errors).unwrap());
        // a second click is refused and writes nothing
        let before = texts(&root);
        let (st, _) = json_of(&root, "POST", &url("figures/verify"), Some(body)).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(texts(&root), before);
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Refused import says why
    #[tokio::test]
    async fn import_refuses_what_the_command_refuses_and_writes_nothing() {
        let root = repo("refuse");
        let before = texts(&root);
        // no Calibration yet
        let (st, v) =
            json_of(&root, "POST", &url("figures/import"), Some(json!({ "id": "img-0.jpeg", "panel": "a" }))).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(v["error"].as_str().unwrap().contains("has no Calibration"), "{v}");
        // a Figure with panels needs one
        let (st, v) = json_of(&root, "POST", &url("figures/import"), Some(json!({ "id": "img-0.jpeg" }))).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(v["error"].as_str().unwrap().contains("name one with --panel"), "{v}");
        assert_eq!(
            send(&root, "POST", &url("figures/import"), Some(json!({}))).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            send(&root, "POST", "/api/papers/nope/figures/import", Some(json!({ "id": "img-1" }))).await.0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(texts(&root), before);
        assert!(!root.join("papers").join(FOLDER).join("digitised").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/digiplot opens on the paper's figures
    #[tokio::test]
    async fn open_needs_the_setting_then_starts_digiplot_on_the_working_project() {
        let root = repo("open");
        let log = test_launch_log();
        let _ = std::fs::remove_file(&log);
        let (st, v) = json_of(&root, "POST", &url("figures/open"), Some(json!({ "id": "img-1" }))).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(v["error"].as_str().unwrap().contains("digiplot_exe is not set"), "{v}");
        assert!(!log.exists());

        let exe = root.join("fake-digiplot.exe");
        std::fs::write(&exe, b"").unwrap();
        let settings =
            crate::settings::Settings { digiplot_exe: Some(exe.display().to_string()), ..Default::default() };
        crate::settings::save(&root, crate::TEST_MACHINE, &settings).unwrap();
        let (st, v) = json_of(&root, "POST", &url("figures/open"), Some(json!({ "id": "img-1" }))).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        let message = v["message"].as_str().unwrap();
        assert!(
            message.contains("opened in digiplot") && message.contains("pick the Figure \"Fig. 2\" (img-1)"),
            "{message}"
        );
        let launched = std::fs::read_to_string(&log).unwrap();
        let cols: Vec<&str> = launched.lines().last().unwrap().split('\t').collect();
        assert_eq!(cols[1..3], ["--control", "7994"], "{launched}");
        assert!(cols[3].ends_with(&format!("{FOLDER}.digiplot")), "{launched}");
        // no body at all opens the whole project
        let (st, _) = json_of(&root, "POST", &url("figures/open"), None).await;
        assert_eq!(st, StatusCode::OK);
        let _ = std::fs::remove_file(&log);
        let _ = std::fs::remove_dir_all(&root);
    }
}
