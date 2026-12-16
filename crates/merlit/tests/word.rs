//! `merlit word` end to end: the built binary on folders of the test, with a certificate of the test that no
//! certificate store ever sees.

use std::process::Command;

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_merlit"))
}

#[cfg(not(windows))]
#[test]
fn the_word_pane_is_for_windows() {
    let out = bin().args(["word", "serve"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("Windows only"));
}

#[cfg(windows)]
mod serve {
    use std::net::{Ipv4Addr, SocketAddr, TcpListener};
    use std::path::PathBuf;
    use std::process::{Child, Command, Output, Stdio};
    use std::time::{Duration, Instant};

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
                let card = format!("---\nkey: Doe_2020\ntitle: \"The {library} library\"\nauthors: [Doe J.]\nyear: 2020\n---\n");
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
            let made = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
            self.write("state/word/cert.pem", &made.cert.pem());
            self.write("state/word/key.pem", &made.signing_key.serialize_pem());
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
            let answer = self.client().get(format!("{origin}/api/search?q=doe")).header("origin", origin).send().ok()?;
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

    #[test]
    fn a_port_held_by_another_program_names_it() {
        let sandbox = Sandbox::new("held");
        sandbox.certificate();
        let _held = TcpListener::bind((Ipv4Addr::LOCALHOST, sandbox.port)).unwrap();
        let (code, err) = sandbox.ends();
        assert_eq!(code, Some(1), "{err}");
        assert!(err.contains(&format!("port {}", sandbox.port)) && err.contains(&format!("(process {})", std::process::id())), "{err}");
    }

    #[test]
    fn a_missing_certificate_says_how_to_make_it() {
        let (code, err) = Sandbox::new("nocert").ends();
        assert_eq!(code, Some(1), "{err}");
        assert!(err.contains("cert.pem") && err.contains("`merlit word enable`"), "{err}");
    }
}
