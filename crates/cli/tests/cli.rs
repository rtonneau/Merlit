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

// CLI part of the settings: the former `python tools/base/settings.py` printed the path and every key.
#[test]
fn settings_prints_the_path_and_every_key() {
    let root = tmp("settings");
    let out = bin().arg("--root").arg(&root).args(["settings", "--machine", "pc"]).output().unwrap();
    let want_path = root.join("env").join("PC").join("settings.toml");
    assert_eq!(ok(&out), format!("{}\n", want_path.display()));

    std::fs::create_dir_all(want_path.parent().unwrap()).unwrap();
    std::fs::write(&want_path, "pdf_store = 'D:/Store/LiterArthur'\ndefault_ocr_cap = 0\n").unwrap();
    let out = bin().arg("--root").arg(&root).args(["settings", "--machine", "PC"]).output().unwrap();
    let lines: Vec<String> = ok(&out).lines().map(String::from).collect();
    assert_eq!(lines[1..], ["  pdf_store = \"D:/Store/LiterArthur\"", "  default_ocr_cap = 0"]);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn settings_with_a_broken_file_fails_with_its_path() {
    let root = tmp("settings-bad");
    let dir = root.join("env").join("PC");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("settings.toml"), "pdf_store = [").unwrap();
    let out = bin().arg("--root").arg(&root).args(["settings", "--machine", "PC"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("cannot read"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_root_is_found_from_the_working_directory() {
    let root = tmp("find-root");
    std::fs::create_dir_all(root.join("papers")).unwrap();
    std::fs::write(root.join("tags.toml"), "[tags]\n").unwrap();
    std::fs::create_dir_all(root.join("papers").join("x")).unwrap();
    let out = bin().current_dir(root.join("papers").join("x")).args(["settings", "--machine", "PC"]).output().unwrap();
    assert!(ok(&out).starts_with(&root.canonicalize().unwrap().display().to_string().replace(r"\\?\", "")), "{out:?}");
    let lost = tmp("lost");
    let out = bin().current_dir(&lost).args(["settings"]).output().unwrap();
    // A temp dir outside any repository: a clear error naming --root.
    if out.status.code() == Some(1) {
        assert!(text(&out.stderr).contains("--root"));
    }
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&lost);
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
