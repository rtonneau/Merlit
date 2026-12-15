//! `merlit doctor`: one line per check of this machine's setup, `ok`, `warn` or `fail`, and for
//! every line that is not `ok` the command or link that fixes it. The checks are a pure function
//! ([`checks`]) over the facts [`gather`] reads (version, Data root, state dir, `claude`, keys), so
//! they are tested without the real keyring. Only a failure blocks use (no Data root); a missing
//! key or CLI is a warning. No line holds a key value.

use std::path::{Path, PathBuf};

use crate::apikeys::{Keys, KEYS};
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
        (Ok(p), false) => line(
            Level::Fail,
            "Data root",
            format!("{} has no {}", p.display(), data::MARKER),
            Some("merlit data init <path>, then merlit settings set-data <path>"),
        ),
        (Err(e), _) => line(Level::Fail, "Data root", e.clone(), Some("merlit data init <path>, then merlit settings set-data <path>")),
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
    v.push(key(f.crossref, "Crossref token", cr.label, cr.env, "merlit apikeys set crossref, or set CROSSREF_PLUS_TOKEN"));
    v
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
        }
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
