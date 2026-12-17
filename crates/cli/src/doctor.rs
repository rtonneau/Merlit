//! `merlit doctor`: one line per check of this machine's setup, `ok`, `warn` or `fail`, and for
//! every line that is not `ok` the command or link that fixes it. The checks are a pure function
//! ([`checks`]) over the facts [`gather`] reads (version, Data root, state dir, `claude`, keys), so
//! they are tested without the real keyring. Only a failure blocks use (no Data root); a missing
//! key or CLI is a warning. No line holds a key value. The Word pane is checked only when it is there.

use std::path::{Path, PathBuf};

use crate::apikeys::{Keys, KEYS};
use crate::word::{
    self,
    setup::{Action, Status},
};
use crate::{data, dataroot};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Ok,
    Warn,
    Fail,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub level: Level,
    pub name: &'static str,
    pub detail: String,
    /// The command or link that fixes a non-ok check.
    pub fix: Option<String>,
}

/// What [`gather`] found; [`checks`] judges it.
#[derive(Debug, Clone)]
pub struct Facts {
    pub version: String,
    pub exe: Option<PathBuf>,
    /// The Data root found, or why not.
    pub data_root: Result<PathBuf, String>,
    /// Whether it holds the marker `.merlit-data.toml`.
    pub marked: bool,
    /// The state dir, or why it is unusable (not writable).
    pub state: Result<PathBuf, String>,
    /// The first line of `claude --version`, or None when `claude` is not on PATH.
    pub claude: Option<String>,
    pub mistral: bool,
    pub openalex: bool,
    pub crossref: bool,
    /// The Word pane, or why it cannot be looked at; None when nothing of it is on this account.
    pub word: Option<Result<Status, String>>,
}

fn line(level: Level, name: &'static str, detail: impl Into<String>, fix: Option<&str>) -> Check {
    Check { level, name, detail: detail.into(), fix: fix.map(String::from) }
}

/// The checks of `facts`, in print order.
pub fn checks(f: &Facts) -> Vec<Check> {
    let mut v = Vec::new();
    let exe = f.exe.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "unknown path".into());
    v.push(line(Level::Ok, "merlit", format!("{} at {exe}", f.version), None));
    v.push(match (&f.data_root, f.marked) {
        (Ok(p), true) => line(Level::Ok, "Data root", format!("{} (has {})", p.display(), data::MARKER), None),
        (Ok(p), false) => {
            line(Level::Fail, "Data root", format!("{} has no {}", p.display(), data::MARKER), Some("merlit setup"))
        }
        (Err(e), _) => line(Level::Fail, "Data root", e.clone(), Some("merlit setup")),
    });
    v.push(match &f.state {
        Ok(p) => line(Level::Ok, "State dir", format!("{} is writable", p.display()), None),
        Err(e) => line(Level::Warn, "State dir", e.clone(), Some("set MERLIT_STATE_DIR to a writable folder")),
    });
    v.push(match &f.claude {
        Some(ver) => line(Level::Ok, "claude CLI", ver.clone(), None),
        None => line(
            Level::Warn,
            "claude CLI",
            "not on PATH (Batches and the content agents need it)",
            Some("https://docs.claude.com/en/docs/claude-code/setup"),
        ),
    });
    let key = |set: bool, name: &'static str, label: &str, env: &str, fix: &str| {
        if set {
            line(Level::Ok, name, format!("{label} set"), None)
        } else {
            line(Level::Warn, name, format!("{label} not set (optional: {env})"), Some(fix))
        }
    };
    v.push(key(
        f.mistral,
        "Mistral key",
        "Mistral API key",
        "MISTRAL_API_KEY",
        "set MISTRAL_API_KEY, or python -m keyring set mistral api_key (needed by merlit ocr)",
    ));
    let other = |name: &str| KEYS.iter().find(|k| k.name == name).expect("a known key");
    let (oa, cr) = (other("openalex"), other("crossref"));
    v.push(key(f.openalex, "OpenAlex key", oa.label, oa.env, "merlit apikeys set openalex, or set OPENALEX_API_KEY"));
    v.push(key(
        f.crossref,
        "Crossref token",
        cr.label,
        cr.env,
        "merlit apikeys set crossref, or set CROSSREF_PLUS_TOKEN",
    ));
    v.extend(f.word.iter().flat_map(word_checks));
    v
}

/// The certificate, the registration and the service of the Word pane, then what else is wrong with it.
fn word_checks(word: &Result<Status, String>) -> Vec<Check> {
    const ENABLE: &str = "merlit word enable";
    let s = match word {
        Ok(s) => s,
        Err(why) => {
            return vec![line(
                Level::Warn,
                "Word pane",
                format!("cannot be checked: {why}"),
                Some("merlit word status"),
            )]
        }
    };
    let check = |ok: bool, name, detail: String| {
        line(if ok { Level::Ok } else { Level::Warn }, name, detail, (!ok).then_some(ENABLE))
    };
    let mut v = Vec::new();
    if s.turned_on() {
        let end = s.expires.map(|end| end.format("%Y-%m-%d").to_string()).unwrap_or_default();
        v.push(check(
            s.certificate,
            "Word certificate",
            match (s.certificate, s.ends_soon) {
                (true, _) => format!("trusted until {end}"),
                (_, true) => format!("close to its end or past it ({end}); enabling again renews it"),
                _ => "missing, without its key, or not trusted by Windows".into(),
            },
        ));
        v.push(check(
            s.registered,
            "Word add-in",
            if s.registered { "registered" } else { "not registered for Word" }.into(),
        ));
        v.push(check(
            s.running && s.sign_in,
            "Word service",
            match (s.running, s.sign_in) {
                (true, true) => "runs, and starts at sign-in",
                (true, false) => "runs, but this program does not start it at sign-in",
                (false, _) => "does not answer",
            }
            .into(),
        ));
    }
    let fix = if s.turned_on() { ENABLE } else { "merlit word disable" };
    v.extend(s.notes.iter().map(|note| line(Level::Warn, "Word pane", note.clone(), Some(fix))));
    v
}

/// Look at the Word pane. One that cannot be looked at is worth a line only when its certificate is here.
fn word_pane() -> Option<Result<Status, String>> {
    if !cfg!(windows) {
        return None;
    }
    match word::setup::run(Action::Status) {
        Ok(status) => status.present.then_some(Ok(status)),
        Err(why) => word::cert_files().is_ok_and(|f| f.cert.exists()).then_some(Err(why)),
    }
}

/// `claude --version`'s first line; None when it cannot be run.
fn claude_version() -> Option<String> {
    let names: &[&str] = if cfg!(windows) { &["claude", "claude.cmd"] } else { &["claude"] };
    names.iter().find_map(|n| {
        let out = std::process::Command::new(n).arg("--version").output().ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        Some(text.lines().next().unwrap_or("").trim().to_string()).filter(|s| !s.is_empty())
    })
}

fn writable(dir: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{} cannot be created: {e}", dir.display()))?;
    let probe = dir.join(format!(".doctor-{}", std::process::id()));
    std::fs::write(&probe, b"").map_err(|e| format!("{} is not writable: {e}", dir.display()))?;
    let _ = std::fs::remove_file(&probe);
    Ok(dir.to_path_buf())
}

/// Read the facts from this machine; `data` is the `--data` flag.
pub fn gather(data_flag: Option<&Path>, keys: &Keys) -> Facts {
    let data_root = dataroot::resolve(data_flag);
    let marked = data_root.as_ref().is_ok_and(|p| p.join(data::MARKER).is_file());
    let state = dataroot::state_dir().and_then(|d| writable(&d));
    Facts {
        version: crate::VERSION.to_string(),
        exe: std::env::current_exe().ok(),
        data_root,
        marked,
        state,
        claude: claude_version(),
        mistral: !keys.mistral().is_empty(),
        openalex: !keys.get("openalex").is_empty(),
        crossref: !keys.get("crossref").is_empty(),
        word: word_pane(),
    }
}

/// The report text: `ok|warn|fail  name: detail`, with `  -> fix` under a non-ok line.
pub fn render(checks: &[Check]) -> String {
    let mut s = String::new();
    for c in checks {
        let tag = match c.level {
            Level::Ok => "ok  ",
            Level::Warn => "warn",
            Level::Fail => "fail",
        };
        s.push_str(&format!("{tag}  {}: {}\n", c.name, c.detail));
        if let Some(fix) = &c.fix {
            s.push_str(&format!("      fix: {fix}\n"));
        }
    }
    s
}

/// Print the report; the exit code is 1 when a check failed, else 0.
pub fn run(data_flag: Option<&Path>, keys: &Keys, out: &mut dyn std::io::Write) -> u8 {
    let cs = checks(&gather(data_flag, keys));
    let _ = out.write_all(render(&cs).as_bytes());
    u8::from(cs.iter().any(|c| c.level == Level::Fail))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts {
            version: "1.0".into(),
            exe: None,
            data_root: Ok(PathBuf::from("/d")),
            marked: true,
            state: Ok(PathBuf::from("/s")),
            claude: Some("2.0".into()),
            mistral: true,
            openalex: true,
            crossref: true,
            word: None,
        }
    }

    fn pane(certificate: bool, ends_soon: bool, registered: bool, running: bool) -> Status {
        Status {
            certificate,
            expires: Some(chrono::DateTime::UNIX_EPOCH),
            ends_soon,
            registered,
            sign_in: true,
            running,
            present: true,
            notes: vec![],
        }
    }

    /// The lines about the Word pane, which come after the others.
    fn word_lines(word: Option<Result<Status, String>>) -> Vec<Check> {
        let all = checks(&Facts { word, ..facts() });
        assert_eq!(all[..7], checks(&facts()));
        all[7..].to_vec()
    }

    // scenario: word-citations/Doctor reports the Word pane
    #[test]
    fn the_word_pane_is_checked_part_by_part_only_when_it_is_there() {
        assert_eq!(word_lines(None), []);
        let names = ["Word certificate", "Word add-in", "Word service"];
        let on = word_lines(Some(Ok(pane(true, false, true, true))));
        assert_eq!(on.iter().map(|c| c.name).collect::<Vec<_>>(), names);
        assert!(on.iter().all(|c| c.level == Level::Ok && c.fix.is_none()));
        for (broken, pane) in
            [pane(false, false, true, true), pane(true, false, false, true), pane(true, false, true, false)]
                .into_iter()
                .enumerate()
        {
            let found = word_lines(Some(Ok(pane)));
            for (i, c) in found.iter().enumerate() {
                let expected = if i == broken { (Level::Warn, Some("merlit word enable")) } else { (Level::Ok, None) };
                assert_eq!((c.name, (c.level, c.fix.as_deref())), (names[i], expected));
            }
        }
    }

    // scenario: word-citations/Expiring certificate is renewed
    #[test]
    fn a_certificate_close_to_its_end_is_said_with_its_date() {
        let c = &word_lines(Some(Ok(pane(false, true, true, true))))[0];
        assert!(c.level == Level::Warn && c.detail.contains("1970-01-01") && c.detail.contains("renews"), "{c:?}");
    }

    #[test]
    fn what_is_left_of_a_word_pane_that_is_off_is_only_its_note() {
        let mut left = Status { sign_in: false, ..pane(false, false, false, false) };
        assert_eq!(word_lines(Some(Ok(left.clone()))), []);
        left.notes = vec!["a certificate is still trusted".into()];
        let found = word_lines(Some(Ok(left)));
        assert_eq!((found.len(), found[0].fix.as_deref()), (1, Some("merlit word disable")));
        assert_eq!(word_lines(Some(Err("no".into())))[0].level, Level::Warn);
    }

    #[test]
    fn all_good_is_all_ok() {
        assert!(checks(&facts()).iter().all(|c| c.level == Level::Ok && c.fix.is_none()));
    }

    // scenario: installation/Missing Data root fails
    // scenario: installation/Missing key only warns
    #[test]
    fn missing_keys_warn_and_missing_root_fails() {
        let mut f = facts();
        f.mistral = false;
        f.data_root = Err("no Data root".into());
        let cs = checks(&f);
        assert_eq!(cs.iter().filter(|c| c.level == Level::Fail).count(), 1);
        let m = cs.iter().find(|c| c.name == "Mistral key").unwrap();
        assert_eq!(m.level, Level::Warn);
        assert!(m.fix.as_deref().unwrap().contains("keyring set mistral api_key"));
        assert!(cs.iter().filter(|c| c.level != Level::Ok).all(|c| c.fix.is_some()));
    }
}
