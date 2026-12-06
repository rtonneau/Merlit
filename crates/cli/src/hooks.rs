//! Install the git pre-commit hook that runs the base consistency check
//! (`literarthur install-hooks`).
//!
//! The hook runs `literarthur check` from the top of the work tree and blocks the commit when the
//! check fails (bypass once with `git commit --no-verify`). It finds the command as the former
//! tools/base/tasks.py did (`literarthur_bin`): `$LITERARTHUR_BIN`, else `literarthur` on `PATH`, else this
//! checkout's cargo build (`target/release`, then `target/debug`); without one it says how to
//! install it and blocks the commit. The check reads only the repository, never the PDF store, so
//! the hook works without the store.
//!
//! Re-running is safe: a hook this command wrote (any version, including the ones that ran
//! `tools/base/check.py`) or the former `tools/base/install-hooks.py` wrote is replaced. A
//! pre-commit hook written by anything else is left alone unless `force`.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Marks a hook as ours; the prefix is shared with the hooks the Python script wrote.
pub const MARKER_PREFIX: &str = "# LiterArthur pre-commit hook (installed by";
pub const MARKER: &str = "# LiterArthur pre-commit hook (installed by `literarthur install-hooks`)";

/// What the hook prints when it finds no `literarthur` command (then it exits 1).
pub const MISSING: &str = "pre-commit: the literarthur command is not installed; cannot run the base check (literarthur check).";
/// How to install it, printed after [`MISSING`].
pub const INSTALL: &str = "Install it with dashboard/install.ps1 (it runs `cargo install --path crates/cli`), or set LITERARTHUR_BIN to the binary.";

/// What the hook prints when the command it found has no `check` (a build older than the hook).
pub const STALE: &str = "pre-commit: this literarthur command has no `check` (an older build):";

pub fn hook_text() -> String {
    let install = INSTALL.replace('`', "\\`");
    let stale = STALE.replace('`', "\\`");
    format!(
        "#!/bin/sh\n{MARKER}\n\
# Runs the base consistency check (`literarthur check`); `git commit --no-verify` skips it once.\n\
cd \"$(git rev-parse --show-toplevel)\" || exit 1\n\
run_check() {{\n\
\x20 if ! \"$1\" check --help >/dev/null 2>&1; then\n\
\x20   echo \"{stale} $1\" >&2\n\
\x20   echo \"{install}\" >&2\n\
\x20   exit 1\n\
\x20 fi\n\
\x20 exec \"$1\" --root . check\n\
}}\n\
if [ -n \"$LITERARTHUR_BIN\" ]; then\n\
\x20 run_check \"$LITERARTHUR_BIN\"\n\
fi\n\
if command -v literarthur >/dev/null 2>&1; then\n\
\x20 run_check literarthur\n\
fi\n\
for bin in target/release/literarthur target/debug/literarthur; do\n\
\x20 for exe in \"$bin\" \"$bin.exe\"; do\n\
\x20   if [ -f \"$exe\" ]; then\n\
\x20     run_check \"./$exe\"\n\
\x20   fi\n\
\x20 done\n\
done\n\
echo \"{MISSING}\" >&2\n\
echo \"{install}\" >&2\n\
exit 1\n"
    )
}

fn hooks_dir(root: &Path) -> Result<PathBuf, String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--git-path", "hooks"])
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if !out.status.success() {
        return Err(format!("{} is not inside a git work tree", root.display()));
    }
    Ok(root.join(String::from_utf8_lossy(&out.stdout).trim()))
}

/// Write the hook and return its path; Err on a foreign hook without `force`.
pub fn install(root: &Path, force: bool) -> Result<PathBuf, String> {
    let root = std::fs::canonicalize(root).map_err(|e| format!("cannot open {}: {e}", root.display()))?;
    // canonicalize gives a verbatim `\\?\` path on Windows: print the plain form, as install-hooks.py did.
    let root = match root.to_str().and_then(|r| r.strip_prefix(r"\\?\")) {
        Some(plain) if !plain.starts_with("UNC\\") => PathBuf::from(plain),
        _ => root,
    };
    let path = hooks_dir(&root)?.join("pre-commit");
    if path.exists() && !force {
        let old = std::fs::read(&path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        if !old.contains(MARKER_PREFIX) {
            return Err(format!(
                "{} exists and was not written by this command; use --force to replace it",
                path.display()
            ));
        }
    }
    let dir = path.parent().expect("hook path has a parent");
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    std::fs::write(&path, hook_text()).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perm = std::fs::metadata(&path).map_err(|e| e.to_string())?.permissions();
        perm.set_mode(perm.mode() | 0o111);
        std::fs::set_permissions(&path, perm).map_err(|e| e.to_string())?;
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git_repo(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("literarthur-cli-hooks-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let ok = Command::new("git").arg("-C").arg(&d).args(["init", "-q"]).status().unwrap().success();
        assert!(ok, "git init");
        d
    }

    // test_install_hook_writes_marked_executable_hook
    #[test]
    fn install_hook_writes_marked_executable_hook() {
        let root = git_repo("write");
        let path = install(&root, false).unwrap();
        assert_eq!(path.file_name().unwrap(), "pre-commit");
        assert_eq!(path.parent().unwrap().file_name().unwrap(), "hooks");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(MARKER) && text.contains("--root . check"), "{text}");
        assert!(!text.contains("tools/base/check.py") && !text.contains("python"), "{text}");
        assert!(text.contains(MISSING) && text.contains("dashboard/install.ps1") && text.contains("LITERARTHUR_BIN"));
        assert!(text.contains(r"has no \`check\` (an older build)") && text.contains("check --help"), "{text}");
        assert!(!text.contains('\r'));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_ne!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o111, 0);
        }
        assert_eq!(install(&root, false).unwrap(), path); // re-running replaces our own hook
        let _ = std::fs::remove_dir_all(&root);
    }

    // test_install_hook_refuses_a_foreign_hook_without_force
    #[test]
    fn install_hook_refuses_a_foreign_hook_without_force() {
        let root = git_repo("foreign");
        let foreign = root.join(".git").join("hooks").join("pre-commit");
        std::fs::create_dir_all(foreign.parent().unwrap()).unwrap();
        std::fs::write(&foreign, "#!/bin/sh\necho mine\n").unwrap();
        assert!(install(&root, false).is_err());
        assert!(std::fs::read_to_string(&foreign).unwrap().contains("echo mine"));
        install(&root, true).unwrap();
        assert!(std::fs::read_to_string(&foreign).unwrap().contains(MARKER));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_hook_written_by_the_python_script_is_replaced_without_force() {
        let root = git_repo("legacy");
        let old = root.join(".git").join("hooks").join("pre-commit");
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::write(&old, "#!/bin/sh\n# LiterArthur pre-commit hook (installed by tools/base/install-hooks.py)\n").unwrap();
        install(&root, false).unwrap();
        assert!(std::fs::read_to_string(&old).unwrap().contains(MARKER));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_hook_of_an_earlier_version_that_ran_check_py_is_replaced_without_force() {
        let root = git_repo("earlier");
        let old = root.join(".git").join("hooks").join("pre-commit");
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        let earlier = format!("#!/bin/sh\n{MARKER}\ncd \"$(git rev-parse --show-toplevel)\" || exit 1\nexec python tools/base/check.py\n");
        std::fs::write(&old, earlier).unwrap();
        install(&root, false).unwrap();
        let text = std::fs::read_to_string(&old).unwrap();
        assert!(text.contains("--root . check") && !text.contains("tools/base/check.py"), "{text}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn outside_a_work_tree_is_an_error() {
        let d = std::env::temp_dir().join(format!("literarthur-cli-hooks-nogit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        // A temp dir inside some enclosing repository would be a work tree; only assert when it is not.
        let inside = Command::new("git").arg("-C").arg(&d).args(["rev-parse", "--git-dir"]).output().unwrap().status.success();
        if !inside {
            assert!(install(&d, false).unwrap_err().contains("not inside a git work tree"));
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
