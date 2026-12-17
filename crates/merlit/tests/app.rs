//! `merlit app` end to end. No test opens a window: they read the built binary, and run the one
//! system where `merlit app` only explains.

use std::process::Command;

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_merlit"))
}

// `merlit app` takes the Dashboard's options (the port, the launchers), and is listed beside it.
#[test]
fn app_help_lists_the_dashboard_options() {
    let out = bin().args(["app", "--help"]).output().unwrap();
    assert!(out.status.success());
    let help = String::from_utf8_lossy(&out.stdout);
    for option in ["--port", "--data", "--launcher", "--open="] {
        assert!(help.contains(option), "{option} missing from:\n{help}");
    }
    let top = String::from_utf8_lossy(&bin().arg("--help").output().unwrap().stdout).into_owned();
    assert!(top.lines().any(|l| l.trim_start().starts_with("app ")), "{top}");
}

// scenario: desktop-app/Icon start shows no terminal
// The manifest is stored as plain text in the resources of the executable.
#[cfg(windows)]
#[test]
fn the_windows_binary_carries_the_console_manifest_setting() {
    let exe = std::fs::read(env!("CARGO_BIN_EXE_merlit")).unwrap();
    let has = |needle: &str| exe.windows(needle.len()).any(|w| w == needle.as_bytes());
    assert!(has("<consoleAllocationPolicy"), "manifest setting missing");
    assert!(has(">detached</consoleAllocationPolicy>"), "setting is not detached");
}

// scenario: desktop-app/System without a window is told
#[cfg(not(any(windows, target_os = "macos")))]
#[test]
fn app_on_a_system_without_a_window_names_the_dashboard_command() {
    let out = bin().arg("app").output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("`merlit dashboard`"), "{err}");
}

/// Starts of `merlit app` that end before a window opens: their standard error is a pipe, so they
/// print what an icon start shows in a message box.
#[cfg(any(windows, target_os = "macos"))]
mod starts {
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, TcpListener, TcpStream};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Output, Stdio};
    use std::time::{Duration, Instant};

    /// The state dir, the User config and two empty libraries of one test.
    struct Sandbox(PathBuf);

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl Sandbox {
        fn new(name: &str) -> Sandbox {
            let dir = std::env::temp_dir().join(format!("merlit-app-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            for sub in ["state", "library", "another library"] {
                std::fs::create_dir_all(dir.join(sub)).unwrap();
            }
            Sandbox(dir)
        }

        fn command(&self, command: &str, library: &str, port: u16) -> Command {
            let mut c = super::bin();
            c.arg(command)
                .arg("--data")
                .arg(self.0.join(library))
                .args(["--port", &port.to_string()])
                .env("MERLIT_CONFIG_DIR", self.0.join("cfg"))
                .env("MERLIT_STATE_DIR", self.0.join("state"))
                .env_remove("MERLIT_DATA")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            c
        }

        /// `merlit app`, which must end by itself: one that opened a window is killed.
        fn app(&self, library: &str, port: u16) -> Output {
            ends(self.command("app", library, port).spawn().unwrap())
        }
    }

    fn ends(mut child: Child) -> Output {
        let deadline = Instant::now() + Duration::from_secs(60);
        while child.try_wait().unwrap().is_none() {
            if Instant::now() > deadline {
                let _ = child.kill();
                panic!("merlit app did not end");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        child.wait_with_output().unwrap()
    }

    fn listen() -> (TcpListener, u16) {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        (l, port)
    }

    fn refused(out: &Output, code: i32, texts: &[&str]) {
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(code), "{err}");
        for t in texts {
            assert!(err.contains(t), "{t} missing from: {err}");
        }
    }

    // scenario: desktop-app/Second start brings the window forward
    // This test stands for the first start, on another library and port: the lock, the file beside
    // it, and the answer.
    #[test]
    fn a_second_start_calls_the_open_window_and_ends() {
        let s = Sandbox::new("second");
        let state = s.0.join("state");
        let lock = std::fs::File::create(state.join("app.lock")).unwrap();
        lock.lock().unwrap();
        let (listener, port) = listen();
        let token = "0123456789abcdef0123456789abcdef";
        std::fs::write(
            state.join("app.json"),
            format!(r#"{{"pid":{},"port":{port},"token":"{token}"}}"#, std::process::id()),
        )
        .unwrap();
        let first = std::thread::spawn(move || {
            let (mut c, _) = listener.accept().unwrap();
            let mut sent = [0; 32];
            c.read_exact(&mut sent).unwrap();
            c.write_all(b"ok").unwrap();
            sent
        });
        let (_held, taken) = listen();
        let out = s.app("another library", taken);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(first.join().unwrap(), token.as_bytes());
    }

    // This test stands for a first start of a version that reads the token only and then closes: a target,
    // known or malformed, makes no difference to it.
    #[test]
    fn an_older_open_window_still_comes_forward_for_a_start_with_a_target() {
        let s = Sandbox::new("older");
        let state = s.0.join("state");
        let lock = std::fs::File::create(state.join("app.lock")).unwrap();
        lock.lock().unwrap();
        let (listener, port) = listen();
        std::fs::write(
            state.join("app.json"),
            format!(r#"{{"pid":{},"port":{port},"token":"{}"}}"#, std::process::id(), "0".repeat(32)),
        )
        .unwrap();
        let first = std::thread::spawn(move || {
            for _ in 0..4 {
                let (mut c, _) = listener.accept().unwrap();
                c.read_exact(&mut [0; 32]).unwrap();
                c.write_all(b"ok").unwrap();
            }
            listener.set_nonblocking(true).unwrap();
            listener.accept().is_err()
        });
        for open in ["--open=paper:2020_Doe", "--open=reference:Roe_2005", "--open=../--data", "--open="] {
            let out = ends(s.command("app", "library", port).arg(open).spawn().unwrap());
            assert!(out.status.success(), "{open}: {}", String::from_utf8_lossy(&out.stderr));
        }
        assert!(first.join().unwrap(), "one call for each start");
    }

    // scenario: desktop-app/Port in use is explained
    #[test]
    fn a_port_held_by_another_program_is_explained() {
        let s = Sandbox::new("program");
        let (listener, port) = listen();
        std::thread::spawn(move || listener.incoming().for_each(drop));
        refused(&s.app("library", port), 1, &["another program", &port.to_string()]);
    }

    // scenario: desktop-app/Port in use is explained
    #[test]
    fn a_port_held_by_the_dashboard_of_another_library_is_explained() {
        let s = Sandbox::new("other");
        let (listener, port) = listen();
        drop(listener);
        let mut dashboard = s
            .command("dashboard", "another library", port)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        while TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        let out = s.command("app", "library", port).spawn().map(ends);
        let _ = dashboard.kill();
        let _ = dashboard.wait();
        refused(&out.unwrap(), 1, &["another library", "Dashboard"]);
    }

    // An explicit folder that cannot be used is an error, never the folder window.
    #[test]
    fn a_library_folder_that_is_not_there_is_an_error() {
        let s = Sandbox::new("gone");
        let (_held, port) = listen();
        refused(&s.app("gone", port), 2, &["gone", "`merlit setup`"]);
        assert!(!Path::new(&s.0.join("gone")).exists());
    }

    // scenario: desktop-app/Missing webview is explained
    #[cfg(windows)]
    #[test]
    fn a_missing_webview_is_explained() {
        let s = Sandbox::new("webview");
        let (_held, port) = listen();
        let empty = s.0.join("no webview");
        std::fs::create_dir_all(&empty).unwrap();
        let out =
            ends(s.command("app", "library", port).env("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", &empty).spawn().unwrap());
        refused(
            &out,
            1,
            &["WebView2", "https://developer.microsoft.com/microsoft-edge/webview2/", "`merlit dashboard`"],
        );
    }
}
