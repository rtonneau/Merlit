//! Maintenance commands (`dashboard/Maintenance view`): the check of the base, the rebuild of the
//! generated files, the update of the Vector cache and the update of the template files, run in
//! this process, one at a time.
//!
//! `POST /api/maintenance/{command}` (`check`, `rebuild`, `vectors` or `templates`) starts one in a
//! blocking task and answers 202 at once; `GET /api/maintenance` gives, for each command, its state
//! (`idle`, `running` with a progress text, `done`, `failed`), when it ended and its result. The state
//! is kept in memory: it ends with the server.
//!
//! A command reuses what the command line runs: `merlit_cli::check::check`, `merlit_cli::build`'s
//! steps, `merlit_cli::semantic::embed_with` and `merlit_cli::data::update`. The rebuild and the
//! templates hold the write lock (they write the base, so an edit waits for them). The vectors write
//! the Vector cache in the state folder, not the base, and take minutes: they hold no lock. The three
//! are refused while a Batch or an Ingest run is live, and a Batch or an Ingest run is refused to
//! start while one of them runs ([`Maintenance::blocks`]). Agents cannot start one (link.rs).

use std::sync::Mutex;

use axum::{
    extract::{Path as UrlPath, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;

use crate::{cardmeta, dto, error, ingest, tasks, AppState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Command {
    Check,
    Rebuild,
    Vectors,
    Templates,
}

const COMMANDS: [Command; 4] = [Command::Check, Command::Rebuild, Command::Vectors, Command::Templates];

impl Command {
    fn parse(name: &str) -> Option<Command> {
        COMMANDS.into_iter().find(|c| c.name() == name)
    }

    fn name(self) -> &'static str {
        match self {
            Command::Check => "check",
            Command::Rebuild => "rebuild",
            Command::Vectors => "vectors",
            Command::Templates => "templates",
        }
    }

    /// Everything but the check changes files: the base, or the Vector cache.
    fn writes(self) -> bool {
        self != Command::Check
    }

    fn slot(self) -> usize {
        COMMANDS.iter().position(|c| *c == self).expect("a command is listed")
    }
}

/// Where a command is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
#[serde(rename_all = "lowercase")]
pub enum RunState {
    #[default]
    Idle,
    Running,
    Done,
    Failed,
}

/// One error of the check.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct CheckError {
    pub message: String,
    /// The paper folder it concerns; null when it is not about one paper.
    pub paper: Option<String>,
    pub kind: String,
}

/// One generated file of the rebuild; `error` is the reason it was not built.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct BuiltFile {
    pub file: String,
    pub error: Option<String>,
}

/// What a command found or did.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum CommandResult {
    Check {
        papers: usize,
        errors: Vec<CheckError>,
        warnings: Vec<String>,
    },
    Rebuild {
        files: Vec<BuiltFile>,
    },
    /// Texts embedded out of the texts to embed.
    Vectors {
        embedded: usize,
        total: usize,
    },
    /// The template files it created or rewrote, as `merlit data update` lists them.
    Templates {
        lines: Vec<String>,
    },
}

/// A command's state, when it ended and its result.
#[derive(Debug, Clone, Default, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct CommandStatus {
    pub state: RunState,
    /// What a running command is at.
    pub progress: Option<String>,
    /// When it ended, local time (`YYYY-MM-DDTHH:MM:SS`).
    pub ended: Option<String>,
    /// Why it failed.
    pub error: Option<String>,
    pub result: Option<CommandResult>,
}

/// `GET /api/maintenance`.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(tsify::Tsify))]
pub struct MaintenanceState {
    pub check: CommandStatus,
    pub rebuild: CommandStatus,
    pub vectors: CommandStatus,
    pub templates: CommandStatus,
}

/// The state of the four commands.
#[derive(Default)]
pub struct Maintenance {
    commands: Mutex<[CommandStatus; 4]>,
}

impl Maintenance {
    fn lock(&self) -> std::sync::MutexGuard<'_, [CommandStatus; 4]> {
        self.commands.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The command that runs.
    fn running(&self) -> Option<Command> {
        let all = self.lock();
        COMMANDS.into_iter().find(|c| all[c.slot()].state == RunState::Running)
    }

    /// The 409 answer for a Batch or an Ingest run (`what`) that would start while a command that
    /// writes runs; None when none does.
    pub fn blocks(&self, what: &str) -> Option<Response> {
        let running = self.running().filter(|c| c.writes())?;
        let msg = format!("the Maintenance command {} is running; start {what} when it ends", running.name());
        Some(error(StatusCode::CONFLICT, msg))
    }

    /// Mark `c` running; Err names the command that runs already.
    fn begin(&self, c: Command) -> Result<CommandStatus, Command> {
        let mut all = self.lock();
        if let Some(r) = COMMANDS.into_iter().find(|r| all[r.slot()].state == RunState::Running) {
            return Err(r);
        }
        all[c.slot()] = CommandStatus { state: RunState::Running, ..CommandStatus::default() };
        Ok(all[c.slot()].clone())
    }

    fn progress(&self, c: Command, text: String) {
        self.lock()[c.slot()].progress = Some(text);
    }

    fn finish(&self, c: Command, result: Option<CommandResult>, failure: Option<String>) {
        let state = if failure.is_some() { RunState::Failed } else { RunState::Done };
        let ended = Some(chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string());
        self.lock()[c.slot()] = CommandStatus { state, progress: None, ended, error: failure, result };
    }

    fn snapshot(&self) -> MaintenanceState {
        let all = self.lock();
        MaintenanceState {
            check: all[Command::Check.slot()].clone(),
            rebuild: all[Command::Rebuild.slot()].clone(),
            vectors: all[Command::Vectors.slot()].clone(),
            templates: all[Command::Templates.slot()].clone(),
        }
    }
}

/// Why a command that writes may not run now: a Batch or an Ingest run is live.
fn live_run(st: &AppState) -> Option<String> {
    let live = if tasks::slot_alive(&st.batch) {
        "a Batch is running".to_string()
    } else if ingest::is_live(&st.root, &st.ingest) {
        "an Ingest run is live".to_string()
    } else {
        // started elsewhere: the Data root is locked
        return tasks::check_unlocked(&st.root).err();
    };
    Some(format!("{live}; start the command when it ends"))
}

/// `GET /api/maintenance`.
pub async fn list(State(st): State<AppState>) -> Response {
    dto::sorted(&st.maintenance.snapshot()).into_response()
}

/// `POST /api/maintenance/{command}`: start it, and answer at once.
pub async fn start(State(st): State<AppState>, UrlPath(name): UrlPath<String>) -> Response {
    let Some(c) = Command::parse(&name) else {
        return error(StatusCode::NOT_FOUND, format!("no such Maintenance command: {name}"));
    };
    if c.writes() {
        if let Some(why) = live_run(&st) {
            return error(StatusCode::CONFLICT, format!("{why}; nothing was written"));
        }
    }
    let status = match st.maintenance.begin(c) {
        Ok(status) => status,
        Err(running) => {
            return error(
                StatusCode::CONFLICT,
                format!("the Maintenance command {} is running; wait for it to end", running.name()),
            )
        }
    };
    // The task is not awaited: the command goes on when the user leaves the view.
    drop(tokio::task::spawn_blocking(move || run(&st, c)));
    (StatusCode::ACCEPTED, dto::sorted(&status)).into_response()
}

/// Run `c` and record how it ended. A panic is a failure too, so the command never stays running.
fn run(st: &AppState, c: Command) {
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(st, c)));
    let (result, failure) =
        ran.unwrap_or_else(|_| (None, Some("internal error: the command stopped unexpectedly".into())));
    let (outcome, reason) = match &failure {
        Some(why) => (crate::log::LogOutcome::Failed, why.clone()),
        None => (crate::log::LogOutcome::Done, String::new()),
    };
    st.maintenance.finish(c, result, failure);
    // Agents cannot start a command (link.rs): the user did.
    st.log.action(format!("Maintenance {} ended", c.name()), crate::log::LogSource::User, outcome, reason);
}

type Ended = (Option<CommandResult>, Option<String>);

fn work(st: &AppState, c: Command) -> Ended {
    match c {
        Command::Check => check(st),
        Command::Rebuild | Command::Templates => {
            let _guard = st.write_lock.lock().unwrap_or_else(|e| e.into_inner());
            // A Batch or an Ingest run may have started since the request was answered: nothing is written then.
            if let Some(why) = live_run(st) {
                return (None, Some(format!("{why}; nothing was written")));
            }
            if c == Command::Rebuild {
                rebuild(st)
            } else {
                templates(st)
            }
        }
        Command::Vectors => vectors(st),
    }
}

fn check(st: &AppState) -> Ended {
    let report = merlit_cli::check::check(&st.root);
    let errors = report
        .errors
        .into_iter()
        .map(|f| CheckError { message: f.message, paper: f.paper, kind: f.kind.to_string() })
        .collect();
    (Some(CommandResult::Check { papers: report.papers, errors, warnings: report.warnings }), None)
}

/// The generated files, each with the `merlit build` step that makes it.
const BUILT: [(&str, &str); 3] =
    [("INDEX.md", "index"), ("library.bib", "bib"), ("records.sql and records.sqlite", "db")];

fn rebuild(st: &AppState) -> Ended {
    let builder = cardmeta::builder_for(&st.root);
    let mut files = Vec::new();
    for (file, step) in BUILT {
        st.maintenance.progress(Command::Rebuild, format!("building {file}"));
        let mut out = Vec::new();
        let code = if step == "db" {
            (builder.db)(&st.root, &mut out)
        } else {
            (builder.build)(&st.root, &[step.to_string()], &mut out)
        };
        let printed = String::from_utf8_lossy(&out).trim().to_string();
        let error = (code != 0).then(|| {
            if printed.is_empty() {
                format!("merlit build {step} exited with code {code}")
            } else {
                printed
            }
        });
        files.push(BuiltFile { file: file.to_string(), error });
    }
    let failed: Vec<&str> = files.iter().filter(|f| f.error.is_some()).map(|f| f.file.as_str()).collect();
    let failure = (!failed.is_empty()).then(|| format!("not built: {}", failed.join(", ")));
    (Some(CommandResult::Rebuild { files }), failure)
}

fn templates(st: &AppState) -> Ended {
    let mut out = Vec::new();
    match merlit_cli::data::update(&st.root, &mut out) {
        Ok(()) => {
            let lines = String::from_utf8_lossy(&out).lines().map(str::to_string).collect();
            (Some(CommandResult::Templates { lines }), None)
        }
        Err(e) => (None, Some(e)),
    }
}

fn vectors(st: &AppState) -> Ended {
    let (mut embedded, mut total) = (0, 0);
    let m = &st.maintenance;
    m.progress(Command::Vectors, "starting".into());
    let ended = merlit_cli::semantic::embed_with(
        &st.root,
        false,
        &mut std::io::sink(),
        &mut std::io::sink(),
        Some(&mut |done, of| {
            (embedded, total) = (done, of);
            m.progress(Command::Vectors, format!("{done} of {of} texts embedded"));
        }),
    );
    match ended {
        Ok(()) => (Some(CommandResult::Vectors { embedded, total }), None),
        Err(e) => (None, Some(e)),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use axum::Router;
    use serde_json::{json, Value};

    use super::*;
    use crate::link::tests::{base, get_, json_, post_, send, snapshot, status_of, waiting_build};

    /// The app on `root` (a base of `link::tests`), whose Batch and Ingest launchers start nothing.
    fn app_on(root: &Path) -> Router {
        let none = tasks::Launcher { program: "no-such-launcher".into(), args: vec![] };
        crate::app_with_link(
            root.to_path_buf(),
            none.clone(),
            none.clone(),
            none,
            std::sync::Arc::new(crate::link::Link::new()),
        )
    }

    async fn state(app: &Router) -> Value {
        let (st, v) = send(app, get_("/api/maintenance")).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        v
    }

    /// The state of `command` once it is not running.
    async fn ended(app: &Router, command: &str) -> Value {
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            let v = state(app).await[command].clone();
            if v["state"] != "running" {
                return v;
            }
            assert!(Instant::now() < end, "{command} does not end: {v}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    async fn wait_for(path: &Path) {
        let end = Instant::now() + Duration::from_secs(30);
        while !path.exists() {
            assert!(Instant::now() < end, "{} does not appear", path.display());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    // scenario: dashboard/Check lists its problems
    #[tokio::test]
    async fn the_check_runs_in_the_background_and_lists_errors_and_warnings() {
        let root = base("maint-check");
        let app = app_on(&root);
        let idle = state(&app).await;
        for c in ["check", "rebuild", "vectors", "templates"] {
            assert_eq!(idle[c]["state"], "idle", "{c}");
            assert_eq!(idle[c]["result"], Value::Null);
        }
        let (st, v) = send(&app, post_("/api/maintenance/check")).await;
        assert_eq!((st, &v["state"]), (StatusCode::ACCEPTED, &json!("running")), "{v}");
        let done = ended(&app, "check").await;
        assert_eq!(done["state"], "done", "{done}");
        assert!(done["ended"].as_str().is_some_and(|t| t.len() == 19), "{done}");
        let r = &done["result"];
        assert_eq!(r["kind"], "check");
        assert_eq!(r["papers"], 2);
        let errors = r["errors"].as_array().unwrap();
        assert!(!errors.is_empty(), "the test base is not a clean base");
        assert!(
            errors.iter().all(|e| e["message"].is_string() && e["kind"].is_string() && e.get("paper").is_some()),
            "{errors:?}"
        );
        // authors.toml names an author no card lists
        assert!(r["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("Gone G.")), "{r}");
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Rebuild reports each file
    #[tokio::test]
    async fn the_rebuild_gives_one_result_per_file_with_the_reason_of_a_failure() {
        let root = base("maint-rebuild");
        let app = app_on(&root);
        let (st, _) = send(&app, post_("/api/maintenance/rebuild")).await;
        assert_eq!(st, StatusCode::ACCEPTED);
        let done = ended(&app, "rebuild").await;
        let files: Vec<(&str, &Value)> = done["result"]["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| (f["file"].as_str().unwrap(), &f["error"]))
            .collect();
        assert_eq!(
            files.iter().map(|f| f.0).collect::<Vec<_>>(),
            ["INDEX.md", "library.bib", "records.sql and records.sqlite"]
        );
        assert_eq!(done["state"], "done", "{done}");
        assert!(files.iter().all(|f| f.1.is_null()), "{files:?}");

        // the steps index and bib fail: each says why, and the database is built all the same
        crate::cardmeta::stub_build(&root, |_, args, out| {
            let _ = write!(out, "cannot write {}", args[0]);
            1
        });
        send(&app, post_("/api/maintenance/rebuild")).await;
        let failed = ended(&app, "rebuild").await;
        assert_eq!(failed["state"], "failed", "{failed}");
        assert_eq!(failed["error"], "not built: INDEX.md, library.bib");
        let files = failed["result"]["files"].as_array().unwrap();
        assert_eq!(
            (&files[0]["error"], &files[1]["error"]),
            (&json!("cannot write index"), &json!("cannot write bib"))
        );
        assert_eq!(files[2]["error"], Value::Null);
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Second command is refused
    #[tokio::test]
    async fn a_second_command_is_refused_naming_the_one_that_runs() {
        let root = base("maint-second");
        crate::cardmeta::stub_build(&root, waiting_build);
        let app = app_on(&root);
        send(&app, post_("/api/maintenance/rebuild")).await;
        wait_for(&root.join("tools/base/started")).await;
        for c in ["check", "vectors", "templates", "rebuild"] {
            let (st, v) = send(&app, post_(&format!("/api/maintenance/{c}"))).await;
            assert_eq!(st, StatusCode::CONFLICT, "{c}: {v}");
            assert!(v["error"].as_str().unwrap().contains("rebuild is running"), "{c}: {v}");
        }
        assert_eq!(state(&app).await["rebuild"]["state"], "running");
        assert_eq!(state(&app).await["rebuild"]["progress"], "building INDEX.md");
        std::fs::write(root.join("tools/base/go"), "x").unwrap();
        assert_eq!(ended(&app, "rebuild").await["state"], "done");
        let (st, _) = send(&app, post_("/api/maintenance/nothing")).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Writing command waits for a live run
    #[tokio::test]
    async fn a_writing_command_is_refused_under_an_ingest_run_and_the_check_runs() {
        let root = base("maint-live");
        let lock = merlit_cli::ingest::state_file(&root, "ingest.lock");
        std::fs::write(&lock, "x").unwrap();
        let app = app_on(&root);
        let before = snapshot(&root);
        for c in ["rebuild", "vectors", "templates"] {
            let (st, v) = send(&app, post_(&format!("/api/maintenance/{c}"))).await;
            assert_eq!(st, StatusCode::CONFLICT, "{c}: {v}");
            let why = v["error"].as_str().unwrap();
            assert!(why.contains("Ingest run is live") && why.contains("nothing was written"), "{c}: {why}");
        }
        assert_eq!(snapshot(&root), before, "a refused command wrote something");
        assert_eq!(state(&app).await["rebuild"]["state"], "idle");
        let (st, _) = send(&app, post_("/api/maintenance/check")).await;
        assert_eq!(st, StatusCode::ACCEPTED);
        assert_eq!(ended(&app, "check").await["state"], "done");
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Writing command waits for a live run
    #[tokio::test]
    async fn a_batch_and_an_ingest_run_do_not_start_while_a_writing_command_runs() {
        let root = base("maint-blocks");
        crate::cardmeta::stub_build(&root, waiting_build);
        let app = app_on(&root);
        send(&app, post_("/api/maintenance/rebuild")).await;
        wait_for(&root.join("tools/base/started")).await;
        let before = snapshot(&root);
        let (st, v) = send(&app, json_("POST", "/api/tasks/start", Some(json!({ "ocr_cap": 0 })), false)).await;
        assert_eq!(st, StatusCode::CONFLICT, "{v}");
        assert!(v["error"].as_str().unwrap().contains("rebuild is running"), "{v}");
        let (st, v) =
            send(&app, json_("POST", "/api/ingest/start", Some(json!({ "pdfs": ["papers/loose.pdf"] })), false)).await;
        assert_eq!(st, StatusCode::CONFLICT, "{v}");
        assert!(v["error"].as_str().unwrap().contains("rebuild is running"), "{v}");
        assert_eq!(snapshot(&root), before, "a refused start wrote something");
        std::fs::write(root.join("tools/base/go"), "x").unwrap();
        ended(&app, "rebuild").await;
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Agent cannot start maintenance
    #[tokio::test]
    async fn an_agent_cannot_start_a_command_and_the_refusal_is_listed() {
        let root = base("maint-agent");
        let app = app_on(&root);
        let before = snapshot(&root);
        let (st, v) = send(&app, json_("POST", "/api/maintenance/rebuild", None, true)).await;
        assert_eq!(st, StatusCode::FORBIDDEN);
        assert_eq!(v["error"], crate::link::MAINTENANCE_REASON);
        let listed = status_of(&app).await["activity"][0].clone();
        assert_eq!(listed["action"], "POST /api/maintenance/rebuild");
        assert_eq!(
            (&listed["outcome"], &listed["detail"]),
            (&json!("refused"), &json!(crate::link::MAINTENANCE_REASON))
        );
        assert_eq!(state(&app).await["rebuild"]["state"], "idle");
        assert_eq!(snapshot(&root), before);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn the_templates_update_lists_the_files_it_wrote_and_a_non_data_root_fails_with_its_reason() {
        let root = base("maint-templates");
        let app = app_on(&root);
        send(&app, post_("/api/maintenance/templates")).await;
        let failed = ended(&app, "templates").await;
        assert_eq!(failed["state"], "failed", "{failed}");
        assert!(failed["error"].as_str().unwrap().contains("is not a Data root"), "{failed}");

        std::fs::write(root.join(merlit_cli::data::MARKER), format!("format = {}\n", merlit_cli::data::FORMAT))
            .unwrap();
        send(&app, post_("/api/maintenance/templates")).await;
        let done = ended(&app, "templates").await;
        assert_eq!(done["state"], "done", "{done}");
        let lines = done["result"]["lines"].as_array().unwrap();
        assert!(lines.iter().any(|l| l.as_str().unwrap() == "created AGENTS.md"), "{lines:?}");
        assert!(std::fs::read_to_string(root.join("AGENTS.md")).unwrap().len() > 10);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn the_vectors_update_reports_texts_embedded_out_of_the_total() {
        std::env::set_var(merlit_cli::semantic::FAKE_ENV, "1");
        let root = base("maint-vectors");
        let app = app_on(&root);
        let (st, _) = send(&app, post_("/api/maintenance/vectors")).await;
        assert_eq!(st, StatusCode::ACCEPTED);
        let done = ended(&app, "vectors").await;
        assert_eq!(done["state"], "done", "{done}");
        let r = &done["result"];
        assert_eq!(r["kind"], "vectors");
        assert!(r["total"].as_u64().unwrap() > 0 && r["embedded"] == r["total"], "{r}");
        let _ = std::fs::remove_dir_all(merlit_cli::semantic::cache_path(&root).parent().unwrap());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn one_command_runs_at_a_time_and_only_a_writing_one_blocks_a_start() {
        let m = Maintenance::default();
        assert!(m.begin(Command::Check).is_ok());
        assert_eq!(m.begin(Command::Rebuild).unwrap_err(), Command::Check);
        m.finish(Command::Check, None, Some("x".into()));
        assert!(m.begin(Command::Rebuild).is_ok());
        assert!(m.blocks("the Batch").is_some());
        m.finish(Command::Rebuild, None, None);
        assert!(m.blocks("the Batch").is_none());
    }
}
