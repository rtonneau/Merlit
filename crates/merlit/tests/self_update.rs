//! `merlit self-update` without an install receipt: it prints how to update and exits 0, with no
//! network. The receipt folder is `AXOUPDATER_CONFIG_PATH` (axoupdater), pointed at an empty temp dir.
//! What surrounds an update, the stop and the new start of the Word service, runs on a system of the test.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;

use merlit_cli::word::setup::{stopped_during, Holder, Place, System, Unconfirmed, Value};

// scenario: installation/Copy without a receipt is told how to update
#[test]
fn no_receipt_prints_the_hint_and_exits_zero() {
    let dir = std::env::temp_dir().join(format!("merlit-selfupdate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for args in [&["self-update", "--check"][..], &["self-update"][..]] {
        let out = Command::new(env!("CARGO_BIN_EXE_merlit"))
            .args(args)
            .current_dir(&dir)
            .env("AXOUPDATER_CONFIG_PATH", &dir)
            .env_remove("AXOUPDATER_CONFIG_WORKING_DIR")
            .output()
            .unwrap();
        let s = String::from_utf8(out.stdout).unwrap();
        assert!(out.status.success(), "{args:?}: {s}{}", String::from_utf8_lossy(&out.stderr));
        assert!(s.contains("rerun the installer"), "{s}");
        assert!(s.contains("https://github.com/rtonneau/Merlit/releases"), "{s}");
    }
}

/// What an update answers, and why the service does not run again; Err: the update did not run.
type Updated = Result<(Result<(), String>, Option<String>), String>;

/// An account with or without a Word service; what is done to it, in order.
struct Pc {
    service: RefCell<Option<PathBuf>>,
    log: RefCell<Vec<String>>,
    failing: &'static str,
}

impl Pc {
    fn new(service: Option<&str>, failing: &'static str) -> Pc {
        Pc { service: RefCell::new(service.map(PathBuf::from)), log: RefCell::default(), failing }
    }

    fn note(&self, what: &str) -> Result<(), String> {
        self.log.borrow_mut().push(what.into());
        if what == self.failing {
            Err(format!("{what} failed"))
        } else {
            Ok(())
        }
    }

    /// What the update answers, why the service does not run again, and the order of it all.
    fn update(&self) -> (Updated, Vec<String>) {
        let place = Place { dir: Path::new("word"), exe: Path::new("merlit.exe") };
        let done = stopped_during(self, &place, || self.note("update"));
        (done, self.log.take())
    }
}

/// No certificate, no registry value and no file changes: an update never makes Windows ask.
impl System for Pc {
    fn value(&self, _: Value) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn holder(&self, _: &[PathBuf], _: &[PathBuf]) -> Holder {
        self.service.borrow().clone().map_or(Holder::Nobody, |exe| Holder::Service { pid: 7, exe })
    }
    fn stop(&self, _: u32, _: &Path) -> Result<(), String> {
        self.note("stop")?;
        *self.service.borrow_mut() = None;
        Ok(())
    }
    fn start(&self, exe: &Path, _: &Path) -> Result<(), String> {
        self.note(&format!("start {}", exe.display()))
    }
    fn trusted(&self, _: &[u8]) -> Result<bool, String> {
        unreachable!()
    }
    fn trust(&self, _: &[u8]) -> Result<(), Unconfirmed> {
        unreachable!()
    }
    fn untrust(&self, _: &[u8]) -> Result<(), Unconfirmed> {
        unreachable!()
    }
    fn set_value(&self, _: Value, _: Option<&str>) -> Result<(), String> {
        unreachable!()
    }
    fn write(&self, _: &Path, _: &[u8], _: bool) -> Result<(), String> {
        unreachable!()
    }
}

#[test]
fn the_word_service_stops_before_the_update_and_starts_after_it_also_when_it_failed() {
    let order = ["stop", "update", "start merlit.exe"].map(String::from).to_vec();
    assert_eq!(Pc::new(Some("merlit.exe"), "").update(), (Ok((Ok(()), None)), order.clone()));
    let failed = Err("update failed".to_string());
    assert_eq!(Pc::new(Some("merlit.exe"), "update").update(), (Ok((failed, None)), order.clone()));

    // a service that does not run again is said, and the update stays done
    let (done, log) = Pc::new(Some("merlit.exe"), "start merlit.exe").update();
    assert!(
        matches!(&done, Ok((Ok(()), Some(why))) if why.contains("start merlit.exe failed") && why.contains("`merlit word enable`")),
        "{done:?}"
    );
    assert_eq!(log, order);

    // one that cannot be stopped: the program is not replaced
    assert_eq!(Pc::new(Some("merlit.exe"), "stop").update(), (Err("stop failed".into()), vec!["stop".into()]));
}

#[test]
fn with_the_word_pane_off_only_the_update_runs() {
    assert_eq!(Pc::new(None, "").update(), (Ok((Ok(()), None)), vec!["update".into()]));
}
