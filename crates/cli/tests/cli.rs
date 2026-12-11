//! The `literarthur` binary end to end: settings, issue file, install-hooks.
//! `CARGO_BIN_EXE_literarthur` is the binary cargo built for this test run.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_literarthur"))
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("literarthur-cli-it-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).replace("\r\n", "\n")
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dest = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &dest);
        } else {
            std::fs::copy(e.path(), dest).unwrap();
        }
    }
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap().to_path_buf()
}

fn ok(o: &Output) -> String {
    assert!(o.status.success(), "stderr: {}", text(&o.stderr));
    text(&o.stdout)
}

/// The "Machine settings:" block of `literarthur settings`: its path, then one line per key.
fn machine_block(out: &str) -> Vec<String> {
    let at = out.lines().position(|l| l.starts_with("Machine settings: ")).expect("a Machine settings line");
    out.lines().skip(at).map(String::from).collect()
}

// `literarthur settings`: the User config path, the Data root, the state dirs, then the machine settings path and every key.
#[test]
fn settings_prints_the_paths_and_every_key() {
    let root = tmp("settings");
    let (cfg, state) = (tmp("settings-cfg"), tmp("settings-state"));
    let run = |machine: &str| bin().arg("--data").arg(&root).args(["settings", "--machine", machine]).env("LITERARTHUR_CONFIG_DIR", &cfg).env("LITERARTHUR_STATE_DIR", &state).output().unwrap();
    let out = ok(&run("pc"));
    let want_path = root.join("env").join("PC").join("settings.toml");
    assert!(out.contains(&format!("User config: {}\n", cfg.join("config.toml").display())), "{out}");
    assert!(out.contains(&format!("Data root: {}\n", root.display())), "{out}");
    assert!(out.contains(&format!("State dir: {}\n", state.display())), "{out}");
    assert_eq!(machine_block(&out), [format!("Machine settings: {}", want_path.display())]);

    std::fs::create_dir_all(want_path.parent().unwrap()).unwrap();
    let (key, warning) = literarthur_cli::settings::RETIRED_KEY;
    std::fs::write(&want_path, format!("{key} = 'D:/Store/LiterArthur'\ndefault_ocr_cap = 0\n")).unwrap();
    let block = machine_block(&ok(&run("PC")));
    assert_eq!(block[1..], [format!("  {key} = \"D:/Store/LiterArthur\""), "  default_ocr_cap = 0".to_string(), format!("warning: {warning}")]);
    for d in [&root, &cfg, &state] {
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn settings_with_a_broken_file_fails_with_its_path() {
    let root = tmp("settings-bad");
    let dir = root.join("env").join("PC");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("settings.toml"), "theme = [").unwrap();
    let out = bin().arg("--data").arg(&root).args(["settings", "--machine", "PC"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("cannot read"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_data_root_comes_from_the_flag_else_the_env_var_else_the_user_config() {
    let (cfg, state) = (tmp("order-cfg"), tmp("order-state"));
    let (from_config, from_env, from_flag) = (tmp("order-config-root"), tmp("order-env-root"), tmp("order-flag-root"));
    let cmd = |env_root: Option<&Path>, flag: Option<&Path>, args: &[&str]| {
        let mut c = bin();
        c.env("LITERARTHUR_CONFIG_DIR", &cfg).env("LITERARTHUR_STATE_DIR", &state).env_remove("LITERARTHUR_DATA");
        if let Some(r) = env_root {
            c.env("LITERARTHUR_DATA", r);
        }
        if let Some(f) = flag {
            c.arg("--data").arg(f);
        }
        c.args(args).output().unwrap()
    };
    let shown = |o: &Output| text(&o.stdout).lines().find(|l| l.starts_with("Data root: ")).unwrap_or_default().to_string();
    // nothing names a Data root: the error names the three ways
    let out = cmd(None, None, &["settings"]);
    assert_eq!(out.status.code(), Some(1));
    let err = text(&out.stderr);
    assert!(err.contains("--data") && err.contains("LITERARTHUR_DATA") && err.contains("settings set-data"), "{err}");
    // set-data writes the User config, and nothing needs a Data root for it
    let out = cmd(None, None, &["settings", "set-data", &from_config.to_string_lossy()]);
    assert!(ok(&out).contains("data_root"));
    assert!(std::fs::read_to_string(cfg.join("config.toml")).unwrap().contains("data_root"));
    assert_eq!(shown(&cmd(None, None, &["settings"])), format!("Data root: {}", from_config.display()));
    assert_eq!(shown(&cmd(Some(&from_env), None, &["settings"])), format!("Data root: {}", from_env.display()));
    assert_eq!(shown(&cmd(Some(&from_env), Some(&from_flag), &["settings"])), format!("Data root: {}", from_flag.display()));
    for d in [&cfg, &state, &from_config, &from_env, &from_flag] {
        let _ = std::fs::remove_dir_all(d);
    }
}

// test_file_issue_writes_open_issue, with its check.issue_errors part: `literarthur check` accepts the file.
#[test]
fn issue_file_writes_an_issue_the_base_check_accepts() {
    let repo = repo_root();
    let work = tmp("issue-check");
    copy_dir(&repo.join("tests").join("fixture"), &work);
    let out = bin()
        .arg("--root")
        .arg(&work)
        .args(["issue", "file", "--paper", "2099_Testauthor_synthetic_paper", "--task", "t1"])
        .args(["--title", "Wrong value, p. 3!", "--body", "G is 2.8, not 28.", "--today", "2026-01-02"])
        .output()
        .unwrap();
    let printed = ok(&out);
    let file = work.join("issues").join("2026-01-02_wrong-value-p-3.md");
    assert_eq!(printed.trim_end(), file.display().to_string());
    assert_eq!(
        std::fs::read(&file).unwrap(),
        b"---\nstatus: open\npaper: 2099_Testauthor_synthetic_paper\ntask: t1\n---\n# Wrong value, p. 3!\n\nG is 2.8, not 28.\n"
    );
    let check = bin().arg("--root").arg(&work).arg("check").output().unwrap();
    assert!(check.status.success(), "{}{}", text(&check.stdout), text(&check.stderr));
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn issue_file_takes_a_title_and_body_that_start_with_a_hyphen() {
    let work = tmp("issue-hyphen");
    copy_dir(&repo_root().join("tests").join("fixture"), &work);
    let out = bin()
        .arg("--root")
        .arg(&work)
        .args(["issue", "file", "--paper", "2099_Testauthor_synthetic_paper"])
        .args(["--title", "-5 eV shift", "--body", "- item one
- item two", "--today", "2026-01-02"])
        .output()
        .unwrap();
    let printed = ok(&out);
    let body = std::fs::read_to_string(printed.trim_end()).unwrap();
    assert!(body.ends_with("# -5 eV shift

- item one
- item two
"), "{body}");
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn issue_file_reads_the_body_from_stdin_and_refuses_bad_input() {
    let root = tmp("issue-stdin");
    let mut child = bin()
        .arg("--root")
        .arg(&root)
        .args(["issue", "file", "--paper", "p", "--title", "From stdin", "--body-file", "-", "--severity", "warning"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"  Line one.\n\nLine \"two\".  \n").unwrap();
    let out = child.wait_with_output().unwrap();
    let path = PathBuf::from(ok(&out).trim_end());
    let body = std::fs::read_to_string(&path).unwrap();
    assert!(body.starts_with("---\nstatus: open\npaper: p\nseverity: warning\n---\n# From stdin\n\nLine one.\n\nLine \"two\".\n"));

    let bad = bin().arg("--root").arg(&root).args(["issue", "file", "--paper", "a, b", "--title", "t", "--body", "b"]).output().unwrap();
    assert_eq!(bad.status.code(), Some(1));
    assert!(text(&bad.stderr).contains("single plain value"));
    let none = bin().arg("--root").arg(&root).args(["issue", "file", "--paper", "p", "--title", "t"]).output().unwrap();
    assert_eq!(none.status.code(), Some(1));
    let _ = std::fs::remove_dir_all(&root);
}

fn git(repo: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("LITERARTHUR_BIN", env!("CARGO_BIN_EXE_literarthur"))
        .output()
        .unwrap()
}

// test_hook_blocks_a_commit_that_breaks_the_base (of the former tests/test_flatten.py): the installed hook runs
// `literarthur check` (found through LITERARTHUR_BIN, see `git`) in a copy of the fixture; a bad tag blocks
// the commit, --no-verify passes.
#[test]
fn installed_hook_blocks_a_commit_that_breaks_the_base() {
    let repo = repo_root();
    let work = tmp("hook-commit");
    copy_dir(&repo.join("tests").join("fixture"), &work);
    for e in std::fs::read_dir(work.join("papers")).unwrap() {
        let assets = e.unwrap().path().join("assets");
        for name in ["ocr.json", "ocr.si.json"] {
            let _ = std::fs::remove_file(assets.join(name));
        }
    }
    assert!(git(&work, &["init", "-q"]).status.success());
    ok(&bin().arg("--root").arg(&work).arg("install-hooks").output().unwrap());
    git(&work, &["add", "-A"]);
    let first = git(&work, &["commit", "-q", "-m", "ok"]);
    assert!(first.status.success(), "{}{}", text(&first.stdout), text(&first.stderr));

    let card = work.join("papers/2099_Testauthor_synthetic_paper/card.md");
    let card_text = std::fs::read_to_string(&card).unwrap().replace("[flash, radiolysis, review]", "[notatag]");
    std::fs::write(&card, card_text).unwrap();
    git(&work, &["add", "-A"]);
    let bad = git(&work, &["commit", "-q", "-m", "bad"]);
    assert!(!bad.status.success());
    assert!(text(&bad.stdout).contains("notatag") || text(&bad.stderr).contains("notatag"));
    assert!(git(&work, &["commit", "-q", "--no-verify", "-m", "forced"]).status.success());
    let _ = std::fs::remove_dir_all(&work);
}

/// The directory on PATH that holds the program `name` (`name.exe` on Windows).
fn dir_on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).find(|d| d.join(name).is_file() || d.join(format!("{name}.exe")).is_file())
}

// The installed hook with no `literarthur` command to run (no LITERARTHUR_BIN, none on PATH, no cargo build
// in the work tree) blocks the commit and says how to install the command.
#[test]
fn installed_hook_without_the_command_blocks_and_says_how_to_install_it() {
    let work = tmp("hook-missing");
    assert!(git(&work, &["init", "-q"]).status.success());
    ok(&bin().arg("--root").arg(&work).arg("install-hooks").output().unwrap());
    std::fs::write(work.join("a.txt"), "a\n").unwrap();
    assert!(git(&work, &["add", "-A"]).status.success());
    // PATH keeps only the folders of git and sh, so the hook finds git but no literarthur command
    let dirs: Vec<PathBuf> = ["git", "sh"].into_iter().filter_map(dir_on_path).collect();
    let has_command = |d: &PathBuf| d.join("literarthur").is_file() || d.join("literarthur.exe").is_file();
    if dirs.is_empty() || dirs.iter().any(has_command) {
        let _ = std::fs::remove_dir_all(&work);
        return; // cannot hide the command on this machine
    }
    let out = Command::new("git")
        .arg("-C")
        .arg(&work)
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "commit", "-q", "-m", "x"])
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("LITERARTHUR_BIN")
        .env("PATH", std::env::join_paths(&dirs).unwrap())
        .output()
        .unwrap();
    assert!(!out.status.success(), "{}", text(&out.stdout));
    let err = text(&out.stderr);
    assert!(err.contains(literarthur_cli::hooks::MISSING), "{err}");
    assert!(err.contains("dashboard/install.ps1") && err.contains("LITERARTHUR_BIN"), "{err}");
    assert!(err.contains("`cargo install --path crates/cli`"), "{err}");
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn install_hooks_refuses_a_foreign_hook_unless_forced() {
    let work = tmp("hook-foreign");
    assert!(git(&work, &["init", "-q"]).status.success());
    let hook = work.join(".git").join("hooks").join("pre-commit");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, "#!/bin/sh\necho mine\n").unwrap();
    let out = bin().arg("--root").arg(&work).arg("install-hooks").output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("--force"));
    assert!(std::fs::read_to_string(&hook).unwrap().contains("echo mine"));
    ok(&bin().arg("--root").arg(&work).args(["install-hooks", "--force"]).output().unwrap());
    assert!(std::fs::read_to_string(&hook).unwrap().contains("LiterArthur pre-commit hook"));
    let _ = std::fs::remove_dir_all(&work);
}
