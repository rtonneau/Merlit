//! `merlit data migrate` (ADR 0016) on a fixture checkout (a temp copy of tests/fixture, made a
//! git repository and pushed to a bare `origin`) and a fake PDF store, into a temp Data root: each
//! refusal, the dry run, a verified copy that keeps the sources, deletion only with
//! `--delete-sources`, and nothing deleted when a planted mismatch fails the verification.
//!
//! Every run points the User config and the state dir at the fixture's temp folder.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use merlit_cli::data::paths::DATA_PATHS;
use merlit_cli::data::{MARKER, TEMPLATES};

const PAPER: &str = "2099_Testauthor_synthetic_paper";
const MACHINE: &str = "MIGTEST";
const SETTINGS: &str = "env/MIGTEST/settings.toml";
const PDF: &[u8] = b"%PDF-1.4\n\x00\x01\xfe\xff not text\n%%EOF\n";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap().to_path_buf()
}

fn put(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to.join(e.file_name()));
        } else {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
    }
}

/// Every file below `dir` with its bytes, by `/`-separated relative path.
fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(dir: &Path, rel: &str, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let name = format!("{rel}{}", e.file_name().to_string_lossy());
            if e.file_type().unwrap().is_dir() {
                walk(&e.path(), &format!("{name}/"), out);
            } else {
                out.insert(name, std::fs::read(e.path()).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, "", &mut out);
    out
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// A committer, no signing and no line-ending conversion in the repository `dir`.
fn identity(dir: &Path) {
    for (key, value) in [
        ("user.name", "Test"),
        ("user.email", "test@example.org"),
        ("commit.gpgsign", "false"),
        ("core.autocrlf", "false"),
    ] {
        git(dir, &["config", key, value]);
    }
}

/// Make `link` a directory link to `to` (a junction on Windows, which needs no privilege).
fn link_dir(link: &Path, to: &Path) {
    #[cfg(windows)]
    {
        let out = Command::new("cmd").arg("/C").arg("mklink").arg("/J").arg(link).arg(to).output().unwrap();
        assert!(out.status.success(), "mklink: {}", String::from_utf8_lossy(&out.stderr));
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, link).unwrap();
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn ok(out: &Output) -> String {
    assert!(out.status.success(), "stdout: {}\nstderr: {}", stdout(out), stderr(out));
    stdout(out)
}

/// A temp folder: the old checkout `co` (pushed to the bare `origin.git`), the PDF store `store`,
/// the Data root `dr` (not made), the User config `cfg` and the state dir.
struct Fixture(PathBuf);

impl Fixture {
    fn empty(name: &str) -> Fixture {
        let dir = std::env::temp_dir().join(format!("merlit-migrate-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // The temp dir may be named in another form than its resolved one (macOS: /var is a link to
        // /private/var; a CI runner's TEMP: the 8.3 name RUNNER~1). A target that does not exist yet
        // is compared in the form given, so the tests start from the resolved path.
        let dir = merlit_cli::check::resolved_root(&dir);
        Fixture(dir)
    }

    fn new(name: &str) -> Fixture {
        let fx = Fixture::empty(name);
        let co = fx.co();
        copy_dir(&repo().join("tests/fixture"), &co);
        // the store holds the PDFs, a backup of the paper's ocr.json and its only ocr.si.json
        let (paper, stored) = (co.join("papers").join(PAPER), fx.store().join("papers").join(PAPER));
        put(&stored.join(format!("not_to_use/{PAPER}.pdf")), PDF);
        put(&stored.join(format!("not_to_use/{PAPER}.si.pdf")), &PDF[..12]);
        put(&stored.join("assets/ocr.json"), &std::fs::read(paper.join("assets/ocr.json")).unwrap());
        std::fs::rename(paper.join("assets/ocr.si.json"), stored.join("assets/ocr.si.json")).unwrap();
        // the rest of an old checkout: an old template, a note, the eval questions, the settings with
        // pdf_store, code, the .gitignore and a finished Ingest run
        put(&co.join("issues/README.md"), b"# Issues (the old README)\n");
        put(&co.join("notes/2026-01-01_flash_note.md"), b"A note.\n");
        put(&co.join("eval/semantic-questions.yaml"), b"questions: []\n");
        put(&co.join(SETTINGS), fx.settings().as_bytes());
        put(&co.join("crates/keep.rs"), b"// code, not data\n");
        put(&co.join(".gitignore"), b"*.pdf\nocr.json\nocr.si.json\n.scratch/\n");
        put(
            &co.join(".scratch/dashboard/ingest-20260101-000000.json"),
            br#"{"entries": [], "final": {"ok": true, "output": ""}}"#,
        );
        git(&co, &["init", "-q", "-b", "main"]);
        identity(&co);
        git(&co, &["add", "-A"]);
        git(&co, &["commit", "-q", "-m", "the old base"]);
        let origin = fx.origin();
        git(&fx.0, &["init", "-q", "--bare", "-b", "main", origin.to_str().unwrap()]);
        git(&co, &["remote", "add", "origin", origin.to_str().unwrap()]);
        git(&co, &["push", "-q", "-u", "origin", "main"]);
        fx
    }

    fn origin(&self) -> PathBuf {
        self.0.join("origin.git")
    }

    fn co(&self) -> PathBuf {
        self.0.join("co")
    }

    fn store(&self) -> PathBuf {
        self.0.join("store")
    }

    fn dr(&self) -> PathBuf {
        self.0.join("dr")
    }

    fn config(&self) -> PathBuf {
        self.0.join("cfg").join("config.toml")
    }

    /// The machine settings of the old checkout, naming the store.
    fn settings(&self) -> String {
        format!(
            "# Machine settings of {MACHINE} (ADR 0002).\npdf_store = '{}'\ntheme = \"dark\"\n",
            self.store().display()
        )
    }

    /// The command on this machine name, with the isolated config and state dirs.
    fn run_as(&self, machine: &str, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_merlit"))
            .args(args)
            .current_dir(&self.0)
            .env("MERLIT_CONFIG_DIR", self.0.join("cfg"))
            .env("MERLIT_STATE_DIR", self.0.join("state"))
            .env_remove("MERLIT_DATA")
            .env_remove("MERLIT_SOURCE_DATA")
            .env("COMPUTERNAME", machine)
            .env("HOSTNAME", machine)
            .output()
            .unwrap()
    }

    fn run(&self, args: &[&str]) -> Output {
        self.run_as(MACHINE, args)
    }

    fn migrate(&self, extra: &[&str]) -> Output {
        let (co, dr) = (self.co(), self.dr());
        let mut args = vec!["data", "migrate", "--from-repo", co.to_str().unwrap(), "--to", dr.to_str().unwrap()];
        args.extend(extra);
        self.run(&args)
    }

    /// The run was refused with `needle` in its error, and wrote nothing: no target, no User config.
    fn refused(&self, out: &Output, needle: &str) {
        let err = stderr(out);
        assert!(!out.status.success() && err.contains("refused, nothing was copied") && err.contains(needle), "{err}");
        assert!(!self.dr().exists() && !self.config().exists(), "a refused run writes nothing");
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Is `rel` (below a checkout) in a data path?
fn is_data(rel: &str) -> bool {
    DATA_PATHS.iter().any(|p| rel == *p || (p.ends_with('/') && rel.starts_with(p)))
}

#[test]
fn data_paths_prints_the_single_list() {
    let fx = Fixture::empty("paths");
    let said = ok(&fx.run(&["data", "paths"]));
    assert_eq!(said.lines().collect::<Vec<_>>(), DATA_PATHS);
}

#[test]
fn dry_run_says_what_it_would_copy_and_writes_nothing() {
    let fx = Fixture::new("dry");
    let said = ok(&fx.migrate(&["--dry-run"]));
    assert!(
        said.contains("would copy") && said.contains("1 papers, 2 PDFs") && said.contains("3 from the PDF store"),
        "{said}"
    );
    assert!(said.contains("replaced by the template of this build: issues/README.md"), "{said}");
    assert!(!fx.dr().exists() && !fx.config().exists(), "a dry run writes nothing");
    // a dry run never deletes: the flags cannot go together
    let both = fx.migrate(&["--dry-run", "--delete-sources"]);
    assert!(!both.status.success() && fx.store().join("papers").is_dir() && fx.co().join("papers").is_dir());
}

// scenario: data-root/Copy is verified and sources are kept
#[test]
fn migrate_copies_verifies_and_keeps_the_sources_without_the_flag() {
    let fx = Fixture::new("copy");
    // a change outside the data paths does not block
    put(&fx.co().join("crates/keep.rs"), b"// edited\n");
    let said = ok(&fx.migrate(&[]));
    assert!(
        said.contains("summary: 1 papers, ") && said.contains(" 2 PDFs, 0 mismatches") && said.contains("check: OK"),
        "{said}"
    );
    assert!(said.contains("the sources are kept"), "{said}");
    let (co, dr) = (fx.co(), fx.dr());
    let copied = files(&dr);
    // every data file of the checkout is in the target, byte for byte, but the replaced template and the settings
    for (rel, bytes) in files(&co).into_iter().filter(|(rel, _)| is_data(rel)) {
        if rel != "issues/README.md" && rel != SETTINGS {
            assert_eq!(copied.get(&rel), Some(&bytes), "{rel}");
        }
    }
    // the PDF store's files go into the paper folder; the checkout's ocr.json is the one kept
    let stored = fx.store().join("papers").join(PAPER);
    for rel in [
        format!("not_to_use/{PAPER}.pdf"),
        format!("not_to_use/{PAPER}.si.pdf"),
        "assets/ocr.si.json".into(),
        "assets/ocr.json".into(),
    ] {
        assert_eq!(
            copied.get(&format!("papers/{PAPER}/{rel}")),
            Some(&std::fs::read(stored.join(&rel)).unwrap()),
            "{rel}"
        );
    }
    // the settings lose pdf_store and keep the rest; the templates are installed
    let pdf_store_line = fx.settings().lines().nth(1).unwrap().to_string() + "\n";
    assert_eq!(String::from_utf8(copied[SETTINGS].clone()).unwrap(), fx.settings().replace(&pdf_store_line, ""));
    for (rel, text) in TEMPLATES {
        assert_eq!(copied.get(rel), Some(&text.as_bytes().to_vec()), "{rel}");
    }
    assert!(copied.contains_key(MARKER));
    // data_root names the target: a command with no --data checks it
    assert!(std::fs::read_to_string(fx.config()).unwrap().contains("data_root"));
    let check = fx.run(&["check"]);
    assert!(ok(&check).starts_with("OK: 1 papers"), "{}", stdout(&check));
    // the sources are kept
    assert!(fx.store().join("papers").is_dir() && co.join("papers").is_dir() && co.join("tags.toml").is_file());
}

#[test]
fn delete_sources_deletes_the_store_and_the_data_paths_only() {
    let fx = Fixture::new("delete");
    let co = fx.co();
    let had: Vec<&str> = DATA_PATHS.iter().copied().filter(|p| co.join(p.trim_end_matches('/')).exists()).collect();
    let said = ok(&fx.migrate(&["--delete-sources"]));
    assert!(!fx.store().exists(), "{said}");
    assert!(said.contains(&format!("deleted {}\n", fx.store().display())), "{said}");
    for p in &had {
        assert!(!co.join(p.trim_end_matches('/')).exists(), "{p} is left");
    }
    for p in ["papers", "issues", "tasks", "notes", "env", "tags.toml", "INDEX.md", "library.bib"] {
        assert!(said.contains(&format!("deleted {}\n", co.join(p).display())), "{p}: {said}");
    }
    assert_eq!(said.matches("deleted ").count(), had.len() + 1, "{said}");
    // the code, git and state of the checkout stay
    for keep in [".git", ".gitignore", "crates/keep.rs", "draft.md", ".scratch/dashboard"] {
        assert!(co.join(keep).exists(), "{keep} was deleted");
    }
    let check = fx.run(&["--data", fx.dr().to_str().unwrap(), "check"]);
    assert!(ok(&check).starts_with("OK: 1 papers"), "{}", stdout(&check));
}

#[test]
fn a_planted_mismatch_fails_the_verification_and_deletes_nothing() {
    let fx = Fixture::new("mismatch");
    let co = fx.co();
    let backup = fx.store().join("papers").join(PAPER).join("assets/ocr.json");
    let original = std::fs::read(&backup).unwrap();
    put(&backup, b"{\"planted\": \"a backup that differs from the paper's ocr.json\"}\n");
    let out = fx.migrate(&["--delete-sources"]);
    let said = stdout(&out);
    assert!(
        !out.status.success()
            && stderr(&out).contains("verification failed")
            && stderr(&out).contains("nothing was deleted"),
        "{}",
        stderr(&out)
    );
    assert!(
        said.contains(&format!("mismatch: papers/{PAPER}/assets/ocr.json: the PDF store's copy"))
            && said.contains(", 1 mismatches"),
        "{said}"
    );
    assert!(!said.contains("deleted "), "{said}");
    assert!(backup.is_file() && co.join("papers").is_dir() && co.join("tags.toml").is_file(), "nothing is deleted");
    assert!(!fx.config().exists(), "a failed verification writes no data_root");
    // the checkout's copy is the one in the target
    assert_eq!(std::fs::read(fx.dr().join("papers").join(PAPER).join("assets/ocr.json")).unwrap(), original);

    // a PDF store file outside papers/<folder>/ is never copied, so it fails the verification too
    // (a second run: the target is now a Data root, which the command fills again)
    put(&backup, &original);
    put(&fx.store().join("stray.txt"), b"not a paper's file\n");
    let out = fx.migrate(&["--delete-sources"]);
    assert!(!out.status.success() && stdout(&out).contains("stray.txt: not copied"), "{}", stdout(&out));
    assert!(fx.store().join("stray.txt").is_file() && co.join("papers").is_dir(), "nothing is deleted");

    // once both are settled, the same command verifies and deletes
    std::fs::remove_file(fx.store().join("stray.txt")).unwrap();
    let said = ok(&fx.migrate(&["--delete-sources"]));
    assert!(!fx.store().exists() && !co.join("papers").exists(), "{said}");
}

#[test]
fn a_second_run_keeps_an_edit_made_in_the_target_and_reports_it() {
    let fx = Fixture::new("rerun");
    ok(&fx.migrate(&[]));
    let note = fx.dr().join("notes/2026-01-01_flash_note.md");
    put(&note, b"Edited in the Data root after the first run.\n");
    std::fs::remove_file(fx.config()).unwrap();
    // the dry run names the file the run would find different
    let dry = ok(&fx.migrate(&["--dry-run"]));
    assert!(
        dry.contains("would mismatch: notes/2026-01-01_flash_note.md: the target's file differs from its source"),
        "{dry}"
    );
    let out = fx.migrate(&["--delete-sources"]);
    let said = stdout(&out);
    assert!(
        !out.status.success()
            && said.contains("mismatch: notes/2026-01-01_flash_note.md")
            && said.contains(", 1 mismatches"),
        "{said}"
    );
    assert!(said.contains("wrote 0 files"), "every file is there already: {said}");
    assert_eq!(
        std::fs::read(&note).unwrap(),
        b"Edited in the Data root after the first run.\n",
        "the edit is never overwritten"
    );
    assert!(!fx.config().exists(), "a failed verification writes no data_root");
    assert!(fx.store().join("papers").is_dir() && fx.co().join("notes").is_dir(), "nothing is deleted");
}

#[test]
fn refuses_overlapping_folders_also_through_a_link() {
    let fx = Fixture::new("overlap");
    let co = fx.co();
    let migrate_to = |target: &Path| {
        fx.run(&["data", "migrate", "--from-repo", co.to_str().unwrap(), "--to", target.to_str().unwrap()])
    };
    let inside = co.join("new-data-root");
    let out = migrate_to(&inside);
    assert!(!out.status.success() && stderr(&out).contains("must be separate folders"), "{}", stderr(&out));
    assert!(!inside.exists() && !fx.config().exists());
    // a target reached through a link into the checkout looks separate until its folder is made
    link_dir(&fx.0.join("link"), &co);
    let out = migrate_to(&fx.0.join("link").join("new-data-root"));
    assert!(!out.status.success() && stderr(&out).contains("overlaps the checkout"), "{}", stderr(&out));
    assert!(!inside.exists() && !fx.config().exists(), "the folder made for the check is removed, nothing is copied");
}

#[test]
fn refuses_a_pdf_store_with_no_papers_folder() {
    let fx = Fixture::new("nostore");
    let empty = fx.0.join("not-the-store");
    std::fs::create_dir_all(&empty).unwrap();
    fx.refused(&fx.migrate(&["--pdf-store", empty.to_str().unwrap()]), "has no papers/ folder: is it the PDF store?");
}

#[test]
fn refuses_a_checkout_with_no_remote() {
    let fx = Fixture::new("noremote");
    git(&fx.co(), &["remote", "remove", "origin"]);
    let out = fx.migrate(&[]);
    fx.refused(&out, "commits to data paths that no remote branch holds");
    // with no upstream the behind check is skipped, not an error
    assert!(!stderr(&out).contains("upstream"), "{}", stderr(&out));
}

#[test]
fn refuses_a_checkout_behind_its_upstream() {
    let fx = Fixture::new("behind");
    // the other desktop pushes a note; this checkout fetches it (the command itself never fetches)
    let other = fx.0.join("other");
    git(&fx.0, &["clone", "-q", fx.origin().to_str().unwrap(), other.to_str().unwrap()]);
    identity(&other);
    put(&other.join("notes/2026-01-03_flash_remote.md"), b"From the other desktop.\n");
    git(&other, &["add", "-A"]);
    git(&other, &["commit", "-q", "-m", "a note from the other desktop"]);
    git(&other, &["push", "-q", "origin", "main"]);
    git(&fx.co(), &["fetch", "-q", "origin"]);
    let out = fx.migrate(&[]);
    fx.refused(&out, "the checkout is behind its upstream on data paths");
    assert!(stderr(&out).contains("a note from the other desktop"), "{}", stderr(&out));
    git(&fx.co(), &["merge", "-q", "--ff-only", "origin/main"]);
    ok(&fx.migrate(&["--dry-run"]));
}

#[test]
fn refuses_uncommitted_changes_to_data_paths() {
    let fx = Fixture::new("uncommitted");
    put(&fx.co().join("notes/2026-01-02_flash_new.md"), b"A new note.\n");
    fx.refused(&fx.migrate(&[]), "uncommitted changes to data paths");
    fx.refused(&fx.migrate(&["--dry-run"]), "notes/2026-01-02_flash_new.md");
}

#[test]
fn refuses_unpushed_commits_to_data_paths() {
    let fx = Fixture::new("unpushed");
    put(&fx.co().join("notes/2026-01-02_flash_new.md"), b"A new note.\n");
    git(&fx.co(), &["add", "-A"]);
    git(&fx.co(), &["commit", "-q", "-m", "a note not pushed"]);
    fx.refused(&fx.migrate(&[]), "a note not pushed");
    git(&fx.co(), &["push", "-q", "origin", "main"]);
    ok(&fx.migrate(&["--dry-run"]));
}

#[test]
fn refuses_a_batch_branch() {
    let fx = Fixture::new("batch");
    git(&fx.co(), &["branch", "batch/2026-01-01"]);
    fx.refused(&fx.migrate(&[]), "batch/2026-01-01");
}

#[test]
fn refuses_an_unfinished_ingest_run() {
    let fx = Fixture::new("ingest");
    let dir = fx.co().join(".scratch/dashboard");
    put(&dir.join("ingest-20260102-000000.json"), br#"{"entries": [{"state": "processing"}], "final": null}"#);
    fx.refused(&fx.migrate(&[]), "ingest-20260102-000000.json has no final result");
    std::fs::remove_file(dir.join("ingest-20260102-000000.json")).unwrap();
    put(&dir.join("ingest.lock"), b"123");
    fx.refused(&fx.migrate(&[]), "ingest.lock");
}

// scenario: data-root/Target with other files is refused
#[test]
fn refuses_a_target_that_is_neither_empty_nor_a_data_root() {
    let fx = Fixture::new("target");
    put(&fx.dr().join("mine.txt"), b"mine\n");
    let out = fx.migrate(&[]);
    assert!(!out.status.success() && stderr(&out).contains("is not empty and is not a Data root"), "{}", stderr(&out));
    assert_eq!(files(&fx.dr()).len(), 1, "nothing is copied");
    assert!(!fx.config().exists());
    std::fs::remove_file(fx.dr().join("mine.txt")).unwrap();
    ok(&fx.migrate(&["--dry-run"]));
}

#[test]
fn the_pdf_store_comes_from_the_flag_when_the_settings_name_none() {
    let fx = Fixture::new("flag");
    // another machine: no settings file of its own
    let (co, dr, store) = (fx.co(), fx.dr(), fx.store());
    let args = ["data", "migrate", "--from-repo", co.to_str().unwrap(), "--to", dr.to_str().unwrap(), "--dry-run"];
    let out = fx.run_as("OTHER", &args);
    assert!(
        !out.status.success() && stderr(&out).contains("no pdf_store in") && stderr(&out).contains("--pdf-store"),
        "{}",
        stderr(&out)
    );
    let with = [&args[..], &["--pdf-store", store.to_str().unwrap()]].concat();
    assert!(ok(&fx.run_as("OTHER", &with)).contains("3 from the PDF store"));
}
