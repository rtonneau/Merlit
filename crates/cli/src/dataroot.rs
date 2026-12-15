//! Where the base is (the Data root), where the machine keeps its own state (the state dir), and
//! the User config that names the Data root (ADR 0016).
//!
//! The Data root comes from `--data <path>`, else the environment variable `MERLIT_DATA`,
//! else `data_root` in the User config, `<config dir>/config.toml`. The config dir is
//! `MERLIT_CONFIG_DIR`, else `%APPDATA%\merlit`, else the XDG config dir. Nothing walks
//! up from the working directory: a tool with none of the three stops with an error that names
//! them.
//!
//! Per-machine state (the Vector cache, the Crossref cache, the digiplot Working projects, Ingest
//! run status, the Selection, the Upload record, batch scratch, the Dashboard's logs) is not data:
//! it lives under the state dir, `MERLIT_STATE_DIR`, else `%LOCALAPPDATA%\merlit`, else
//! the XDG state dir. [`state_path`] is the one function that names a state path; it keeps one
//! sub-folder per Data root, so a test or a fixture base never shares state with the real one.

use std::path::{Path, PathBuf};

pub const DATA_ENV: &str = "MERLIT_DATA";
pub const CONFIG_DIR_ENV: &str = "MERLIT_CONFIG_DIR";
pub const STATE_DIR_ENV: &str = "MERLIT_STATE_DIR";
/// Set for the agents and `done` commands of a Batch: the Data root its Staging copy was made from.
pub const SOURCE_DATA_ENV: &str = "MERLIT_SOURCE_DATA";
pub const CONFIG_FILE: &str = "config.toml";
const APP_DIR: &str = "merlit";

/// The error of a tool that finds no Data root.
pub fn missing_hint() -> String {
    format!(
        "no Data root: give --data <path>, set {DATA_ENV}, or run `merlit settings set-data <path>` \
         (it writes data_root in the User config)"
    )
}

fn var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// `<dir>/merlit` of the first set variable of `names`, else `$HOME/<fallback>/merlit`.
fn base_dir(names: &[&str], fallback: &str) -> Result<PathBuf, String> {
    let dir = names
        .iter()
        .find_map(|n| var(n))
        .or_else(|| {
            var("HOME")
                .or_else(|| var("USERPROFILE"))
                .map(|h| h.join(fallback))
        })
        .ok_or_else(|| {
            format!(
                "cannot place the {APP_DIR} folder: none of {} nor HOME is set",
                names.join(", ")
            )
        })?;
    Ok(dir.join(APP_DIR))
}

/// The folder of the User config.
pub fn config_dir() -> Result<PathBuf, String> {
    match var(CONFIG_DIR_ENV) {
        Some(d) => Ok(d),
        None => base_dir(&["APPDATA", "XDG_CONFIG_HOME"], ".config"),
    }
}

pub fn config_path() -> Result<PathBuf, String> {
    Ok(config_dir()?.join(CONFIG_FILE))
}

/// `data_root` of the User config; None when the file or the key is missing or blank.
pub fn config_data_root() -> Result<Option<PathBuf>, String> {
    let p = config_path()?;
    let text = match std::fs::read_to_string(&p) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read {}: {e}", p.display())),
    };
    let table: toml::Table = text
        .parse()
        .map_err(|e| format!("cannot read {}: {e}", p.display()))?;
    Ok(table
        .get("data_root")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from))
}

/// The Data root, as an absolute path: `flag` (`--data`), else `MERLIT_DATA`, else the User config.
pub fn resolve(flag: Option<&Path>) -> Result<PathBuf, String> {
    let found = match flag.filter(|p| !p.as_os_str().is_empty()) {
        Some(p) => p.to_path_buf(),
        None => match var(DATA_ENV) {
            Some(p) => p,
            None => config_data_root()?.ok_or_else(missing_hint)?,
        },
    };
    // absolute, so a child started in another working directory finds the same root
    std::path::absolute(&found)
        .map_err(|e| format!("cannot make {} absolute: {e}", found.display()))
}

/// Write `data_root` to the User config (other keys are kept); the absolute path written.
pub fn set_data_root(path: &Path) -> Result<PathBuf, String> {
    let abs = std::path::absolute(path)
        .map_err(|e| format!("cannot make {} absolute: {e}", path.display()))?;
    let abs = abs.components().collect::<PathBuf>();
    let p = config_path()?;
    let mut table = match std::fs::read_to_string(&p) {
        Ok(t) => t
            .parse::<toml::Table>()
            .map_err(|e| format!("cannot read {}: {e}", p.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => toml::Table::new(),
        Err(e) => return Err(format!("cannot read {}: {e}", p.display())),
    };
    table.insert(
        "data_root".into(),
        toml::Value::String(abs.to_string_lossy().into_owned()),
    );
    let dir = p.parent().expect("config path has a parent");
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let tmp = dir.join(format!(".{CONFIG_FILE}.tmp"));
    std::fs::write(&tmp, toml::to_string(&table).map_err(|e| e.to_string())?)
        .map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &p).map_err(|e| format!("cannot write {}: {e}", p.display()))?;
    Ok(abs)
}

/// The machine's state dir (all Data roots), absolute.
pub fn state_dir() -> Result<PathBuf, String> {
    let dir = match var(STATE_DIR_ENV) {
        Some(d) => d,
        None => base_dir(&["LOCALAPPDATA", "XDG_STATE_HOME"], ".local/state")?,
    };
    // absolute, so a child started in another working directory finds the same state
    std::path::absolute(&dir).map_err(|e| format!("cannot make {} absolute: {e}", dir.display()))
}

/// Give a child process (which may change directory) this process's absolute Data root variable
/// and state dir, so a relative `MERLIT_STATE_DIR` means the same folder to it.
pub fn pin_data_and_state(cmd: &mut std::process::Command, root: &Path) {
    cmd.env(
        DATA_ENV,
        std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf()),
    );
    if let Ok(state) = state_dir() {
        cmd.env(STATE_DIR_ENV, state);
    }
}

/// The Data root a Batch's Staging copy was made from (`MERLIT_SOURCE_DATA`), where the PDFs
/// and `ocr.json` files the copy leaves out are read; None outside a Batch.
pub fn source_data() -> Option<PathBuf> {
    var(SOURCE_DATA_ENV)
}

/// `root` as the same folder is always named: absolute, symlinks and a `\\?\` prefix resolved when
/// it exists (the Dashboard canonicalises its root, the command does not).
fn canonical(root: &Path) -> PathBuf {
    let p = std::fs::canonicalize(root)
        .ok()
        .map(|c| {
            let s = c.to_string_lossy().into_owned();
            match s.strip_prefix(r"\\?\") {
                Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
                _ => c,
            }
        })
        .unwrap_or_else(|| std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf()));
    p.components().collect()
}

/// The state folder of one Data root: `<state dir>/<name>-<hash of its path>`.
pub fn state_root(root: &Path) -> Result<PathBuf, String> {
    use sha2::{Digest, Sha256};
    let path = canonical(root);
    let text = path.to_string_lossy();
    let text = if cfg!(windows) {
        text.to_lowercase()
    } else {
        text.into_owned()
    };
    let hash: String = Sha256::digest(text.as_bytes())
        .iter()
        .take(4)
        .map(|b| format!("{b:02x}"))
        .collect();
    let name: String = path
        .file_name()
        .map(|n| {
            n.to_string_lossy()
                .chars()
                .map(|c| {
                    if c.is_alphanumeric() || c == '-' || c == '_' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect()
        })
        .unwrap_or_else(|| "root".into());
    Ok(state_dir()?.join(format!("{name}-{hash}")))
}

/// The one function for a per-machine state path: `rel` (`/`-separated) under the state folder of
/// the Data root `root`. Nothing is created.
pub fn state_path(root: &Path, rel: &str) -> PathBuf {
    // shortcut: with no state dir (no HOME, no variable) the state falls back to the temp dir,
    // since a caller that cannot return an error needs a place; upgrade when a caller can report it.
    let base =
        state_root(root).unwrap_or_else(|_| std::env::temp_dir().join(APP_DIR).join("state"));
    rel.split('/').fold(base, |p, part| p.join(part))
}

#[cfg(test)]
mod tests {
    use super::*;

    // `.cargo/config.toml` points the state dir of every cargo-run test at the scratch folder; the
    // config dir is set here, the only test that reads it.
    // scenario: data-root/Setting the folder keeps other settings
    // scenario: data-root/Each Data root has its own state
    // scenario: data-root/Same Data root gives the same path
    #[test]
    fn data_root_resolution_order_and_state_paths() {
        let tmp = std::env::temp_dir().join(format!("merlit-dataroot-{}", std::process::id()));
        let cfg = tmp.join("cfg");
        std::env::set_var(CONFIG_DIR_ENV, &cfg);
        std::env::remove_var(DATA_ENV);

        let err = resolve(None).unwrap_err();
        assert!(
            err.contains("--data") && err.contains(DATA_ENV) && err.contains("settings set-data"),
            "{err}"
        );

        // config, then env, then flag
        let written = set_data_root(&tmp.join("from-config")).unwrap();
        assert!(cfg.join(CONFIG_FILE).is_file());
        assert_eq!(resolve(None).unwrap(), written);
        std::env::set_var(DATA_ENV, tmp.join("from-env"));
        assert_eq!(resolve(None).unwrap(), tmp.join("from-env"));
        assert_eq!(
            resolve(Some(&tmp.join("from-flag"))).unwrap(),
            tmp.join("from-flag")
        );
        // a relative --data (or variable) becomes absolute, for children that change directory
        assert!(resolve(Some(Path::new("rel/root"))).unwrap().is_absolute());
        assert!(resolve(Some(Path::new("rel/root")))
            .unwrap()
            .ends_with("rel/root"));
        std::env::remove_var(DATA_ENV);

        // set-data keeps the other keys
        std::fs::write(cfg.join(CONFIG_FILE), "other = 1\ndata_root = 'x'\n").unwrap();
        set_data_root(&tmp.join("b")).unwrap();
        let text = std::fs::read_to_string(cfg.join(CONFIG_FILE)).unwrap();
        assert!(
            text.contains("other = 1") && text.contains("data_root"),
            "{text}"
        );
        let _ = std::fs::remove_dir_all(&tmp);

        // one state folder per Data root, under the state dir
        let state = state_dir().unwrap();
        let (a, b) = (
            state_path(&tmp.join("a"), "cache/x"),
            state_path(&tmp.join("b"), "cache/x"),
        );
        assert!(
            a.starts_with(&state) && b.starts_with(&state) && a != b && a.ends_with("cache/x"),
            "{a:?} {b:?}"
        );
        assert_eq!(a, state_path(&tmp.join("a"), "cache/x"));
    }
}
