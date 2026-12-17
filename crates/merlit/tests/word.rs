//! `merlit word` end to end: the built binary on folders of the test, with a certificate of the test that no
//! certificate store ever sees.

use std::process::Command;

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_merlit"))
}

#[cfg(not(windows))]
#[test]
fn the_word_pane_is_for_windows() {
    for action in ["serve", "enable", "disable", "status", "stop", "start"] {
        let out = bin().args(["word", action]).output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{action}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("Windows only"), "{action}");
    }
}

#[cfg(windows)]
mod serve {
    use std::net::{Ipv4Addr, SocketAddr, TcpListener};
    use std::path::PathBuf;
    use std::process::{Child, Command, Output, Stdio};
    use std::time::{Duration, Instant};

    use merlit_cli::word::{cert, setup::Holder, windows, Address};
    use serde_json::Value;

    /// The User config, the state folder and two libraries of one test, and the service it started.
    struct Sandbox {
        dir: PathBuf,
        port: u16,
        service: Option<Child>,
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            if let Some(mut service) = self.service.take() {
                let _ = service.kill();
                let _ = service.wait();
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl Sandbox {
        fn new(name: &str) -> Sandbox {
            let dir = std::env::temp_dir().join(format!("merlit-word-serve-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port();
            let sandbox = Sandbox { dir, port, service: None };
            for library in ["first", "second"] {
                let card = format!(
                    "---\nkey: Doe_2020\ntitle: \"The {library} library\"\nauthors: [Doe J.]\nyear: 2020\n---\n"
                );
                sandbox.write(&format!("{library}/papers/doe/card.md"), &card);
            }
            sandbox.choose("first");
            sandbox
        }

        fn write(&self, path: &str, text: &str) {
            let path = self.dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }

        /// Name this library in the User config.
        fn choose(&self, library: &str) {
            self.write("cfg/config.toml", &format!("data_root = '{}'\n", self.dir.join(library).display()));
        }

        fn certificate(&self) {
            let (cert, key) = cert::make(chrono::Utc::now()).unwrap();
            self.write("state/word/cert.pem", &cert.pem);
            self.write("state/word/key.pem", &key);
        }

        fn serve(&self) -> Command {
            let mut c = super::bin();
            c.args(["word", "serve", "--port", &self.port.to_string()])
                .env("MERLIT_CONFIG_DIR", self.dir.join("cfg"))
                .env("MERLIT_STATE_DIR", self.dir.join("state"))
                .env_remove("MERLIT_DATA")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            c
        }

        /// A start that must end by itself.
        fn ends(&self) -> (Option<i32>, String) {
            let mut child = self.serve().spawn().unwrap();
            let deadline = Instant::now() + Duration::from_secs(60);
            while child.try_wait().unwrap().is_none() {
                if Instant::now() > deadline {
                    let _ = child.kill();
                    panic!("merlit word serve did not end");
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let Output { status, stderr, .. } = child.wait_with_output().unwrap();
            (status.code(), String::from_utf8_lossy(&stderr).into_owned())
        }

        fn client(&self) -> reqwest::blocking::Client {
            let cert = std::fs::read(self.dir.join("state/word/cert.pem")).unwrap();
            reqwest::blocking::Client::builder()
                .no_proxy()
                .tls_built_in_root_certs(false)
                .add_root_certificate(reqwest::Certificate::from_pem(&cert).unwrap())
                .resolve("localhost", SocketAddr::from((Ipv4Addr::LOCALHOST, self.port)))
                .build()
                .unwrap()
        }

        /// The title of the only paper, as the pane finds it.
        fn title(&self) -> Option<String> {
            let origin = format!("https://localhost:{}", self.port);
            let answer =
                self.client().get(format!("{origin}/api/search?q=doe")).header("origin", origin).send().ok()?;
            let found: Value = serde_json::from_str(&answer.text().unwrap()).unwrap();
            Some(found["hits"][0]["title"].as_str().unwrap_or_else(|| panic!("{found}")).to_string())
        }
    }

    // scenario: word-citations/Pane works with the Dashboard closed
    #[test]
    fn the_service_answers_over_https_follows_the_data_root_and_starts_once() {
        let mut sandbox = Sandbox::new("once");
        sandbox.certificate();
        sandbox.service = Some(sandbox.serve().spawn().unwrap());
        let deadline = Instant::now() + Duration::from_secs(60);
        let title = loop {
            match sandbox.title() {
                Some(title) => break title,
                None => assert!(Instant::now() < deadline, "the service does not answer"),
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        assert_eq!(title, "The first library");
        let page = sandbox.client().get(format!("https://localhost:{}/word.html", sandbox.port)).send().unwrap();
        assert!(page.status().is_success());

        // another library chosen while it runs
        sandbox.choose("second");
        assert_eq!(sandbox.title().unwrap(), "The second library");

        // a second start
        assert_eq!(sandbox.ends(), (Some(0), String::new()));
        assert!(sandbox.service.as_mut().unwrap().try_wait().unwrap().is_none(), "the first one goes on");
    }

    // scenario: word-citations/Pane opens the paper in Merlit
    // The test holds the place of the open window, so that none opens: it gets what the started `merlit app` sends.
    #[test]
    fn open_in_merlit_calls_the_window_with_the_paper() {
        use std::io::{Read, Write};
        let mut sandbox = Sandbox::new("open");
        sandbox.certificate();
        let window = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let token = "0123456789abcdef0123456789abcdef";
        let info = format!(
            r#"{{"pid":{},"port":{},"token":"{token}"}}"#,
            std::process::id(),
            window.local_addr().unwrap().port()
        );
        sandbox.write("state/app.json", &info);
        let lock = std::fs::File::create(sandbox.dir.join("state/app.lock")).unwrap();
        lock.lock().unwrap();
        sandbox.service = Some(sandbox.serve().spawn().unwrap());
        let deadline = Instant::now() + Duration::from_secs(60);
        while sandbox.title().is_none() {
            assert!(Instant::now() < deadline, "the service does not answer");
            std::thread::sleep(Duration::from_millis(100));
        }
        let origin = format!("https://localhost:{}", sandbox.port);
        let ask = |key: &str| {
            let request = sandbox
                .client()
                .post(format!("{origin}/api/open"))
                .header("origin", &origin)
                .header("content-type", "application/json");
            request.body(format!(r#"{{"key":"{key}"}}"#)).send().unwrap().status().as_u16()
        };
        assert_eq!(ask("Nobody_1900"), 404);
        assert_eq!(ask("Doe_2020"), 200);
        window.set_nonblocking(true).unwrap();
        let (mut call, _) = loop {
            match window.accept() {
                Ok(call) => break call,
                Err(_) => assert!(Instant::now() < deadline, "merlit app does not call"),
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        call.set_nonblocking(false).unwrap();
        call.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let mut sent = [0; 32];
        call.read_exact(&mut sent).unwrap();
        assert_eq!(sent, token.as_bytes());
        call.write_all(b"ok").unwrap();
        let mut rest = String::new();
        call.read_to_string(&mut rest).unwrap();
        let open: Value = serde_json::from_str(&rest).unwrap();
        assert_eq!(open["target"], "paper:doe", "{open}");
        assert!(open["root"].as_str().unwrap().ends_with("first"), "{open}");
        assert!(window.accept().is_err(), "nothing for the unknown key");
    }

    #[test]
    fn a_port_held_by_another_program_names_it() {
        let sandbox = Sandbox::new("held");
        sandbox.certificate();
        let _held = TcpListener::bind((Ipv4Addr::LOCALHOST, sandbox.port)).unwrap();
        let (code, err) = sandbox.ends();
        assert_eq!(code, Some(1), "{err}");
        assert!(
            err.contains(&format!("port {}", sandbox.port))
                && err.contains(&format!("(process {})", std::process::id())),
            "{err}"
        );
    }

    #[test]
    fn a_missing_certificate_says_how_to_make_it() {
        let (code, err) = Sandbox::new("nocert").ends();
        assert_eq!(code, Some(1), "{err}");
        assert!(err.contains("cert.pem") && err.contains("`merlit word enable`"), "{err}");
    }

    #[test]
    fn the_service_is_started_found_and_stopped_and_only_ours_is() {
        let sandbox = Sandbox::new("start");
        sandbox.certificate();
        let address = Address { port: sandbox.port, ..Address::default() };
        let cert = sandbox.dir.join("state/word/cert.pem");
        let (certs, exe) = ([cert.clone()], [PathBuf::from(env!("CARGO_BIN_EXE_merlit"))]);
        assert_eq!(windows::holder(&address, &certs, &exe), Holder::Nobody);

        windows::start(sandbox.serve(), &address, &cert).unwrap();
        let found = windows::holder(&address, &certs, &exe);
        let Holder::Service { pid, exe: running } = found else { panic!("{found:?}") };
        // another program, or another certificate, is not our service
        let other = windows::holder(&address, &certs, &[PathBuf::from(r"C:\other\merlit.exe")]);
        let unproven = windows::holder(&address, &[], &exe);
        let refused = windows::stop(pid, &PathBuf::from(r"C:\other\merlit.exe"));
        let alive = sandbox.title();
        let stopped = windows::stop(pid, &running);
        assert!(matches!(other, Holder::Other { merlit: false, .. }), "{other:?}");
        assert!(matches!(unproven, Holder::Other { merlit: true, .. }), "{unproven:?}");
        assert!(refused.is_err() && alive.is_some());
        assert_eq!((stopped, windows::holder(&address, &certs, &exe)), (Ok(()), Holder::Nobody));
    }

    #[test]
    fn a_service_that_cannot_start_is_said() {
        let sandbox = Sandbox::new("nostart");
        let address = Address { port: sandbox.port, ..Address::default() };
        let why = windows::start(sandbox.serve(), &address, &sandbox.dir.join("state/word/cert.pem")).unwrap_err();
        assert!(why.contains("ended at once"), "{why}");
    }

    #[test]
    fn under_cargo_the_account_of_the_user_is_out_of_reach() {
        let sandbox = Sandbox::new("account");
        // `status` first: it changes nothing, and stops the test when the refusal is gone
        for action in ["status", "enable", "disable", "stop", "start"] {
            let out = super::bin()
                .args(["word", action])
                .env("MERLIT_CONFIG_DIR", sandbox.dir.join("cfg"))
                .env("MERLIT_STATE_DIR", sandbox.dir.join("state"))
                .output()
                .unwrap();
            let why = String::from_utf8_lossy(&out.stderr).into_owned();
            assert_eq!(out.status.code(), Some(1), "{action}: {why}");
            assert!(why.contains("does not touch the certificates and the registry"), "{action}: {why}");
            assert!(!sandbox.dir.join("state").exists(), "{action}");
        }
    }
}
