//! `literarthur flatten`, ported one for one from tests/test_flatten.py (the hook tests had moved to
//! cargo already, see tests/cli.rs). The library entry point stands in where the Python tests
//! patched `os.rename`: `Mover` takes the rename, so a test can lock a folder.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use literarthur_cli::flatten::{run, Error, Mover, Options};

const PAPER_A: &str = "2099_Testauthor_synthetic_paper";
const PAPER_B: &str = "2098_Otherauthor_second_paper";
const MACHINE: &str = "TESTPC";

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap().to_path_buf()
}

fn fixture() -> PathBuf {
    repo_root().join("tests").join("fixture")
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("literarthur-flatten-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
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

/// Every file under `base` as {relative posix path: bytes}, empty dirs as "dir/".
fn tree(base: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(dir: &Path, base: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            let rel = p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
            if p.is_dir() {
                out.insert(format!("{rel}/"), Vec::new());
                walk(&p, base, out);
            } else {
                out.insert(rel, std::fs::read(&p).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(base, base, &mut out);
    out
}

fn make_paper(folder: &Path, key: &str, year: &str, topic: &str) {
    let name = folder.file_name().unwrap().to_string_lossy().into_owned();
    copy_dir(&fixture().join("papers").join(PAPER_A), folder);
    std::fs::rename(folder.join(format!("{PAPER_A}.lite.md")), folder.join(format!("{name}.lite.md"))).unwrap();
    std::fs::rename(folder.join(format!("{PAPER_A}.si.lite.md")), folder.join(format!("{name}.si.lite.md"))).unwrap();
    let card = folder.join("card.md");
    let text = std::fs::read_to_string(&card)
        .unwrap()
        .replace("key: Testauthor_2099", &format!("key: {key}"))
        .replace("year: 2099", &format!("year: {year}"))
        .replace("topic: UHDR", &format!("topic: {topic}"))
        .replace("doi: 10.0000/fixture.2099.001", &format!("doi: 10.0000/fixture.{year}.002"));
    std::fs::write(card, text).unwrap();
}

/// A pre-flatten base (UHDR/ and PFAS/ topic folders) and a mirrored fake store.
fn legacy(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let work = tmp(name);
    let (base, store) = (work.join("base"), work.join("store"));
    std::fs::create_dir_all(base.join("UHDR")).unwrap();
    std::fs::create_dir_all(base.join("PFAS")).unwrap();
    std::fs::copy(fixture().join("tags.toml"), base.join("tags.toml")).unwrap();
    copy_dir(&fixture().join("papers").join(PAPER_A), &base.join("UHDR").join(PAPER_A));
    make_paper(&base.join("PFAS").join(PAPER_B), "Otherauthor_2098", "2098", "PFAS");
    std::fs::write(base.join("UHDR").join("INDEX.md"), "# UHDR index\n").unwrap();
    std::fs::write(base.join("PFAS").join("INDEX.md"), "# PFAS index\n").unwrap();
    for (topic, folder) in [("UHDR", PAPER_A), ("PFAS", PAPER_B)] {
        let nt = store.join(topic).join(folder).join("not_to_use");
        std::fs::create_dir_all(&nt).unwrap();
        std::fs::write(nt.join(format!("{folder}.pdf")), format!("%PDF-{folder}")).unwrap();
        let assets = store.join(topic).join(folder).join("assets");
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::write(assets.join("ocr.json"), "{\"pages\": []}").unwrap();
    }
    (work, base, store)
}

fn options(base: &Path, store: Option<&Path>) -> Options {
    Options {
        root: base.to_path_buf(),
        store: store.map(Path::to_path_buf),
        topics: vec!["UHDR".into(), "PFAS".into()],
        skip_repo: false,
        skip_store: false,
        dry_run: false,
        manifest: None,
        reverse: None,
    }
}

fn no_wait(rename: impl Fn(&Path, &Path) -> io::Result<()> + 'static) -> Mover {
    Mover { rename: Box::new(rename), retry_wait: Duration::ZERO }
}

/// The result and what the command printed.
fn go(o: &Options, mover: &Mover) -> (Result<(), Error>, String) {
    let mut lines = Vec::new();
    let r = run(o, MACHINE, mover, &mut |l| lines.push(l.to_string()));
    (r, lines.join("\n"))
}

fn go_real(o: &Options) -> (Result<(), Error>, String) {
    go(o, &Mover::real())
}

fn failed(r: Result<(), Error>) -> String {
    match r {
        Err(Error::Failed(m)) => m,
        other => panic!("expected a failure, got {other:?}"),
    }
}

fn manifest_moves(manifest: &Path) -> Vec<(String, String, String)> {
    let data: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(manifest).unwrap()).unwrap();
    data["moves"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["kind"].as_str().unwrap().into(), m["src"].as_str().unwrap().into(), m["dst"].as_str().unwrap().into()))
        .collect()
}

fn python() -> Option<&'static str> {
    ["python", "python3"].into_iter().find(|p| Command::new(p).arg("--version").output().is_ok_and(|o| o.status.success()))
}

fn git_in(repo: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n")
}

// test_dry_run_lists_every_move_and_changes_nothing
#[test]
fn dry_run_lists_every_move_and_changes_nothing() {
    let (work, base, store) = legacy("dry");
    let before = (tree(&base), tree(&store));
    let mut o = options(&base, Some(&store));
    o.dry_run = true;
    let (r, out) = go_real(&o);
    r.unwrap();
    assert_eq!((tree(&base), tree(&store)), before);
    for (topic, folder) in [("UHDR", PAPER_A), ("PFAS", PAPER_B)] {
        assert!(out.contains(&format!("repo  {topic}/{folder} -> papers/{folder}")), "{out}");
        assert!(out.contains(&format!("store <pdf_store>/{topic}/{folder} -> <pdf_store>/papers/{folder}")), "{out}");
    }
    assert!(out.contains("UHDR/INDEX.md") && out.contains("nothing changed"));
    assert!(!out.contains(&store.to_string_lossy().into_owned()));
    assert!(!base.join(".scratch").exists());
    let _ = std::fs::remove_dir_all(work);
}

// test_flatten_moves_repo_and_store_and_writes_manifest
#[test]
fn flatten_moves_repo_and_store_and_writes_manifest() {
    let (work, base, store) = legacy("moves");
    let manifest = work.join("m.json");
    let before_papers = [(PAPER_A, tree(&base.join("UHDR").join(PAPER_A))), (PAPER_B, tree(&base.join("PFAS").join(PAPER_B)))];
    let before_store = [(PAPER_A, tree(&store.join("UHDR").join(PAPER_A))), (PAPER_B, tree(&store.join("PFAS").join(PAPER_B)))];
    let mut o = options(&base, Some(&store));
    o.manifest = Some(manifest.clone());
    go_real(&o).0.unwrap();

    assert!(!base.join("UHDR").exists() && !base.join("PFAS").exists());
    assert!(!store.join("UHDR").exists() && !store.join("PFAS").exists());
    for (folder, want) in &before_papers {
        assert_eq!(&tree(&base.join("papers").join(folder)), want);
    }
    for (folder, want) in &before_store {
        assert_eq!(&tree(&store.join("papers").join(folder)), want);
    }

    let index = std::fs::read_to_string(base.join("INDEX.md")).unwrap();
    assert!(index.contains("[@Testauthor_2099]") && index.contains("[@Otherauthor_2098]"));
    assert!(index.find("Otherauthor_2098").unwrap() < index.find("Testauthor_2099").unwrap()); // sorted by year
    assert!(index.contains(&format!("(papers/{PAPER_A}/card.md)")));

    let mut moves = manifest_moves(&manifest);
    moves.sort();
    let mut want: Vec<(String, String, String)> = Vec::new();
    for kind in ["repo", "store"] {
        want.push((kind.into(), format!("PFAS/{PAPER_B}"), format!("papers/{PAPER_B}")));
        want.push((kind.into(), format!("UHDR/{PAPER_A}"), format!("papers/{PAPER_A}")));
    }
    want.sort();
    assert_eq!(moves, want);
    assert!(!std::fs::read_to_string(&manifest).unwrap().contains(&store.to_string_lossy().replace('\\', "\\\\")));

    // The base passes the check once its indexes are generated (the Python test ran check.check/build).
    if let Some(py) = python() {
        let script = "import sys; sys.path.insert(0, sys.argv[1]); import check, build; from pathlib import Path\n\
                      base = Path(sys.argv[2]); e, n = check.check(base); print(len(e))\n\
                      build.write(base / 'INDEX.md', build.index_text(base)); build.write(base / 'library.bib', build.bib_text(base))\n\
                      e, n = check.check(base); print(len(e), n)\n";
        let out = Command::new(py)
            .args(["-c", script])
            .arg(repo_root().join("tools").join("base"))
            .arg(&base)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
        // interim INDEX.md and missing library.bib: not generated yet; then clean, two papers
        assert_eq!(text, "2\n0 2\n", "stderr: {}", String::from_utf8_lossy(&out.stderr));
    }
    let _ = std::fs::remove_dir_all(work);
}

// test_reverse_restores_the_store_exactly
#[test]
fn reverse_restores_the_store_exactly() {
    let (work, base, store) = legacy("reverse");
    let store_before = tree(&store);
    let manifest = work.join("m.json");
    let mut o = options(&base, Some(&store));
    o.manifest = Some(manifest.clone());
    go_real(&o).0.unwrap();
    assert_ne!(tree(&store), store_before);
    let repo_after = tree(&base);

    let mut rev = options(&base, Some(&store));
    rev.reverse = Some(manifest.clone());
    rev.dry_run = true;
    let (r, out) = go_real(&rev);
    r.unwrap();
    assert!(out.contains("reversed"));
    assert!(tree(&base) == repo_after && tree(&store) != store_before); // dry-run moved nothing

    rev.dry_run = false;
    go_real(&rev).0.unwrap();
    assert_eq!(tree(&store), store_before);
    assert_eq!(tree(&base), repo_after); // repo moves are undone with git, not here
    let _ = std::fs::remove_dir_all(work);
}

// test_flatten_twice_has_nothing_left_to_move
#[test]
fn flatten_twice_has_nothing_left_to_move() {
    let (work, base, store) = legacy("twice");
    let mut o = options(&base, Some(&store));
    o.manifest = Some(work.join("m.json"));
    go_real(&o).0.unwrap();
    let snapshot = (tree(&base), tree(&store));
    let second = work.join("second.json");
    o.manifest = Some(second.clone());
    let (r, out) = go_real(&o);
    r.unwrap();
    assert!(out.contains("nothing to move"));
    assert_eq!((tree(&base), tree(&store)), snapshot);
    assert!(!second.exists());
    let _ = std::fs::remove_dir_all(work);
}

// test_skip_store_then_store_only_run
#[test]
fn skip_store_then_store_only_run() {
    let (work, base, store) = legacy("skipstore");
    let store_before = tree(&store);
    let (repo_manifest, store_manifest) = (work.join("repo.json"), work.join("store.json"));
    let mut o = options(&base, Some(&store));
    o.skip_store = true;
    o.manifest = Some(repo_manifest.clone());
    go_real(&o).0.unwrap();
    assert_eq!(tree(&store), store_before);
    assert!(base.join("papers").join(PAPER_A).is_dir());
    assert!(manifest_moves(&repo_manifest).iter().all(|m| m.0 == "repo"));

    o.skip_store = false;
    o.manifest = Some(store_manifest.clone()); // repo already flat
    go_real(&o).0.unwrap();
    assert!(manifest_moves(&store_manifest).iter().all(|m| m.0 == "store"));
    assert!(store.join("papers").join(PAPER_B).join("not_to_use").join(format!("{PAPER_B}.pdf")).is_file());
    let _ = std::fs::remove_dir_all(work);
}

// test_conflict_stops_before_any_move
#[test]
fn conflict_stops_before_any_move() {
    let (work, base, store) = legacy("conflict");
    std::fs::create_dir_all(store.join("papers").join(PAPER_A)).unwrap();
    let before = (tree(&base), tree(&store));
    let mut o = options(&base, Some(&store));
    o.manifest = Some(work.join("m.json"));
    let err = failed(go_real(&o).0);
    assert_eq!((tree(&base), tree(&store)), before);
    assert!(err.contains(PAPER_A) && err.contains("nothing moved"));
    assert!(!err.contains(&store.to_string_lossy().into_owned()));
    let _ = std::fs::remove_dir_all(work);
}

// test_failed_move_is_rolled_back
#[test]
fn failed_move_is_rolled_back() {
    let (work, base, store) = legacy("rollback");
    let before = (tree(&base), tree(&store));
    let locked = store.join("PFAS").join(PAPER_B); // a store folder another process holds open
    let mover = no_wait(move |src, dst| {
        if src == locked {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "Access is denied"));
        }
        std::fs::rename(src, dst)
    });
    let manifest = work.join("m.json");
    let mut o = options(&base, Some(&store));
    o.manifest = Some(manifest.clone());
    let err = failed(go(&o, &mover).0);
    assert!(err.contains("Access is denied") && err.contains("undone"), "{err}");
    assert!(err.contains(&format!("<pdf_store>/PFAS/{PAPER_B}")) && !err.contains(&store.to_string_lossy().into_owned()));
    assert_eq!((tree(&base), tree(&store)), before); // repo and store moves all went back
    assert!(!manifest.exists());
    let _ = std::fs::remove_dir_all(work);
}

// test_same_folder_name_in_two_topics_is_a_conflict
#[test]
fn same_folder_name_in_two_topics_is_a_conflict() {
    let (work, base, store) = legacy("twotopics");
    copy_dir(&base.join("UHDR").join(PAPER_A), &base.join("PFAS").join(PAPER_A));
    let mut o = options(&base, Some(&store));
    o.skip_store = true;
    o.manifest = Some(work.join("m.json"));
    assert!(failed(go_real(&o).0).contains("both map to"));
    assert!(base.join("UHDR").join(PAPER_A).is_dir());
    let _ = std::fs::remove_dir_all(work);
}

// test_loose_file_stays_and_keeps_the_topic_folder
#[test]
fn loose_file_stays_and_keeps_the_topic_folder() {
    let (work, base, store) = legacy("loose");
    std::fs::write(base.join("UHDR").join("loose.pdf"), "%PDF-loose").unwrap();
    let mut o = options(&base, Some(&store));
    o.skip_store = true;
    o.manifest = Some(work.join("m.json"));
    let (r, out) = go_real(&o);
    r.unwrap();
    assert!(base.join("UHDR").join("loose.pdf").is_file());
    assert!(!base.join("PFAS").exists());
    assert!(out.contains("leaving UHDR/loose.pdf in place"));
    let _ = std::fs::remove_dir_all(work);
}

// test_missing_store_setting_is_a_usage_error
#[test]
fn missing_store_setting_is_a_usage_error() {
    let (work, base, _store) = legacy("nostore");
    let mut o = options(&base, None);
    o.dry_run = true;
    match go_real(&o).0 {
        Err(Error::Usage(m)) => assert!(m.contains("pdf_store")),
        other => panic!("{other:?}"),
    }
    assert!(base.join("UHDR").is_dir());
    o.skip_store = true; // repo only needs no store
    go_real(&o).0.unwrap();
    let _ = std::fs::remove_dir_all(work);
}

// test_store_taken_from_the_machine_settings
#[test]
fn store_taken_from_the_machine_settings() {
    let (work, base, store) = legacy("settings");
    let file = literarthur_cli::settings::path(&base, MACHINE);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, format!("pdf_store = '{}'\n", store.to_string_lossy().replace('\\', "/"))).unwrap();
    let mut o = options(&base, None);
    o.dry_run = true;
    let (r, out) = go_real(&o);
    r.unwrap();
    assert!(out.contains("<pdf_store>/UHDR/") && !out.contains(&store.to_string_lossy().into_owned()));
    let _ = std::fs::remove_dir_all(work);
}

// test_repo_move_uses_git_mv_and_carries_untracked_files
#[test]
fn repo_move_uses_git_mv_and_carries_untracked_files() {
    let (work, base, store) = legacy("git");
    git_in(&base, &["init", "-q"]);
    std::fs::write(base.join(".gitignore"), "*.pdf\n").unwrap();
    let pdf = base.join("UHDR").join(PAPER_A).join("not_to_use").join(format!("{PAPER_A}.pdf"));
    std::fs::create_dir_all(pdf.parent().unwrap()).unwrap();
    std::fs::write(&pdf, "%PDF-ignored").unwrap(); // ignored by git: not tracked, must still move
    git_in(&base, &["add", "-A"]);
    git_in(&base, &["commit", "-q", "-m", "legacy"]);
    assert!(!git_in(&base, &["ls-files", "UHDR", "PFAS"]).trim().is_empty());

    let mut o = options(&base, Some(&store));
    o.skip_store = true;
    o.manifest = Some(work.join("m.json"));
    go_real(&o).0.unwrap();

    assert!(git_in(&base, &["ls-files", "UHDR", "PFAS"]).trim().is_empty());
    let status = git_in(&base, &["diff", "--cached", "--name-status"]);
    assert!(
        status.contains(&format!("R100\tUHDR/{PAPER_A}/card.md\tpapers/{PAPER_A}/card.md")) || status.contains(&format!("papers/{PAPER_A}/card.md")),
        "{status}"
    );
    let moved = base.join("papers").join(PAPER_A).join("not_to_use").join(format!("{PAPER_A}.pdf"));
    assert_eq!(std::fs::read(moved).unwrap(), b"%PDF-ignored");
    assert!(!base.join("UHDR").exists());
    assert!(base.join("INDEX.md").is_file());
    let _ = std::fs::remove_dir_all(work);
}

// test_refused_rename_never_copies
#[test]
fn refused_rename_never_copies() {
    let (work, base, store) = legacy("refused");
    let mover = no_wait(|src, dst| {
        if src.file_name().is_some_and(|n| n == PAPER_B) && src.components().any(|c| c.as_os_str() == "store") {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "Access is denied"));
        }
        std::fs::rename(src, dst)
    });
    let store_before = tree(&store);
    let mut o = options(&base, Some(&store));
    o.manifest = Some(work.join("m.json"));
    // `store` sits in a temp folder named like the test, so the lock keys on the folder name `store`
    assert!(go(&o, &mover).0.is_err());
    assert!(!store.join("papers").join(PAPER_B).exists());
    assert_eq!(tree(&store), store_before);
    let _ = std::fs::remove_dir_all(work);
}

// test_interrupted_reverse_resumes
#[test]
fn interrupted_reverse_resumes() {
    let (work, base, store) = legacy("interrupted");
    let manifest = work.join("m.json");
    let mut o = options(&base, Some(&store));
    o.manifest = Some(manifest.clone());
    go_real(&o).0.unwrap();
    let store_before_reverse = tree(&store);

    let locked = Arc::new(AtomicBool::new(true));
    let flag = locked.clone();
    // reverse runs B first, then A: A stays locked on every retry
    let mover = no_wait(move |src, dst| {
        if flag.load(Ordering::SeqCst) && src.file_name().is_some_and(|n| n == PAPER_A) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "Access is denied"));
        }
        std::fs::rename(src, dst)
    });
    let mut rev = options(&base, Some(&store));
    rev.reverse = Some(manifest);
    assert!(go(&rev, &mover).0.is_err());
    assert_ne!(tree(&store), store_before_reverse); // partly reversed
    locked.store(false, Ordering::SeqCst);
    go(&rev, &mover).0.unwrap();
    assert!(store.join("UHDR").join(PAPER_A).is_dir() && store.join("PFAS").join(PAPER_B).is_dir());
    assert!(!store.join("papers").exists());
    let _ = std::fs::remove_dir_all(work);
}

// The command itself: exit codes and the `literarthur:` error line (the script printed `ERROR ...`).
#[test]
fn the_command_exits_2_on_usage_and_1_on_a_conflict() {
    let (work, base, store) = legacy("exit");
    let bin = || {
        let mut c = Command::new(env!("CARGO_BIN_EXE_literarthur"));
        c.arg("--root").arg(&base).arg("flatten").env("COMPUTERNAME", MACHINE);
        c
    };
    let usage = bin().arg("--dry-run").output().unwrap();
    assert_eq!(usage.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&usage.stderr).contains("pdf_store is not set"));

    std::fs::create_dir_all(store.join("papers").join(PAPER_A)).unwrap();
    let conflict = bin().arg("--store").arg(&store).arg("--manifest").arg(work.join("m.json")).output().unwrap();
    assert_eq!(conflict.status.code(), Some(1));
    let err = String::from_utf8_lossy(&conflict.stderr).replace("\r\n", "\n");
    assert!(err.starts_with("literarthur: conflicts, nothing moved:\n  "), "{err}");

    let ok = bin().args(["--skip-store", "--dry-run"]).output().unwrap();
    assert_eq!(ok.status.code(), Some(0));
    let out = String::from_utf8_lossy(&ok.stdout).replace("\r\n", "\n");
    assert!(out.ends_with("2 repo move(s), 0 store move(s); nothing changed\n"), "{out}");
    let _ = std::fs::remove_dir_all(work);
}
