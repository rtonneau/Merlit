//! What happens before the window of `merlit app` opens: one window per user ([`instance`]), the
//! library folder, and the server (this process's own, or a Dashboard that already serves the same
//! Data root). Every reason not to open is an error text, which [`crate::run`] shows. After the
//! window, when the user chose another library folder, Merlit starts again ([`reopen`]).

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use merlit_cli::open::Target;
use merlit_cli::{dataroot, setup};
use merlit_dashboard::{canonicalize, Args, StartError};

use crate::instance::{self, Open};
use crate::{reopen, window};

/// How long the program on a port may take to answer: a Dashboard that just started answers only
/// once it has indexed its library.
const PROBE_PATIENCE: Duration = Duration::from_secs(20);

pub fn fail(message: impl Into<String>) -> StartError {
    StartError { message: message.into(), code: 1 }
}

pub fn run(data: Option<PathBuf>, args: &Args, open: Option<&str>) -> Result<(), StartError> {
    // First: on macOS it must make the application before a system dialog does. What a later start
    // asks before the window is open waits in its queue.
    let event_loop = window::event_loop();
    let proxy = event_loop.create_proxy();
    let state = dataroot::state_dir().map_err(fail)?;
    // a malformed target, or one of a library that is not set, is left out: the start is then a plain one
    let target = open.and_then(Target::parse);
    let asked = target.as_ref().and_then(|t| dataroot::resolve(data.as_deref()).ok().map(|root| open_in(&root, t)));
    let forward = move |open: Option<Open>| {
        proxy.send_event(open.map_or(window::Message::Forward, window::Message::Open)).is_ok()
    };
    let Some(instance) = instance::claim(&state, asked.as_ref(), forward).map_err(fail)? else {
        println!("Merlit is already open: its window comes to the front");
        return Ok(());
    };
    #[cfg(windows)]
    if wry::webview_version().is_err() {
        return Err(fail(webview_missing()));
    }
    let Some(root) = library(data.as_deref(), || setup::system_ask(false))? else {
        return Ok(());
    };

    // The event loop needs this (main) thread: the server runs on the runtime's own threads.
    let exe = std::env::current_exe().map_err(|e| fail(format!("cannot find merlit's own executable: {e}")))?;
    let runtime = tokio::runtime::Runtime::new().map_err(|e| fail(format!("cannot start the server runtime: {e}")))?;
    let server = match runtime.block_on(merlit_dashboard::start(Some(root.clone()), args, Some(&exe))) {
        Ok(started) => Some(runtime.spawn(started.serve())),
        Err(e) if e.code == 1 => {
            join(args.port, &root, e)?;
            None
        }
        Err(e) => return Err(e),
    };
    let env = std::env::var_os(dataroot::DATA_ENV).filter(|v| !v.is_empty());
    let library = window::Library {
        own_server: server.is_some(),
        fixed: reopen::fixed_library(data.as_deref(), env.as_deref(), server.is_none()),
    };
    let shown =
        window::show(event_loop, args.port, &root, runtime.handle(), library, target.map(|t| open_in(&root, &t)));
    // Free the port before the instance: the next start may be waiting for it. A joined server goes on.
    if let Some(server) = server {
        server.abort();
        let _ = runtime.block_on(server);
    }
    drop(instance);
    // The server dies with the window: do not wait for its blocking tasks.
    runtime.shutdown_background();
    // The new process needs the port and the instance: only now.
    if shown? {
        reopen::start_again(&exe).map_err(fail)?;
    }
    Ok(())
}

fn open_in(root: &Path, target: &Target) -> Open {
    Open { root: canonicalize(root).unwrap_or_else(|_| root.into()).display().to_string(), target: target.to_string() }
}

/// What the window on the library `root` shows for `open`: None when it is of another library, malformed or
/// unknown. Reads the disk. The library is compared as text: a path that another program sent is not opened.
pub fn target_here(open: &Open, root: &Path) -> Option<Target> {
    if open.root != root.display().to_string() {
        return None;
    }
    Target::parse(&open.target).filter(|t| t.is_in(root))
}

/// The Data root, as the Dashboard names it. With none set, the question of `merlit setup`; None
/// when the user cancels it. One that is set but unusable is an error, never the question.
fn library(data: Option<&Path>, ask: impl FnOnce() -> Box<dyn setup::Ask>) -> Result<Option<PathBuf>, StartError> {
    let unusable = |message| StartError { message, code: 2 };
    let root = match dataroot::resolve(data) {
        Ok(root) => root,
        // the User config can be read and names none: that is why there is no root
        Err(_) if matches!(dataroot::config_data_root(), Ok(None)) => {
            setup::run(None, ask().as_mut(), &mut std::io::stdout().lock()).map_err(unusable)?;
            match dataroot::config_data_root().map_err(unusable)? {
                Some(root) => root,
                None => return Ok(None),
            }
        }
        Err(e) => return Err(unusable(e)),
    };
    if !root.is_dir() {
        return Err(unusable(format!(
            "The library folder {} is not there. It may be renamed, not synced yet or on a drive that is not connected. To choose another one, run `merlit setup`.",
            root.display()
        )));
    }
    Ok(Some(canonicalize(&root).unwrap_or(root)))
}

/// The port could not be bound (`error`): Ok when a Dashboard on the same Data root has it.
fn join(port: u16, root: &Path, error: StartError) -> Result<(), StartError> {
    match holder(port, PROBE_PATIENCE) {
        Holder::Dashboard(theirs) if canonicalize(&theirs).unwrap_or(theirs.clone()) == root => Ok(()),
        Holder::Dashboard(theirs) => Err(fail(format!(
            "Port {port} is used by a Merlit Dashboard that shows another library, {}. Close that Dashboard and start Merlit again, or give another port: `merlit app --port <number>`.",
            theirs.display()
        ))),
        Holder::Other => Err(fail(format!(
            "Port {port} is used by another program. Close that program and start Merlit again, or give another port: `merlit app --port <number>`."
        ))),
        Holder::Nobody => Err(error),
    }
}

/// Who listens on a port of 127.0.0.1.
#[derive(Debug, PartialEq)]
enum Holder {
    /// A Dashboard, and its Data root.
    Dashboard(PathBuf),
    /// A program that does not answer as a Dashboard does.
    Other,
    Nobody,
}

fn holder(port: u16, patience: Duration) -> Holder {
    let Ok(stream) = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), Duration::from_secs(2))
    else {
        return Holder::Nobody;
    };
    // on a thread: one time limit for the whole answer, whatever the program sends
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || tx.send(health(stream, port)));
    match rx.recv_timeout(patience) {
        Ok(Some(root)) => Holder::Dashboard(root),
        _ => Holder::Other,
    }
}

/// The `root` of `GET /api/health`.
fn health(stream: TcpStream, port: u16) -> Option<PathBuf> {
    let health = get(stream, port, "/api/health")?;
    if health["status"] != "ok" {
        return None;
    }
    health["root"].as_str().map(PathBuf::from)
}

/// The JSON answer of a Dashboard to `GET path`; None for anything else.
pub fn get(mut stream: TcpStream, port: u16, path: &str) -> Option<serde_json::Value> {
    stream
        .write_all(format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").as_bytes())
        .ok()?;
    let mut answer = String::new();
    stream.take(4 * 1024 * 1024).read_to_string(&mut answer).ok()?;
    let (head, body) = answer.split_once("\r\n\r\n")?;
    if !head.starts_with("HTTP/1.1 200 ") {
        return None;
    }
    serde_json::from_str(body).ok()
}

/// The system webview is not installed (Windows: macOS always has its own).
#[cfg(windows)]
fn webview_missing() -> &'static str {
    "Merlit cannot open its window: the Microsoft Edge WebView2 Runtime is not installed. \
     Install it (the Evergreen Bootstrapper of https://developer.microsoft.com/microsoft-edge/webview2/) and start Merlit again. \
     Or use Merlit in a browser: run `merlit dashboard`."
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// A program that sends `reply` to its first client, then closes. Returns its port.
    fn program(reply: String) -> u16 {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let _ = s.read(&mut [0; 1024]);
            s.write_all(reply.as_bytes()).unwrap();
        });
        port
    }

    fn dashboard(root: &Path) -> u16 {
        let body = serde_json::json!({ "root": root, "status": "ok" });
        program(format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n\r\n{body}"))
    }

    // scenario: desktop-app/Running browser version is joined
    // scenario: desktop-app/Port in use is explained
    #[test]
    fn the_port_probe_tells_the_same_library_another_one_and_another_program_apart() {
        let tmp = std::env::temp_dir();
        let root = canonicalize(&tmp).unwrap();
        let error = || fail("cannot bind");
        // named another way, it is still the same folder
        assert!(join(dashboard(&root.join(".")), &root, error()).is_ok());

        let other = root.join("another library");
        let e = join(dashboard(&other), &root, error()).unwrap_err();
        assert!(
            e.message.contains("another library") && e.message.contains(&other.display().to_string()) && e.code == 1,
            "{e:?}"
        );

        for reply in
            ["", "220 mail ready\r\n", "HTTP/1.1 200 OK\r\n\r\n<html>", "HTTP/1.1 200 OK\r\n\r\n{\"status\":\"ok\"}"]
        {
            let e = join(program(reply.into()), &root, error()).unwrap_err();
            assert!(e.message.contains("another program") && e.code == 1, "{reply:?}: {e:?}");
        }
        // one that never answers: the connection waits in the queue of this listener
        let silent = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = silent.local_addr().unwrap().port();
        assert_eq!(holder(port, Duration::from_millis(200)), Holder::Other);

        // nobody there (the system refused the port): its own reason is kept
        drop(silent);
        assert_eq!(join(port, &root, error()).unwrap_err().message, "cannot bind");
    }

    /// The folder window, without a window: gives the folder, or cancels.
    struct Answer(Option<PathBuf>);

    impl setup::Ask for Answer {
        fn folder(&mut self, _: Option<&Path>, _: &mut dyn Write) -> Result<Option<PathBuf>, String> {
            Ok(self.0.take())
        }
        fn subfolder(&mut self, _: &Path, _: &Path, _: &mut dyn Write) -> bool {
            false
        }
    }

    // scenario: desktop-app/No library folder asks for one
    // The only test of this crate that reads the User config: the variables are the whole process's.
    #[test]
    fn only_a_library_folder_that_is_not_set_is_asked_for() {
        let tmp = std::env::temp_dir().join(format!("merlit-app-library-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        std::env::set_var(dataroot::CONFIG_DIR_ENV, tmp.join("cfg"));
        std::env::remove_var(dataroot::DATA_ENV);
        let never = || -> Box<dyn setup::Ask> { panic!("asked") };

        // --data names a folder that is not there
        let e = library(Some(&tmp.join("gone")), never).unwrap_err();
        assert!(e.message.contains("gone") && e.message.contains("`merlit setup`") && e.code == 2, "{e:?}");

        assert_eq!(library(None, || Box::new(Answer(None))).unwrap(), None);
        let chosen = tmp.join("My library");
        let root = library(None, || Box::new(Answer(Some(chosen.clone())))).unwrap().unwrap();
        assert_eq!(root, canonicalize(&chosen).unwrap());
        // saved: the next start asks nothing, also when the folder is gone
        assert_eq!(library(None, never).unwrap(), Some(root));
        std::fs::rename(&chosen, tmp.join("moved")).unwrap();
        assert!(library(None, never).unwrap_err().message.contains("My library"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn only_a_work_of_the_library_on_screen_is_shown() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixture");
        let root = canonicalize(&fixture).unwrap();
        let paper = Target::Paper("2099_Testauthor_synthetic_paper".into());
        // named another way by the later start, it is the same library
        let open = open_in(&fixture, &paper);
        assert_eq!(target_here(&open, &root), Some(paper));
        assert_eq!(
            target_here(&Open { root: std::env::temp_dir().display().to_string(), ..open.clone() }, &root),
            None
        );
        for target in ["paper:2098_Nobody", "paper:../papers", "reference:Nobody_1900", "", "https://x.example"] {
            assert_eq!(target_here(&Open { target: target.into(), ..open.clone() }, &root), None, "{target}");
        }
    }

    // scenario: desktop-app/Missing webview is explained
    #[cfg(windows)]
    #[test]
    fn the_missing_webview_message_says_how_to_install_it_and_names_the_browser_command() {
        let m = webview_missing();
        assert!(
            m.contains("https://developer.microsoft.com/microsoft-edge/webview2/") && m.contains("`merlit dashboard`"),
            "{m}"
        );
    }
}
