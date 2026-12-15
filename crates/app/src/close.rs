//! Closing the App window: what the user must know or decide first. The page says what is typed and
//! not saved (dashboard/web/src/appWindow.ts), the server says which run is active. One time limit
//! for both, and no answer means nothing to ask.

use std::future::Future;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use merlit_cli::{ingest::pid_alive, settings::machine_name};
use serde_json::Value;

use crate::{links, start};

/// How long the page and the server together may hold a close.
pub const PATIENCE: Duration = Duration::from_secs(2);

/// Asks the page, which answers with a message ([`page_answer`]). A page still loading, or of a
/// Dashboard without this function, does not answer.
pub const ASK_PAGE: &str = "window.merlitUnsaved?.()";

/// Longest reason shown, in characters.
const REASON_MAX: usize = 300;

/// What a message of the page at `from` says: the reason why something is unsaved, or Some(None)
/// for nothing. None when it is not such a message, or not from the Dashboard (`own`, `host:port`).
pub fn page_answer(from: &str, own: &str, message: &str) -> Option<Option<String>> {
    if !links::is_dashboard(from, own) {
        return None;
    }
    match serde_json::from_str::<Value>(message).ok()?.get("unsaved")? {
        Value::Null => Some(None),
        Value::String(reason) => Some(Some(reason.chars().take(REASON_MAX).collect())),
        _ => None,
    }
}

/// The question to ask before closing, None to close at once. `page` gets the page's answer.
pub fn question(port: u16, page: &mpsc::Receiver<Option<String>>, patience: Duration) -> Option<String> {
    let end = Instant::now() + patience;
    let (tx, server) = mpsc::channel();
    // on a thread: the server may never end its answer
    std::thread::spawn(move || {
        let stream = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), patience).ok()?;
        tx.send(active(&start::get(stream, port, "/api/ingest/status")?)).ok()
    });
    // an answer already there is taken even when no time is left
    let unsaved = page.recv_timeout(end.saturating_duration_since(Instant::now())).ok().flatten();
    let run = server.recv_timeout(end.saturating_duration_since(Instant::now())).ok().flatten();
    text(run, unsaved.as_deref())
}

/// The run that is active on this machine, from `GET /api/ingest/status`: its `lock` is the Data
/// root's, held by a Batch too. A lock left by a dead run, and a run of another desktop on the same
/// library, are not.
fn active(status: &Value) -> Option<&'static str> {
    let alive = |pid: &Value| pid.as_i64().is_some_and(pid_alive);
    let lock = &status["lock"];
    if lock["machine"] == machine_name() && alive(&lock["pid"]) {
        return Some(if lock["kind"] == "batch" { "A Batch" } else { "An Ingest run" });
    }
    // an Ingest run that has only just started has no pid yet
    let pid = &status["run"]["pid"];
    (status["live"] == true && (pid.is_null() || alive(pid))).then_some("An Ingest run")
}

fn text(run: Option<&str>, unsaved: Option<&str>) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(run) = run {
        parts.push(format!("{run} is active. It continues without the window."));
    }
    if let Some(reason) = unsaved {
        parts.push(format!("What you typed will be lost: {reason}."));
    }
    if parts.is_empty() {
        return None;
    }
    parts.push("Close Merlit?".into());
    Some(parts.join("\n\n"))
}

/// Show `question` in a system dialog that belongs to `window`, without waiting. The answer: true to close.
/// shortcut: on Windows the buttons are OK and Cancel; other labels need the version 6 common
/// controls (a manifest entry and rfd's `common-controls-v6`).
pub fn ask(window: &tao::window::Window, question: &str) -> impl Future<Output = bool> + Send + 'static {
    use rfd::{AsyncMessageDialog, MessageButtons, MessageDialogResult, MessageLevel};
    let answer = AsyncMessageDialog::new()
        .set_parent(window)
        .set_title("Merlit")
        .set_level(MessageLevel::Warning)
        .set_description(question)
        .set_buttons(MessageButtons::OkCancelCustom("Close".into(), "Cancel".into()))
        .show();
    async move {
        match answer.await {
            MessageDialogResult::Ok => true,
            MessageDialogResult::Custom(label) => label == "Close",
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// A server that gives `status` to its first client. Returns its port.
    fn server(status: Value) -> u16 {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let _ = s.read(&mut [0; 1024]);
            s.write_all(format!("HTTP/1.1 200 OK\r\n\r\n{status}").as_bytes()).unwrap();
        });
        port
    }

    /// The page's answer, already given.
    fn page(unsaved: Option<&str>) -> mpsc::Receiver<Option<String>> {
        let (tx, rx) = mpsc::channel();
        tx.send(unsaved.map(str::to_string)).unwrap();
        rx
    }

    fn batch() -> Value {
        json!({ "run": null, "lock": { "machine": machine_name(), "kind": "batch", "started": "", "pid": std::process::id() } })
    }

    // scenario: desktop-app/Idle app closes at once
    #[test]
    fn nothing_running_and_nothing_unsaved_asks_nothing() {
        let start = Instant::now();
        assert_eq!(question(server(json!({ "run": null, "lock": null })), &page(None), Duration::from_secs(20)), None);
        assert!(start.elapsed() < Duration::from_secs(10), "it waited for the limit");
    }

    // scenario: desktop-app/Running work is announced
    // scenario: desktop-app/Unsaved input is asked about
    #[test]
    fn a_run_and_unsaved_input_are_one_question() {
        let patience = Duration::from_secs(20);
        let q = question(server(batch()), &page(None), patience).unwrap();
        assert!(q.contains("A Batch is active. It continues without the window.") && !q.contains("typed"), "{q}");
        let q = question(server(json!({ "lock": null })), &page(Some("the ruling box")), patience).unwrap();
        assert!(q.contains("will be lost: the ruling box.") && !q.contains("continues"), "{q}");
        let q = question(server(batch()), &page(Some("the ruling box")), patience).unwrap();
        assert!(q.contains("A Batch") && q.contains("the ruling box") && q.matches('?').count() == 1, "{q}");
    }

    #[test]
    fn a_page_or_a_server_that_never_answers_holds_the_close_for_the_limit_only() {
        let silent = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = silent.local_addr().unwrap().port();
        let (_kept, never) = mpsc::channel();
        let patience = Duration::from_millis(300);
        let start = Instant::now();
        assert_eq!(question(port, &never, patience), None);
        let took = start.elapsed();
        // one limit for both, not one each
        assert!(took >= patience && took < patience * 2, "{took:?}");
        // what the other one said is still asked
        assert!(question(server(batch()), &never, patience).unwrap().contains("A Batch"));
        assert!(question(port, &page(Some("typed")), patience).unwrap().contains("typed"));
    }

    #[test]
    fn only_a_live_run_of_this_machine_is_active() {
        let me = std::process::id();
        let lock = |machine: &str, kind: &str, pid: i64| json!({ "lock": { "machine": machine, "kind": kind, "pid": pid } });
        assert_eq!(active(&lock(&machine_name(), "ingest", me.into())), Some("An Ingest run"));
        assert_eq!(active(&lock(&machine_name(), "batch", 0)), None, "left by a dead run");
        assert_eq!(active(&lock("another desktop", "batch", me.into())), None);
        assert_eq!(active(&json!({ "live": true, "run": { "pid": null } })), Some("An Ingest run"));
        assert_eq!(active(&json!({ "live": true, "run": { "pid": me } })), Some("An Ingest run"));
        assert_eq!(active(&json!({ "live": true, "run": { "pid": 0 } })), None, "its lock file was left");
        assert_eq!(active(&json!({ "live": false, "run": { "pid": me } })), None);
    }

    #[test]
    fn only_the_dashboard_page_can_answer() {
        let own = "127.0.0.1:7878";
        let said = r#"{"unsaved":"typed"}"#;
        assert_eq!(page_answer("http://127.0.0.1:7878/", own, said), Some(Some("typed".into())));
        assert_eq!(page_answer("http://127.0.0.1:7878/", own, r#"{"unsaved":null}"#), Some(None));
        for from in ["http://127.0.0.1:7879/", "https://evil.example/", "about:blank", "data:text/html,x"] {
            assert_eq!(page_answer(from, own, said), None, "{from}");
        }
        for message in ["", "close", "{}", r#"{"unsaved":1}"#] {
            assert_eq!(page_answer("http://127.0.0.1:7878/", own, message), None, "{message}");
        }
    }
}
