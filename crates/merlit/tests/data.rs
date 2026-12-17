//! `merlit data init|update` and the templates they install (ADR 0016): a new Data root passes
//! `check`; `update` rewrites only the template files; every command the templates name exists; a
//! paper converted from the fixture's saved OCR response in a fresh Data root passes `check`.
//!
//! Every run points the User config and the state dir at a temp folder, never at the real ones.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use merlit_cli::data::{MARKER, TEMPLATES};

const PAPER: &str = "2099_Testauthor_synthetic_paper";
const NEW: &str = "2098_Newauthor_ingested_paper";
const CARD: &str = "---
key: Newauthor_2098
title: \"An ingested paper for testing the ingest steps\"
authors: [Newauthor A.]
year: 2098
added: 2026-11-25
journal: \"Journal of Fixtures\"
doi: none
tags: [pfas, flash, electron-beam]
type: article
---

## One-line summary
Synthetic card written by the data test.

## Known issues
none spotted
";

/// A temp folder holding a Data root candidate (`dr`), the User config (`cfg`) and the state dir.
struct Sandbox(PathBuf);

impl Sandbox {
    fn new(name: &str) -> Sandbox {
        let dir = std::env::temp_dir().join(format!("merlit-data-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Sandbox(dir)
    }

    fn root(&self) -> PathBuf {
        self.0.join("dr")
    }

    fn config(&self) -> PathBuf {
        self.0.join("cfg")
    }

    /// The command with the isolated config and state dirs, in the sandbox, with no Data root given.
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_merlit"))
            .args(args)
            .current_dir(&self.0)
            .env("MERLIT_CONFIG_DIR", self.config())
            .env("MERLIT_STATE_DIR", self.0.join("state"))
            .env_remove("MERLIT_DATA")
            .env_remove("MISTRAL_API_KEY")
            .env("MERLIT_MISTRAL_API", "http://127.0.0.1:9")
            .env("COMPUTERNAME", "DATATEST")
            .env("HOSTNAME", "DATATEST")
            .output()
            .unwrap()
    }

    fn init(&self) -> Output {
        self.run(&["data", "init", self.root().to_str().unwrap()])
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn ok(out: &Output) -> String {
    assert!(out.status.success(), "stdout: {}\nstderr: {}", stdout(out), String::from_utf8_lossy(&out.stderr));
    stdout(out)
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

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap().to_path_buf()
}

// scenario: data-root/New Data root passes the check
#[test]
fn init_makes_a_data_root_that_passes_the_check() {
    let sb = Sandbox::new("init");
    let said = ok(&sb.init());
    let root = sb.root();
    for (rel, _) in TEMPLATES {
        assert!(root.join(rel).is_file(), "{rel} missing");
        assert!(said.contains(&format!("created {rel}")), "{said}");
    }
    for dir in ["papers", "notes", "env"] {
        assert!(root.join(dir).is_dir(), "{dir}/ missing");
    }
    for file in ["tags.toml", "authors.toml", "INDEX.md", "library.bib", "records.sql", "records.sqlite"] {
        assert!(root.join(file).is_file(), "{file} missing");
    }
    assert_eq!(std::fs::read_to_string(root.join(MARKER)).unwrap().lines().last(), Some("format = 1"));
    // data_root is in the User config, so a command with no --data finds the new root
    let config = std::fs::read_to_string(sb.config().join("config.toml")).unwrap();
    assert!(config.contains("data_root"), "{config}");
    let check = sb.run(&["check"]);
    assert!(ok(&check).starts_with("OK: 0 papers"), "{}", stdout(&check));
}

// scenario: data-root/Folder with other files is refused
// scenario: data-root/Existing Data root is refused
#[test]
fn init_refuses_a_folder_that_is_not_empty_or_already_a_data_root() {
    let sb = Sandbox::new("init-refuse");
    std::fs::create_dir_all(sb.root()).unwrap();
    std::fs::write(sb.root().join("mine.txt"), "mine").unwrap();
    let out = sb.init();
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("not empty"));
    assert!(!sb.config().join("config.toml").exists(), "a refused init must not name the folder");
    std::fs::remove_file(sb.root().join("mine.txt")).unwrap();
    ok(&sb.init());
    let again = sb.init();
    assert!(!again.status.success() && String::from_utf8_lossy(&again.stderr).contains("already a Data root"));
}

// scenario: data-root/Changed or missing template is restored
// scenario: data-root/Nothing to do writes nothing
#[test]
fn update_is_idempotent_and_restores_a_changed_or_missing_template() {
    let sb = Sandbox::new("update");
    ok(&sb.init());
    let root = sb.root();
    let before = files(&root);
    assert!(ok(&sb.run(&["data", "update"])).contains("up to date"));
    assert_eq!(files(&root), before, "an update with nothing to do writes nothing");

    std::fs::write(root.join("AGENTS.md"), "edited by hand\n").unwrap();
    std::fs::remove_file(root.join("issues/README.md")).unwrap();
    let said = ok(&sb.run(&["data", "update"]));
    assert!(said.contains("updated AGENTS.md") && said.contains("created issues/README.md"), "{said}");
    assert_eq!(files(&root), before);
    assert!(ok(&sb.run(&["data", "update"])).contains("up to date"), "the second update has nothing left to do");
}

// scenario: data-root/Papers and lists are left alone
#[test]
fn update_leaves_the_files_that_are_not_templates_alone() {
    let sb = Sandbox::new("update-alone");
    ok(&sb.init());
    let root = sb.root();
    std::fs::create_dir_all(root.join("papers/p1")).unwrap();
    std::fs::write(root.join("papers/p1/card.md"), "a card\n").unwrap();
    std::fs::write(root.join("notes/2026-01-01_flash_n.md"), "a note\n").unwrap();
    std::fs::write(root.join("tags.toml"), "[tags]\nflash = \"mine\"\n").unwrap();
    std::fs::write(root.join("tasks/mine.md"), "a task\n").unwrap();
    std::fs::write(root.join("AGENTS.md"), "edited by hand\n").unwrap();
    let before = files(&root);
    ok(&sb.run(&["data", "update"]));
    let after = files(&root);
    let changed: Vec<&String> = before.keys().filter(|k| before[*k] != after[*k]).collect();
    assert_eq!(changed, ["AGENTS.md"], "only a template file differs");
    assert_eq!(before.keys().collect::<Vec<_>>(), after.keys().collect::<Vec<_>>(), "no file added or removed");
}

// scenario: data-root/Folder without the marker is refused
#[test]
fn update_refuses_a_folder_with_no_marker() {
    let sb = Sandbox::new("update-nomarker");
    std::fs::create_dir_all(sb.root()).unwrap();
    let out = sb.run(&["--data", sb.root().to_str().unwrap(), "data", "update"]);
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("not a Data root"));
    assert!(!sb.root().join("AGENTS.md").exists(), "nothing is written to a folder with no marker");
}

/// The names under `Commands:` of `merlit <path> --help`.
fn subcommands(sb: &Sandbox, path: &[&str]) -> Vec<String> {
    let mut args = path.to_vec();
    args.push("--help");
    let out = sb.run(&args);
    assert!(out.status.success(), "`merlit {}` does not exist", path.join(" "));
    let text = stdout(&out);
    let mut names = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        if line.starts_with("Commands:") {
            inside = true;
        } else if inside {
            if !line.starts_with("  ") {
                break;
            }
            names.extend(line.split_whitespace().next().filter(|n| *n != "help").map(str::to_string));
        }
    }
    names
}

/// The text of the code spans and fenced blocks of Markdown `text`, one string per line.
fn code_lines(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        } else if fenced {
            out.push(line.to_string());
        } else {
            out.extend(line.split('`').skip(1).step_by(2).map(str::to_string));
        }
    }
    out
}

#[test]
fn every_command_the_templates_name_exists() {
    let sb = Sandbox::new("commands");
    let re = regex::Regex::new(r"merlit ([a-z][a-z-]*)(?: ([a-z][a-z-]*(?:\|[a-z][a-z-]*)*))?").unwrap();
    let top = subcommands(&sb, &[]);
    let mut seen = 0;
    for (rel, text) in TEMPLATES {
        for line in code_lines(text) {
            for m in re.captures_iter(&line) {
                let first = &m[1];
                assert!(top.iter().any(|t| t == first), "{rel}: `merlit {first}` is not a command ({line})");
                seen += 1;
                let Some(second) = m.get(2) else { continue };
                let known = subcommands(&sb, &[first]);
                // a command with no subcommands takes the word as an argument
                for name in second.as_str().split('|').filter(|_| !known.is_empty()) {
                    assert!(
                        known.iter().any(|k| k == name),
                        "{rel}: `merlit {first} {name}` is not a command ({line})"
                    );
                    seen += 1;
                }
            }
        }
    }
    assert!(seen > 100, "the templates name {seen} commands: the pattern lost its hold");
    // the commands of this ticket are named
    let all: String = TEMPLATES.iter().map(|(_, t)| *t).collect();
    assert!(all.contains("merlit data init|update") && all.contains("tasks accept|reject"));
}

#[test]
fn a_paper_converted_in_a_fresh_data_root_passes_the_check() {
    let sb = Sandbox::new("ocr");
    ok(&sb.init());
    let root = sb.root();
    std::fs::write(root.join("tags.toml"), "[tags]\nflash = \"\"\npfas = \"\"\nelectron-beam = \"\"\n").unwrap();
    let saved = repo().join("tests/fixture/papers").join(PAPER).join("assets/ocr.json");
    let pdf = root.join("papers").join(format!("{NEW}.pdf"));
    let root_arg = root.to_str().unwrap();
    let ocr = sb.run(&[
        "--data",
        root_arg,
        "ocr",
        pdf.to_str().unwrap(),
        "--from-json",
        saved.to_str().unwrap(),
        "--no-rename",
        "--no-resolve",
        "--no-color",
    ]);
    ok(&ocr);
    let folder = root.join("papers").join(NEW);
    assert!(folder.join(format!("{NEW}.lite.md")).is_file() && folder.join("assets/ocr.json").is_file());
    std::fs::write(folder.join("card.md"), CARD).unwrap();
    // the card changes INDEX.md, library.bib and the authors tables of the records database
    for step in ["index", "bib", "db"] {
        ok(&sb.run(&["--data", root_arg, "build", step]));
    }
    let check = sb.run(&["--data", root_arg, "check"]);
    assert!(ok(&check).starts_with("OK: 1 papers"), "{}", stdout(&check));
}
