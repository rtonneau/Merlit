//! tests/test_ingest_run.py, the scan tests of tests/test_ingest.py and tests/test_dedup.py, with a
//! fake agent and PDFs written by `pdftext::minimal_pdf` (no network, no real PDFs).

use super::*;
use crate::ocr::tests::Scratch;
use crate::pdftext::minimal_pdf;

fn repo(name: &str) -> Scratch {
    let tmp = Scratch::new(name);
    let papers = tmp.path().join("papers");
    std::fs::create_dir_all(papers.join("2020_Old_paper")).unwrap();
    for n in ["a.pdf", "b.pdf", "c.pdf"] {
        std::fs::write(papers.join(n), b"%PDF-1.4").unwrap();
    }
    std::fs::write(papers.join("2020_Old_paper").join("si.pdf"), b"%PDF-1.4").unwrap();
    tmp
}

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// Decides one fake agent's outcome: (exit code, log text).
type Script<'a> = Box<dyn FnMut(&Job, &Path) -> (i32, String) + 'a>;

/// The fake agents of the tests: `script` decides each agent's outcome.
struct Fake<'a> {
    script: Script<'a>,
    finals: usize,
    alive: bool,
}

impl Agents for Fake<'_> {
    fn run_agent(
        &mut self,
        job: &Job,
        root: &Path,
        _log: &Path,
        _claude: &str,
        budget: f64,
        _timeout: u64,
    ) -> (i32, String) {
        assert_eq!(budget, 4.0);
        (self.script)(job, root)
    }
    fn final_steps(&mut self, _root: &Path) -> Value {
        self.finals += 1;
        Value::obj([("ok", Value::Bool(true)), ("output", Value::str("OK"))])
    }
    fn alive(&self, _pid: i64) -> bool {
        self.alive
    }
}

fn states(status: &Path) -> Vec<String> {
    entries(&read_json(status).unwrap()).unwrap().iter().map(|e| text_of(e, "state")).collect()
}

// test_new_status_lists_papers_and_supplements
// scenario: ingest-runs/Papers and supplements are queued
#[test]
fn a_new_status_lists_papers_and_supplements() {
    let tmp = repo("new");
    let path =
        new_status(tmp.path(), &strs(&["papers/a.pdf", "papers/2020_Old_paper/si.pdf"]), 2.0, Some("t")).unwrap();
    assert_eq!(name_of(&path), "ingest-t.json");
    let data = read_json(&path).unwrap();
    let got: Vec<(String, String, Value, String)> = entries(&data)
        .unwrap()
        .iter()
        .map(|e| (text_of(e, "pdf"), text_of(e, "kind"), e.get("target").unwrap().clone(), text_of(e, "state")))
        .collect();
    assert_eq!(
        got,
        vec![
            ("papers/a.pdf".into(), "paper".into(), Value::Null, "queued".into()),
            ("papers/2020_Old_paper/si.pdf".into(), "si".into(), Value::str("2020_Old_paper"), "queued".into()),
        ]
    );
    assert_eq!(data.get("budget"), Some(&Value::Float(2.0)));
    assert_eq!(data.get("final"), Some(&Value::Null));
    // the file as json.dump(..., indent=1) wrote it
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.starts_with("{\n \"started\": \"") && text.contains("\n \"pid\": null,\n \"budget\": 2.0,\n"),
        "{text}"
    );
}

// test_new_status_refuses_other_files
// scenario: ingest-runs/Other files are refused
#[test]
fn a_new_status_refuses_other_files() {
    let tmp = repo("refuse");
    std::fs::write(tmp.path().join("INDEX.md"), "x").unwrap();
    for bad in ["INDEX.md", "papers/missing.pdf", "papers/x/y/z.pdf"] {
        assert!(new_status(tmp.path(), &strs(&[bad]), DEFAULT_BUDGET, None).is_err(), "{bad}");
    }
    assert_eq!(new_status(tmp.path(), &[], 1.0, None).unwrap_err(), "no PDF given");
}

// test_run_records_done_duplicate_and_failed
// scenario: ingest-runs/Each PDF ends done, duplicate or failed
// scenario: ingest-runs/Final steps run once
#[test]
fn a_run_records_done_duplicate_and_failed() {
    let tmp = repo("run");
    let status =
        new_status(tmp.path(), &strs(&["papers/a.pdf", "papers/b.pdf", "papers/c.pdf"]), 3.0, Some("t")).unwrap();
    let s = status.clone();
    let mut fake = Fake {
        script: Box::new(move |job: &Job, root: &Path| {
            let i: usize = job.name.rsplit('-').next().unwrap().parse::<usize>().unwrap() - 1;
            assert_eq!(text_of(&entries(&read_json(&s).unwrap()).unwrap()[i], "state"), "processing");
            match i {
                0 => {
                    let d = root.join("papers").join("2024_New_a");
                    std::fs::create_dir_all(&d).unwrap();
                    std::fs::write(d.join("card.md"), "---\n---\n").unwrap();
                    mark(&s, 0, None, Some("card"), Some("2024_New_a"), None).unwrap();
                    (0, "ok".into())
                }
                1 => {
                    mark(&s, 1, Some("duplicate"), None, None, Some("duplicate of 2020_Old_paper")).unwrap();
                    (0, String::new())
                }
                _ => (3, "mistral said no".into()),
            }
        }),
        finals: 0,
        alive: false,
    };
    let mut out = Vec::new();
    assert_eq!(run(tmp.path(), &status, 4.0, "claude", 60, &mut fake, &mut out), Ok(0));
    assert_eq!(states(&status), ["done", "duplicate", "failed"]);
    let data = read_json(&status).unwrap();
    let error = text_of(&entries(&data).unwrap()[2], "error");
    assert!(error.contains("agent exit 3") && error.contains("mistral said no"), "{error}");
    assert_eq!(data.get("final").unwrap().dumps(), r#"{"ok": true, "output": "OK"}"#);
    assert_eq!(fake.finals, 1);
    assert_eq!(data.get("pid"), Some(&Value::Int(std::process::id() as i128)));
    assert!(!lock_path(tmp.path()).exists());
    let log = std::fs::read_to_string(state_file(tmp.path(), "ingest-t.log")).unwrap();
    assert!(log.contains(" papers/a.pdf\n") && log.starts_with("\n== "), "{log}");
}

// test_run_without_a_done_entry_skips_the_final_steps
// scenario: ingest-runs/Nothing ingested skips the final steps
// scenario: ingest-runs/Agent without a card is failed
#[test]
fn a_run_without_a_done_entry_skips_the_final_steps() {
    let tmp = repo("nodone");
    let status = new_status(tmp.path(), &strs(&["papers/a.pdf"]), 3.0, Some("t")).unwrap();
    let mut fake = Fake { script: Box::new(|_: &Job, _: &Path| (0, String::new())), finals: 0, alive: false };
    run(tmp.path(), &status, 4.0, "claude", 60, &mut fake, &mut Vec::new()).unwrap();
    assert_eq!(states(&status), ["failed"]);
    assert_eq!(fake.finals, 0);
    assert_eq!(read_json(&status).unwrap().get("final").unwrap().get("ok"), Some(&Value::Bool(false)));
}

// test_a_live_lock_refuses_and_a_stale_one_is_taken
// scenario: ingest-runs/Live run refuses a second
// scenario: ingest-runs/Stale lock is taken over
#[test]
fn a_live_lock_refuses_and_a_stale_one_is_taken() {
    let tmp = repo("lock");
    let status = new_status(tmp.path(), &strs(&["papers/a.pdf"]), 3.0, Some("t")).unwrap();
    let lock = lock_path(tmp.path());
    std::fs::write(&lock, "4242").unwrap();
    let mut fake = Fake { script: Box::new(|_: &Job, _: &Path| (0, String::new())), finals: 0, alive: true };
    let mut out = Vec::new();
    assert_eq!(run(tmp.path(), &status, 4.0, "claude", 60, &mut fake, &mut out), Ok(1));
    assert_eq!(String::from_utf8(out).unwrap(), "error: an ingest run is live (process 4242)\n");
    assert_eq!(std::fs::read_to_string(&lock).unwrap(), "4242");
    fake.alive = false;
    assert_eq!(run(tmp.path(), &status, 4.0, "claude", 60, &mut fake, &mut Vec::new()), Ok(0));
    assert!(!lock.exists());
}

// test_pid_alive_of_this_process_and_of_none
#[test]
fn pid_alive_of_this_process_and_of_none() {
    assert!(pid_alive(std::process::id() as i64));
    assert!(!pid_alive(0));
}

// test_mark_rejects_bad_index_and_state
#[test]
fn mark_rejects_a_bad_index_and_state() {
    let tmp = repo("mark");
    let status = new_status(tmp.path(), &strs(&["papers/a.pdf"]), 3.0, Some("t")).unwrap();
    assert_eq!(mark(&status, 5, None, Some("x"), None, None).unwrap_err(), "no entry 5 (the file has 1)");
    assert!(mark(&status, 0, Some("nope"), None, None, None)
        .unwrap_err()
        .starts_with("state must be one of queued, processing"));
    let e = mark(&status, 0, None, Some("ocr"), Some("F"), None).unwrap();
    assert_eq!(
        e.dumps(),
        r#"{"pdf": "papers/a.pdf", "kind": "paper", "target": null, "state": "queued", "step": "ocr", "folder": "F", "error": null}"#
    );
}

// test_agent_command_is_scoped
// scenario: ingest-runs/Agent command is scoped
#[test]
fn the_agent_command_is_scoped() {
    let tmp = repo("agent");
    let status = new_status(tmp.path(), &strs(&["papers/a.pdf"]), 3.0, Some("t")).unwrap();
    let entry = entries(&read_json(&status).unwrap()).unwrap()[0].clone();
    let job = Job::new(tmp.path(), &status, 0, &entry);
    assert_eq!(job.name, "ingest-t-1");
    let cmd = agent_command("claude", 3.0);
    let at = |flag: &str| cmd[cmd.iter().position(|c| c == flag).unwrap() + 1].clone();
    assert_eq!(at("--max-budget-usd"), "3");
    assert_eq!(at("--permission-mode"), "dontAsk");
    let allowed = at("--allowedTools");
    assert!(allowed.contains("Bash(merlit ingest mark *)") && allowed.contains("Edit(papers/**)"));
    assert!(job.body.contains("papers/a.pdf") && job.body.contains("index 0"));
    assert!(
        job.body.contains("ingest-t.json 0 --state ... --step ...`") && job.body.contains("merlit ingest mark "),
        "{}",
        job.body
    );
    let rules: Vec<&str> = allowed.split(',').collect();
    for name in ["work", "search", "bibtex"] {
        assert!(rules.contains(&format!("Bash(merlit crossref {name} *)").as_str()));
    }
    assert!(rules.contains(&"Bash(merlit ocr *)") && !allowed.contains("python"));
    assert!(rules.contains(&"WebFetch(domain:doi.org)") && !rules.contains(&"WebFetch(domain:api.crossref.org)"));
    assert!(at("--append-system-prompt").contains("merlit crossref bibtex *"));
    assert_eq!(
        agent_command("claude", 2.5)
            [agent_command("claude", 2.5).iter().position(|c| c == "--max-budget-usd").unwrap() + 1],
        "2.5"
    );
}

// test_the_skill_runs_crossref_as_the_rules_allow (and the new commands)
#[test]
fn the_skill_runs_its_commands_as_the_rules_allow() {
    // the skill is a template of the Data root (templates/data-root/), embedded in the binary
    let skill = crate::data::TEMPLATES.iter().find(|(path, _)| *path == SKILL).expect("the skill is a template").1;
    let prefixes: Vec<&str> = BASH_RULES
        .iter()
        .filter(|r| r.contains("merlit crossref"))
        .map(|r| &r["Bash(".len()..r.len() - "*)".len()])
        .collect();
    assert_eq!(prefixes.len(), 3);
    for prefix in prefixes {
        assert!(skill.contains(prefix), "{prefix}");
    }
    for command in ["merlit ingest scan", "merlit ocr ", "merlit ingest mark ", "merlit ingest duplicate "] {
        assert!(skill.contains(command), "{command}");
    }
    assert!(
        !skill.contains("api.crossref.org")
            && !skill.contains("mistral-ocr.py")
            && !skill.contains("scan.py")
            && !skill.contains("ingest.py")
    );
}

// test_duplicate_moves_out
// scenario: ingest-runs/Duplicate folder moves out
#[test]
fn duplicate_moves_out() {
    let tmp = repo("store");
    let d = tmp.path().join("papers").join("2024_New_a");
    std::fs::create_dir_all(d.join("not_to_use")).unwrap();
    std::fs::write(d.join("not_to_use").join("2024_New_a.pdf"), b"pdf").unwrap();
    assert_eq!(
        duplicate(tmp.path(), "2024_New_a").unwrap(),
        crate::dataroot::state_path(tmp.path(), DUPLICATES_DIR).join("2024_New_a")
    );
    assert!(!d.exists());
    assert_eq!(duplicate(tmp.path(), "2024_New_a").unwrap_err(), "no paper folder 2024_New_a");
}

// scenario: ingest-runs/Path-like names are refused
#[test]
fn duplicate_takes_only_a_plain_folder_name() {
    for good in ["2024_New_a", "a.b", "x y"] {
        assert!(plain_folder(good), "{good}");
    }
    for bad in ["", ".", "..", "../x", "a/b", "a\\b", "/abs", "C:\\x", "papers/../.."] {
        assert!(!plain_folder(bad), "{bad}");
    }
    let tmp = repo("plain");
    let outside = tmp.path().join("victim");
    std::fs::create_dir_all(outside.join("not_to_use")).unwrap();
    assert_eq!(duplicate(tmp.path(), "../victim").unwrap_err(), not_plain("../victim"));
    assert!(outside.is_dir());
}

#[test]
fn an_early_return_after_the_spawn_kills_the_agent() {
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("ping");
        c.args(["-n", "60", "127.0.0.1"]);
        c
    } else {
        let mut c = Command::new("sleep");
        c.arg("60");
        c
    };
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    let started = Instant::now();
    {
        // an error (`?`) or a panic between the spawn and the agent's end drops the guard armed
        let _agent = KillOnDrop { child: &mut child, armed: true };
    }
    assert!(child.try_wait().unwrap().is_some(), "the agent still runs");
    assert!(started.elapsed() < Duration::from_secs(30));
    // a disarmed guard (the agent ended on its own) kills nothing
    let mut done = Command::new(if cfg!(windows) { "cmd" } else { "true" });
    if cfg!(windows) {
        done.args(["/C", "exit 0"]);
    }
    let mut done = done.stdout(Stdio::null()).spawn().unwrap();
    let status = done.wait().unwrap();
    drop(KillOnDrop { child: &mut done, armed: false });
    assert!(status.success());
}

// test_scan_json
#[test]
fn the_scan_json() {
    let tmp = repo("scanjson");
    let data = scan_json(tmp.path(), &[], DEFAULT_RATE, &mut Vec::new());
    let pdfs: Vec<String> = data.get("papers").unwrap().as_arr().unwrap().iter().map(|r| text_of(r, "pdf")).collect();
    assert_eq!(pdfs, ["papers/a.pdf", "papers/b.pdf", "papers/c.pdf"]);
    let folders: Vec<String> =
        data.get("supplements").unwrap().as_arr().unwrap().iter().map(|r| text_of(r, "folder")).collect();
    assert_eq!(folders, ["2020_Old_paper"]);
    let keys: Vec<&str> = match &data.get("papers").unwrap().as_arr().unwrap()[0] {
        Value::Obj(items) => items.iter().map(|(k, _)| k.as_str()).collect(),
        _ => unreachable!(),
    };
    assert_eq!(keys, ["pdf", "folder", "name", "pages", "mib", "usd", "note", "duplicates"]);
    let keys: Vec<&str> = match &data {
        Value::Obj(items) => items.iter().map(|(k, _)| k.as_str()).collect(),
        _ => unreachable!(),
    };
    assert_eq!(keys, ["rate", "unchecked", "papers", "supplements", "backfill"]);
}

const FOLDER: &str = "2020_Gao_Kinetic_Model_PFAS_Electron_Beam";
const TITLE: &str = "Kinetic Model of Perfluoroalkyl Substances Removal via Electron Beam Irradiation";

fn add_card(papers: &Path, folder: &str, key: &str, title: &str) {
    let d = papers.join(folder);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("card.md"), format!("---\nkey: {key}\ntitle: \"{title}\"\ndoi:       # none\n---\n"))
        .unwrap();
}

// test_dedup.py: test_scan_flags_duplicates_against_base_and_each_other
// scenario: ingest-runs/Duplicate of a card is flagged
// scenario: ingest-runs/Identical loose PDFs are flagged
// scenario: ingest-runs/Copy of a stored PDF is flagged
#[test]
fn the_scan_flags_duplicates_against_the_base_and_each_other() {
    let tmp = Scratch::new("scandup");
    let papers = tmp.path().join("papers");
    add_card(&papers, FOLDER, "Gao_2020", TITLE);
    std::fs::write(papers.join("a.pdf"), minimal_pdf(&["nothing known here twin"])).unwrap();
    std::fs::write(papers.join("b.pdf"), minimal_pdf(&["nothing known here twin"])).unwrap();
    std::fs::write(papers.join("gao.pdf"), minimal_pdf(&[TITLE])).unwrap();
    std::fs::write(papers.join("new.pdf"), minimal_pdf(&["nothing known here new"])).unwrap();
    let data = scan_json(tmp.path(), &[], DEFAULT_RATE, &mut Vec::new());
    let row = |name: &str| {
        data.get("papers").unwrap().as_arr().unwrap().iter().find(|r| text_of(r, "name") == name).unwrap().clone()
    };
    let dups = |name: &str| row(name).get("duplicates").unwrap().dumps();
    assert_eq!(dups("gao.pdf"), format!("[\"likely Gao_2020 ({FOLDER}): same title on page 1\"]"));
    assert!(text_of(&row("gao.pdf"), "note").contains("DUPLICATE? likely Gao_2020"));
    assert_eq!(dups("b.pdf"), "[\"identical file to a.pdf\"]");
    assert_eq!(dups("a.pdf"), "[]");
    assert_eq!(dups("new.pdf"), "[]");
    // a loose PDF identical to a paper's not_to_use/ PDF is flagged
    let kept = papers.join(FOLDER).join("not_to_use");
    std::fs::create_dir_all(&kept).unwrap();
    std::fs::write(kept.join("kept.pdf"), minimal_pdf(&["nothing known here new"])).unwrap();
    let data = scan_json(tmp.path(), &[], DEFAULT_RATE, &mut Vec::new());
    let new =
        data.get("papers").unwrap().as_arr().unwrap().iter().find(|r| text_of(r, "name") == "new.pdf").unwrap().clone();
    assert_eq!(new.get("duplicates").unwrap().dumps(), format!("[\"identical to the stored PDF of {FOLDER}\"]"));
    assert_eq!(row("a.pdf").get("pages"), Some(&Value::Int(1)));
}

// test_dedup.py: test_scan_says_when_a_check_could_not_run
// scenario: ingest-runs/Unchecked PDF is reported
#[test]
fn the_scan_says_when_a_check_could_not_run() {
    let tmp = Scratch::new("scanno");
    let papers = tmp.path().join("papers");
    add_card(&papers, FOLDER, "Gao_2020", TITLE);
    std::fs::write(papers.join("x.pdf"), b"%PDF-1.7 x").unwrap();
    let mut out = Vec::new();
    scan(tmp.path(), &[], DEFAULT_RATE, false, &mut out, &mut Vec::new());
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains("Not checked: DOI and title not compared (unreadable PDF"), "{out}");
}

// test_ingest.py: test_scan_lists_loose_pdfs_in_papers, test_scan_backfill_lists_folders_without_card
// scenario: ingest-runs/Loose PDFs and backfill folders are listed
#[test]
fn the_scan_lists_loose_pdfs_and_folders_to_backfill() {
    let tmp = Scratch::new("loose");
    let papers = tmp.path().join("papers");
    let new = papers.join("2098_Newauthor_ingested_paper");
    std::fs::create_dir_all(&new).unwrap();
    std::fs::write(papers.join("loose.pdf"), b"%PDF-1.4\n").unwrap();
    std::fs::write(new.join("inside.pdf"), b"%PDF-1.4\n").unwrap();
    let names = |v: Vec<PathBuf>| v.iter().map(|p| name_of(p)).collect::<Vec<_>>();
    assert_eq!(names(loose_pdfs(tmp.path(), &[], &mut Vec::new())), ["loose.pdf"]);
    assert_eq!(names(loose_pdfs(tmp.path(), &strs(&["papers/loose.pdf"]), &mut Vec::new())), ["loose.pdf"]);
    let mut warn = Vec::new();
    assert!(loose_pdfs(tmp.path(), &strs(&["papers/missing.pdf"]), &mut warn).is_empty());
    assert_eq!(String::from_utf8(warn).unwrap(), "warning: not a PDF: papers/missing.pdf\n");
    assert!(needs_backfill(tmp.path()).is_empty());
    std::fs::write(new.join("2098_Newauthor_ingested_paper.lite.md"), "<!-- page 1 -->\n\nx\n").unwrap();
    assert_eq!(names(needs_backfill(tmp.path())), ["2098_Newauthor_ingested_paper"]);
}

// test_ingest.py: test_scan_lists_si_separately
// scenario: ingest-runs/Supplements are listed apart
#[test]
fn the_scan_lists_supplements_separately() {
    let tmp = Scratch::new("si");
    let papers = tmp.path().join("papers");
    let folder = papers.join("2099_Testauthor_synthetic_paper");
    std::fs::create_dir_all(folder.join("not_to_use")).unwrap();
    std::fs::write(folder.join("card.md"), "---\nkey: T_2099\ntitle: \"x\"\n---\n").unwrap();
    std::fs::write(folder.join("supplement.pdf"), b"%PDF-1.4\n").unwrap();
    std::fs::write(folder.join("not_to_use").join("main.pdf"), b"%PDF-1.4\n").unwrap();
    std::fs::write(papers.join("loose.pdf"), b"%PDF-1.4\n").unwrap();
    let names = |v: Vec<PathBuf>| v.iter().map(|p| name_of(p)).collect::<Vec<_>>();
    assert_eq!(names(loose_pdfs(tmp.path(), &[], &mut Vec::new())), ["loose.pdf"]);
    assert_eq!(names(si_pdfs(tmp.path(), &[], &mut Vec::new())), ["supplement.pdf"]);
    let target = strs(&["papers/2099_Testauthor_synthetic_paper/supplement.pdf"]);
    assert_eq!(names(si_pdfs(tmp.path(), &target, &mut Vec::new())), ["supplement.pdf"]);
    assert!(loose_pdfs(tmp.path(), &target, &mut Vec::new()).is_empty());
    let mut out = Vec::new();
    scan(tmp.path(), &[], DEFAULT_RATE, false, &mut out, &mut Vec::new());
    let out = String::from_utf8(out).unwrap();
    let at = |s: &str| out.find(s).unwrap_or_else(|| panic!("{s} not in {out}"));
    assert!(
        at("Loose papers") < at("loose.pdf")
            && at("loose.pdf") < at("Supplements")
            && at("Supplements") < at("supplement.pdf")
    );
    assert!(out.split("Supplements").nth(1).unwrap().contains("USD"));
    assert!(out.contains("| # | Folder | PDF | Pages | MiB | USD | Note |\n|---|---|---|---|---|---|---|\n"), "{out}");
}

#[test]
fn numbers_print_as_python_did() {
    assert_eq!(fmt_g(4.0), "4");
    assert_eq!(fmt_g(2.5), "2.5");
    assert_eq!(fmt_g(0.0001), "0.0001");
    assert_eq!(fmt_g(1e-05), "1e-05");
    assert_eq!(fmt_g(1234567.0), "1.23457e+06");
    assert_eq!(round_to(0.05, 1), 0.1);
    assert_eq!(round_to(0.004, 3), 0.004);
}
