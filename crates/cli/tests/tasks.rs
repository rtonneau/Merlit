//! `literarthur tasks`: tests/test_tasks.py ported one for one (ticket 24). Each test runs in a
//! throwaway git repository holding the fixture base and two queued tasks (`a`, `b`); the agent is
//! never a real `claude`: a [`Fake`] stands in for it (or a stub script, for the process tests).
//!
//! Python test → cargo test (same name without `test_`, unless named here; parametrised cases are
//! looped in one test):
//! - test_agent_command_scopes_tools_and_web, test_agent_command_isolation_flags,
//!   test_bash_rules_exclude_dangerous_scripts, test_bash_rules_include_the_checks_and_ocr_only_for_ocr_tasks,
//!   test_a_crossref_web_entry_grants_the_shared_client_not_webfetch, test_glob_match (`glob_match_cases`),
//!   test_agent_prompt_lists_shell_commands_and_issue_form, test_duration_format,
//!   test_cited_keys_skips_code_and_repeats, test_check_paper_done_accepts_only_plain_folder_names,
//!   test_list_items_keep_inner_quotes → the core's `tasks::tests` (crates/core/src/tasks/tests.rs)
//! - test_tag_table_keeps_file_order_and_descriptions → `check.rs` `tag_table_keeps_file_order`
//!   and `tag_table_keeps_file_order_and_descriptions` here
//! - test_run_agent_new_process_group_on_windows → `run_agent_runs_a_cmd_shim_in_its_own_group`
//!   (the flag itself is checked by reading the code: `proc::own_group`)
//! - test_kill_tree_uses_taskkill_on_windows → `run_agent_timeout_kills_the_process_tree` (the
//!   tree is killed through `ingest::kill_tree`, taskkill /T on Windows)
//! - test_run_agent_kills_the_tree_when_waiting_is_interrupted[KeyboardInterrupt] →
//!   tests/tasks_interrupt.rs (a process of its own: the Ctrl-C flag is global); [RuntimeError] has
//!   no counterpart (a failed wait cannot be provoked from outside)
//! - test_pdf_page_count_with_pypdfium2 → `pdf_page_count_reads_the_page_tree` (hayro replaces pypdfium2)
//! - test_a_check_that_cannot_run_is_a_tooling_error_and_files_nothing[2 cases] → one case: the
//!   check runs in-process now, so the failing check is a hook that fails
//!
//! Tests with no Python counterpart (behaviour tasks.py did not have): the panics of the in-process
//! check and regeneration (`a_panic_*`), the task whose status cannot be set
//! (`a_task_whose_status_the_launcher_cannot_set_is_skipped`), out-of-range `--max-budget-usd` and
//! `--timeout` (`a_budget_or_timeout_out_of_range_is_refused`), the build id
//! (`the_version_names_the_build`), and accept refusing a batch with no report (in
//! `a_batch_cut_short_before_its_report_is_read_from_its_tip`).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use literarthur_cli::issue::NewIssue;
use literarthur_cli::tasks::{self, accept, generate, proc, run, Fault, Hooks, Refusal};
use literarthur_core::check::Failure;
use literarthur_core::frontmatter::{self, Value};
use literarthur_core::tasks::{allowed_tools, records_task_name, Task, CROSSREF_RULES, NEW_DONE, OCR_RULE};

const PAPER: &str = "2099_Testauthor_synthetic_paper";
const DATE: &str = "2026-03-04";
const LITE: &str = "papers/2099_Testauthor_synthetic_paper/2099_Testauthor_synthetic_paper.lite.md";
const CARD: &str = "papers/2099_Testauthor_synthetic_paper/card.md";
const GEN_PAPER: &str = "papers/2099_Testauthor_synthetic_paper";
const SECOND: &str = "2099_Second_synthetic_paper";
const PAGE: &str = "synthesis/flash_test-question.md";
const RECORDS: &str = "schema_version: 2\nrecords:\n  - id: Testauthor_2099#finding-1\n    type: finding\n    page: 2\n    statement: \"The fixture paper reports nothing.\"\n";
const UNSAFE: &str = "Smith & Jones 2020";
const OUTCOMES: [&str; 4] = ["created", "exists", "skipped", "issue filed"];

fn verified() -> String {
    format!("{RECORDS}    verified: {{date: 2026-11-24, page: 2}}\n")
}

fn exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_literarthur"))
}

fn source_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap().to_path_buf()
}

fn fixture() -> PathBuf {
    source_root().join("tests").join("fixture")
}

fn task_text(ocr_pages: u64, status: &str, body: &str, done: &str) -> String {
    format!("---\nstatus: {status}\npaper: {PAPER}\nallowed: [notes/*.md, papers/{PAPER}/card.md]\ndone: [{done}]\nocr_pages: {ocr_pages}\n---\n{body}\n")
}

fn queued(ocr_pages: u64) -> String {
    task_text(ocr_pages, "queued", "Write a note.", "exit 0")
}

fn with_status(status: &str) -> String {
    task_text(0, status, "Write a note.", "exit 0")
}

fn with_done(done: &str) -> String {
    task_text(0, "queued", "Write a note.", done)
}

/// `git -C root args`, which must succeed: its output, stripped.
fn g(root: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(root).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let dest = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &dest);
        } else {
            std::fs::copy(e.path(), dest).unwrap();
        }
    }
}

fn write(root: &Path, rel: &str, text: &str) {
    let f = root.join(rel);
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    std::fs::write(f, text).unwrap();
}

fn read(path: &Path) -> String {
    String::from_utf8(std::fs::read(path).unwrap()).unwrap()
}

fn remove(path: &Path) {
    if path.is_dir() {
        std::fs::remove_dir_all(path).unwrap();
    } else {
        std::fs::remove_file(path).unwrap();
    }
}

static N: AtomicUsize = AtomicUsize::new(0);

/// A fresh temp folder, removed when dropped.
struct Temp(PathBuf);

impl Temp {
    fn new(kind: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("la-tasks-{kind}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A throwaway git repo holding the fixture base and two queued tasks (a, b).
struct Repo {
    _tmp: Temp,
    root: PathBuf,
}

impl Drop for Repo {
    fn drop(&mut self) {
        // its batch worktrees live in the state folder, not under the temp dir
        if let Ok(state) = literarthur_cli::dataroot::state_root(&self.root) {
            let _ = std::fs::remove_dir_all(state);
        }
    }
}

impl std::ops::Deref for Repo {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.root
    }
}

fn repo() -> Repo {
    let tmp = Temp::new("repo");
    let root = tmp.0.join("base");
    copy_dir(&fixture(), &root);
    // these tests are about tasks, not the supplement: the fixture paper without its SI and SI correction
    remove(&root.join(GEN_PAPER).join(format!("{PAPER}.si.lite.md")));
    remove(&root.join(GEN_PAPER).join("assets").join("ocr.si.json"));
    let corrections = root.join(GEN_PAPER).join("corrections.yaml");
    let text = read(&corrections);
    std::fs::write(&corrections, format!("{}\n", text.split("\n\n- wrong").next().unwrap())).unwrap();
    remove(&root.join("tasks").join("example_task.md"));
    write(&root, "tasks/a.md", &queued(0));
    write(&root, "tasks/b.md", &queued(0));
    write(&root, ".gitignore", ".scratch/\n");
    write(&root, ".gitattributes", "* text=auto eol=lf\n");
    g(&root, &["init", "-q", "-b", "main"]);
    for (k, v) in [("user.name", "t"), ("user.email", "t@example.com"), ("core.autocrlf", "false")] {
        g(&root, &["config", k, v]);
    }
    g(&root, &["add", "-A"]);
    g(&root, &["commit", "-q", "-m", "init"]);
    Repo { _tmp: tmp, root }
}

fn worktree(root: &Path) -> PathBuf {
    run::worktree(root, DATE)
}

/// `literarthur check` errors, minus the fixture's synthetic ocr.json, which is only exempt under tests/fixture/.
fn base_errors(root: &Path) -> Vec<Failure> {
    literarthur_cli::check::check(root).errors.into_iter().filter(|e| !e.message.contains("ocr.json tracked")).collect()
}

fn base_messages(root: &Path) -> Vec<String> {
    base_errors(root).into_iter().map(|e| e.message).collect()
}

fn issue_errors(root: &Path) -> Vec<String> {
    literarthur_cli::check::check(root).errors.into_iter().filter(|e| e.kind == "issue").map(|e| e.message).collect()
}

fn fm_of(path: &Path) -> frontmatter::Frontmatter {
    frontmatter::parse_check(&read(path)).unwrap()
}

fn status_of(path: &Path) -> String {
    frontmatter::py_get(&fm_of(path), "status")
}

fn task_status(root: &Path, name: &str) -> String {
    status_of(&root.join("tasks").join(format!("{name}.md")))
}

/// Issue files of the worktree that the fixture does not have.
fn new_issues(wt: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(wt.join("issues"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().unwrap().to_string_lossy().into_owned();
            n.ends_with(".md") && n != "README.md" && n != "example_issue.md"
        })
        .collect();
    found.sort();
    found
}

fn commit_subjects(root: &Path) -> Vec<String> {
    g(root, &["log", "--format=%s", &format!("main..batch/{DATE}")]).lines().map(str::to_string).collect()
}

fn report_of(wt: &Path) -> String {
    read(&wt.join("tasks").join("reports").join(format!("{DATE}.md")))
}

fn edit_card(root: &Path, old: &str, new: &str) {
    let f = root.join(CARD);
    let text = read(&f);
    assert!(text.contains(old), "{old:?} not in the card");
    std::fs::write(f, text.replacen(old, new, 1)).unwrap();
}

fn listing(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(root.join("tasks"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".md"))
        .collect();
    names.sort();
    names
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

// ---- the fake agent and steps -----------------------------------------------------------

type AgentFn = Box<dyn FnMut(&Task, &Path) -> (i32, String)>;
type CheckFn = Box<dyn FnMut(&Path) -> Result<Vec<Failure>, Fault>>;
type ShellFn = Box<dyn FnMut(&str, &Path, u64) -> Result<(i32, String), Fault>>;
type CommitFn = Box<dyn FnMut(&Path, &str, bool) -> Result<String, Fault>>;
type RegenFn = Box<dyn FnMut(&Path) -> Result<(), Fault>>;

/// The hooks of a batch with the agent replaced; the check is [`base_errors`] unless replaced.
struct Fake {
    exe: PathBuf,
    agent: AgentFn,
    check: Option<CheckFn>,
    shell: Option<ShellFn>,
    commit: Option<CommitFn>,
    regen: Option<RegenFn>,
    budgets: Vec<f64>,
}

impl Fake {
    fn new(agent: impl FnMut(&Task, &Path) -> (i32, String) + 'static) -> Fake {
        Fake { exe: exe(), agent: Box::new(agent), check: None, shell: None, commit: None, regen: None, budgets: Vec::new() }
    }

    /// An agent that does nothing and succeeds.
    fn idle() -> Fake {
        Fake::new(|_, _| (0, "ok".into()))
    }
}

impl Hooks for Fake {
    fn exe(&self) -> &Path {
        &self.exe
    }

    fn run_agent(&mut self, task: &Task, cwd: &Path, _timeout: u64, _log: &Path, budget: f64, _day: &str) -> Result<(i32, String), Fault> {
        self.budgets.push(budget);
        Ok((self.agent)(task, cwd))
    }

    fn check_errors(&mut self, root: &Path) -> Result<Vec<Failure>, Fault> {
        match &mut self.check {
            Some(f) => f(root),
            None => Ok(base_errors(root)),
        }
    }

    fn run_shell(&mut self, command: &str, cwd: &Path, timeout: u64) -> Result<(i32, String), Fault> {
        match &mut self.shell {
            Some(f) => f(command, cwd, timeout),
            None => proc::run_shell(command, cwd, timeout, &self.exe),
        }
    }

    fn commit_all(&mut self, wt: &Path, message: &str, verify: bool) -> Result<String, Fault> {
        match &mut self.commit {
            Some(f) => f(wt, message, verify),
            None => run::default_commit_all(wt, message, verify),
        }
    }

    fn regenerate(&mut self, root: &Path) -> Result<(), Fault> {
        match &mut self.regen {
            Some(f) => f(root),
            None => run::default_regenerate(root),
        }
    }
}

type Calls = Rc<RefCell<Vec<(String, PathBuf, String)>>>;

/// The `agent` fixture: records (task name, cwd, body), writes notes/<name>.md, succeeds.
fn agent() -> (Fake, Calls) {
    let calls: Calls = Rc::default();
    let seen = calls.clone();
    let fake = Fake::new(move |task, cwd| {
        seen.borrow_mut().push((task.name.clone(), cwd.to_path_buf(), task.body.clone()));
        write(cwd, &format!("notes/{}.md", task.name), &format!("note by {}\n", task.name));
        (0, "ok".into())
    });
    (fake, calls)
}

fn names(calls: &Calls) -> Vec<String> {
    calls.borrow().iter().map(|c| c.0.clone()).collect()
}

type Step = Box<dyn Fn(&Path)>;

/// Every task writes notes/<name>.md, then `per_task[name](cwd)` does the rest.
fn doing(per_task: Vec<(&'static str, Step)>) -> Fake {
    Fake::new(move |task, cwd| {
        write(cwd, &format!("notes/{}.md", task.name), &format!("note by {}\n", task.name));
        if let Some((_, f)) = per_task.iter().find(|(n, _)| *n == task.name) {
            f(cwd);
        }
        (0, "ok".into())
    })
}

fn options(ocr_cap: i64, date: &str) -> run::Options {
    run::Options { ocr_cap, date: Some(date.into()), ..run::Options::default() }
}

/// `run` on the batch of DATE: (exit code, output).
fn run_batch(root: &Path, o: &run::Options, hooks: &mut dyn Hooks) -> (u8, String) {
    let mut out = Vec::new();
    let rc = run::run(root, o, hooks, &mut out).unwrap();
    (rc, String::from_utf8(out).unwrap())
}

fn run_at(root: &Path, hooks: &mut dyn Hooks) -> u8 {
    run_batch(root, &options(0, DATE), hooks).0
}

fn file_issue(root: &Path, task: &str, title: &str, body: &str) {
    let new = NewIssue { paper: PAPER, task: Some(task), title, body, severity: "error", today: Some(DATE) };
    literarthur_cli::issue::file(root, &new).unwrap();
}

/// `literarthur tasks <verb> ...` through the library, printed as the command prints: (exit code, stdout, stderr).
fn cli(root: &Path, args: &[&str], hooks: &mut dyn Hooks) -> (u8, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let rest: Vec<String> = args[1..].iter().map(|s| s.to_string()).collect();
    let result: Result<u8, Refusal> = match args[0] {
        "list" => Ok(tasks::list(root, &mut out)),
        "accept" => accept::accept(root, &rest[0], &rest[1..], hooks, &mut out),
        "reject" => accept::reject(root, &rest[0], &rest[1..], hooks, &mut out),
        "generate" => {
            let issues = rest.iter().any(|a| a == "--issues");
            let issue = rest.iter().position(|a| a == "--issue").map(|i| rest[i + 1].clone());
            generate::generate(root, issues, issue.as_deref(), hooks, &mut out, &mut err)
        }
        "backfill" => {
            let papers: Vec<String> = rest.iter().enumerate().filter(|(i, _)| *i > 0 && rest[i - 1] == "--paper").map(|(_, p)| p.clone()).collect();
            generate::backfill(root, &rest[0], &papers, &mut out).map_err(Refusal::from)
        }
        "figures-tag" => {
            let papers: Vec<String> = rest.iter().enumerate().filter(|(i, _)| *i > 0 && rest[i - 1] == "--paper").map(|(_, p)| p.clone()).collect();
            generate::figures_tag(root, &papers, &mut out).map(|()| 0).map_err(Refusal::from)
        }
        "figures-digitise" => {
            let papers: Vec<String> = rest.iter().enumerate().filter(|(i, _)| *i > 0 && rest[i - 1] == "--paper").map(|(_, p)| p.clone()).collect();
            generate::figures_digitise(root, &papers, &mut out).map(|()| 0).map_err(Refusal::from)
        }
        other => panic!("no verb {other}"),
    };
    let code = tasks::finish(result, &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

/// `cli` with idle hooks (the regeneration and check real).
fn cli0(root: &Path, args: &[&str]) -> (u8, String) {
    let (code, out, _) = cli(root, args, &mut Fake::idle());
    (code, out)
}

// ---- list and run -----------------------------------------------------------------------

#[test]
fn list_prints_status_paper_and_ocr_pages() {
    let repo = repo();
    write(&repo, "tasks/c.md", &task_text(7, "done", "Write a note.", "exit 0"));
    let (code, out) = cli0(&repo, &["list"]);
    assert_eq!(code, 0);
    let lines: Vec<Vec<&str>> = out.lines().map(|l| l.split_whitespace().collect()).collect();
    assert_eq!(lines[0], ["task", "status", "ocr_pages", "paper"]);
    assert_eq!(lines[1], ["a", "queued", "0", PAPER]);
    assert_eq!(lines[3], ["c", "done", "7", PAPER]);
}

#[test]
fn run_one_commit_per_task_with_trailer_and_regenerated_files() {
    let repo = repo();
    let calls: Calls = Rc::default();
    let seen = calls.clone();
    let mut fake = Fake::new(move |task, cwd| {
        seen.borrow_mut().push((task.name.clone(), cwd.to_path_buf(), task.body.clone()));
        let card = cwd.join(CARD);
        let text = read(&card);
        std::fs::write(&card, text.replacen("title:", &format!("title: Edited by {} ", task.name), 1)).unwrap();
        (0, "ok".into())
    });
    let before = g(&repo, &["rev-parse", "HEAD"]);
    assert_eq!(run_at(&repo, &mut fake), 0);
    let wt = worktree(&repo);
    assert_eq!(names(&calls), ["a", "b"]);
    assert!(calls.borrow().iter().all(|c| c.1 == wt));
    assert_eq!(calls.borrow()[0].2, "Write a note.");
    let log = g(&repo, &["log", "--format=%s%n%b%x00", &format!("main..batch/{DATE}")]);
    let entries: Vec<&str> = log.split('\0').collect();
    let subjects: Vec<&str> = entries.iter().map(|e| e.trim()).filter(|e| !e.is_empty()).map(|e| e.lines().next().unwrap()).collect();
    assert_eq!(subjects, [format!("report: batch {DATE}"), "task: b (done)".into(), "task: a (done)".into()]);
    assert!(entries[2].contains("Task: tasks/a.md") && entries[1].contains("Task: tasks/b.md"));
    for name in ["a", "b"] {
        assert_eq!(task_status(&wt, name), "done");
    }
    let files = g(&repo, &["show", "--name-only", "--format=", &format!("batch/{DATE}~1")]);
    for f in ["tasks/b.md", "INDEX.md", "library.bib", CARD] {
        assert!(files.lines().any(|l| l == f), "{f} not in {files}");
    }
    assert!(read(&wt.join("INDEX.md")).contains("Edited by b"));
    assert_eq!(base_messages(&wt), Vec::<String>::new());
    assert_eq!(g(&repo, &["rev-parse", "HEAD"]), before);
    assert_eq!(g(&repo, &["status", "--porcelain"]), "");
    assert_eq!(task_status(&repo, "a"), "queued");
}

#[test]
fn running_is_written_before_the_agent_call() {
    let repo = repo();
    let seen: Rc<RefCell<Vec<String>>> = Rc::default();
    let s = seen.clone();
    let mut fake = Fake::new(move |task, cwd| {
        s.borrow_mut().push(task_status(cwd, &task.name));
        (0, String::new())
    });
    run_at(&repo, &mut fake);
    assert_eq!(*seen.borrow(), ["running", "running"]);
}

#[test]
fn ocr_cap_skips_tasks_that_would_pass_it() {
    let repo = repo();
    for (name, pages) in [("a", 5), ("b", 10), ("c", 3)] {
        write(&repo, &format!("tasks/{name}.md"), &queued(pages));
    }
    g(&repo, &["add", "-A"]);
    g(&repo, &["commit", "-q", "-m", "ocr tasks"]);
    let (mut fake, calls) = agent();
    assert_eq!(run_batch(&repo, &options(8, DATE), &mut fake).0, 0);
    let wt = worktree(&repo);
    assert_eq!(names(&calls), ["a", "c"]); // b (5 + 10 > 8) is skipped, c (5 + 3 <= 8) still fits
    assert_eq!(["a", "b", "c"].map(|n| task_status(&wt, n)), ["done", "queued", "done"]);
    let report = report_of(&wt);
    assert!(report.contains("OCR pages: 8 spent, cap 8"));
    assert!(report.contains("| b | ") && report.contains("skipped: 5 + 10 OCR pages would pass the cap of 8"));
}

#[test]
fn default_cap_is_zero() {
    let repo = repo();
    write(&repo, "tasks/a.md", &queued(1));
    g(&repo, &["commit", "-qam", "a needs ocr"]);
    let (mut fake, calls) = agent();
    run_batch(&repo, &run::Options { date: Some(DATE.into()), ..run::Options::default() }, &mut fake);
    assert_eq!(names(&calls), ["b"]);
}

#[test]
fn report_lists_status_ocr_pages_and_commit() {
    let repo = repo();
    write(&repo, "tasks/b.md", &queued(4));
    g(&repo, &["commit", "-qam", "b needs ocr"]);
    let (mut fake, _) = agent();
    run_batch(&repo, &options(3, DATE), &mut fake);
    let wt = worktree(&repo);
    let report = report_of(&wt);
    let sha = g(&repo, &["log", "--format=%h", "--grep=^task: a", &format!("batch/{DATE}")]);
    assert!(report.starts_with(&format!("# Batch {DATE}\n")));
    assert!(report.contains(&format!("| a | {PAPER} | done | 0 | {sha} |")), "{report}");
    assert!(report.contains(&format!("| b | {PAPER} | queued | 4 | - | skipped:")));
    assert!(!report.contains('\r'));
    assert_eq!(g(&repo, &["log", "-1", "--format=%s", &format!("batch/{DATE}")]), format!("report: batch {DATE}"));
}

#[test]
fn failed_agent_leaves_no_edits_and_marks_failed() {
    let repo = repo();
    let mut fake = Fake::new(|task, cwd| {
        write(cwd, &format!("notes/{}.md", task.name), "partial\n");
        if task.name == "a" {
            (1, "boom\nit broke".into())
        } else {
            (0, String::new())
        }
    });
    assert_eq!(run_at(&repo, &mut fake), 0);
    let wt = worktree(&repo);
    assert_eq!(task_status(&wt, "a"), "failed");
    assert_eq!(task_status(&wt, "b"), "done");
    assert!(!wt.join("notes/a.md").exists() && wt.join("notes/b.md").exists());
    assert!(g(&repo, &["log", "--format=%B", "--grep=^task: a", &format!("batch/{DATE}")]).contains("Task: tasks/a.md"));
    let report = report_of(&wt);
    assert!(report.contains("| failed |") && report.contains("agent exited 1: it broke"));
    assert_eq!(base_messages(&wt), Vec::<String>::new());
}

#[test]
fn commit_failure_discards_the_task() {
    let repo = repo();
    let (mut fake, _) = agent();
    fake.commit = Some(Box::new(|wt, message, verify| {
        if message.starts_with("task: a (done)") {
            Err(Fault::runtime("hook said no"))
        } else {
            run::default_commit_all(wt, message, verify)
        }
    }));
    run_at(&repo, &mut fake);
    let wt = worktree(&repo);
    assert_eq!(task_status(&wt, "a"), "failed");
    assert!(!wt.join("notes/a.md").exists());
    assert_eq!(task_status(&wt, "b"), "done");
    assert!(report_of(&wt).contains("RuntimeError: hook said no"));
}

#[test]
fn non_queued_tasks_are_left_alone() {
    let repo = repo();
    write(&repo, "tasks/a.md", &with_status("accepted"));
    g(&repo, &["commit", "-qam", "a accepted"]);
    let (mut fake, calls) = agent();
    run_at(&repo, &mut fake);
    assert_eq!(names(&calls), ["b"]);
}

#[test]
fn invalid_queued_task_is_skipped() {
    let repo = repo();
    write(&repo, "tasks/a.md", &queued(0).replace("allowed: [", "x: ["));
    g(&repo, &["commit", "-qam", "a is broken"]);
    let (mut fake, calls) = agent();
    run_at(&repo, &mut fake);
    assert_eq!(names(&calls), ["b"]);
    assert!(report_of(&worktree(&repo)).contains("skipped: invalid task file"));
}

#[test]
fn a_task_whose_status_the_launcher_cannot_set_is_skipped() {
    // not in tasks.py (it ran the agent of the first, then stopped on `no frontmatter`; the second's
    // first `status:` line was rewritten while its last one, the one read, stayed `queued`)
    let repo = repo();
    write(&repo, "tasks/a.md", &queued(0).replace('\n', "\r"));
    write(&repo, "tasks/b.md", &queued(0).replacen("paper:", "status: queued\npaper:", 1));
    write(&repo, "tasks/c.md", &queued(0));
    g(&repo, &["add", "-A"]);
    g(&repo, &["commit", "-qm", "a and b cannot be rewritten"]);
    let (mut fake, calls) = agent();
    assert_eq!(run_at(&repo, &mut fake), 0);
    assert_eq!(names(&calls), ["c"]);
    let report = report_of(&worktree(&repo));
    for name in ["a", "b"] {
        let row = report.lines().find(|l| l.contains(&format!("| {name} |"))).unwrap_or_else(|| panic!("{report}"));
        assert!(row.contains("skipped: invalid task file") && row.contains("the launcher"), "{row}");
    }
}

#[test]
fn no_queued_tasks_makes_no_batch() {
    let repo = repo();
    for n in ["a", "b"] {
        write(&repo, &format!("tasks/{n}.md"), &with_status("done"));
    }
    g(&repo, &["commit", "-qam", "all done"]);
    let (mut fake, calls) = agent();
    let (rc, out) = run_batch(&repo, &options(0, DATE), &mut fake);
    assert_eq!(rc, 0);
    assert!(out.contains("no queued tasks"));
    assert!(!worktree(&repo).exists() && g(&repo, &["branch", "--list", &format!("batch/{DATE}")]).is_empty());
    assert!(calls.borrow().is_empty());
}

#[test]
fn existing_batch_branch_is_refused() {
    let repo = repo();
    let (mut fake, calls) = agent();
    assert_eq!(run_at(&repo, &mut fake), 0);
    calls.borrow_mut().clear();
    let (rc, out) = run_batch(&repo, &options(0, DATE), &mut fake);
    assert_eq!(rc, 1);
    assert!(out.starts_with(&format!("error: batch/{DATE} or {} already exists", worktree(&repo).display())), "{out}");
    assert!(calls.borrow().is_empty());
}

#[test]
fn the_worktree_is_in_the_state_folder_so_no_gitignore_is_needed() {
    let repo = repo();
    write(&repo, ".gitignore", "");
    let (mut fake, _calls) = agent();
    assert_eq!(run_at(&repo, &mut fake), 0);
    assert!(worktree(&repo).is_dir() && !worktree(&repo).starts_with(&repo.root) && !repo.join(".scratch").exists());
}

#[test]
fn bad_arguments() {
    let repo = repo();
    for (date, cap) in [("tomorrow", 0), ("2026-1-1", 0), (DATE, -1)] {
        let (mut fake, calls) = agent();
        assert_eq!(run_batch(&repo, &options(cap, date), &mut fake).0, 2);
        assert!(calls.borrow().is_empty());
    }
    let (_, out) = run_batch(&repo, &options(0, "tomorrow"), &mut Fake::idle());
    assert_eq!(out, "error: --date must be YYYY-MM-DD, got 'tomorrow'\n");
}

#[test]
fn set_status_changes_only_the_status_line() {
    let tmp = Temp::new("status");
    let f = tmp.0.join("t.md");
    let text = task_text(2, "queued", "status: not me\nbody", "exit 0");
    std::fs::write(&f, &text).unwrap();
    tasks::set_status(&f, "running").unwrap();
    assert_eq!(read(&f), text.replacen("status: queued", "status: running", 1));
}

#[test]
fn a_missing_literarthur_is_refused_before_the_batch() {
    // tasks.py's preflight (`literarthur_preflight`): an absent command would fail every task after its agent ran
    let repo = repo();
    let (mut fake, calls) = agent();
    fake.exe = repo.join("no-such-literarthur");
    let (rc, out) = run_batch(&repo, &options(0, DATE), &mut fake);
    assert_eq!(rc, 1);
    assert!(out.contains("cannot run the checks a batch needs") && out.contains("install.ps1"), "{out}");
    assert!(calls.borrow().is_empty() && !worktree(&repo).exists());
}

// ---- the agent process (stub scripts, never a real claude) ---------------------------------

/// A script `name` in `dir` (Windows: `name.cmd` of the `windows` lines; else `name` of the `unix`
/// lines, executable); its path.
fn stub(dir: &Path, name: &str, windows: &[&str], unix: &[&str]) -> PathBuf {
    if cfg!(windows) {
        let p = dir.join(format!("{name}.cmd"));
        std::fs::write(&p, windows.join("\r\n") + "\r\n").unwrap();
        p
    } else {
        let p = dir.join(name);
        std::fs::write(&p, unix.join("\n") + "\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        p
    }
}

fn first_task(root: &Path) -> Task {
    tasks::load_tasks(root).remove(0).0
}

fn agent_cmd(task: &Task, claude: &Path, budget: f64) -> Vec<String> {
    literarthur_core::tasks::agent_command(task, &claude.to_string_lossy(), budget, DATE)
}

#[test]
fn run_agent_passes_body_on_stdin_and_logs_to_a_file() {
    let repo = repo();
    let tmp = Temp::new("agent");
    let claude = stub(&tmp.0, "claude", &["@echo off", "findstr \"^\"", "echo.", "echo agent said hi", "exit /b 3"], &["#!/bin/sh", "cat", "echo", "echo agent said hi", "exit 3"]);
    let log = tmp.0.join("logs").join("a.log");
    let task = first_task(&repo);
    let command = agent_cmd(&task, &claude, 3.0);
    assert_eq!(command[command.iter().position(|c| c == "--max-budget-usd").unwrap() + 1], "3");
    let (rc, out) = proc::run_agent(&command, &task.body, &tmp.0, 60, &log, &exe()).unwrap();
    assert_eq!(rc, 3);
    assert!(out.contains("Write a note.") && out.contains("agent said hi"), "{out:?}");
    assert_eq!(read(&log), out); // stdout and stderr go straight to the log
}

#[test]
fn run_agent_runs_a_cmd_shim_in_its_own_group() {
    // on Windows `claude` is a .cmd shim, started with CREATE_NEW_PROCESS_GROUP (proc::own_group)
    let repo = repo();
    let tmp = Temp::new("group");
    let claude = stub(&tmp.0, "claude", &["@echo off", "echo started", "exit /b 0"], &["#!/bin/sh", "echo started", "exit 0"]);
    let task = first_task(&repo);
    let (rc, out) = proc::run_agent(&agent_cmd(&task, &claude, 2.0), &task.body, &tmp.0, 60, &tmp.0.join("a.log"), &exe()).unwrap();
    assert_eq!((rc, out.trim()), (0, "started"));
}

#[test]
fn run_agent_timeout_kills_the_process_tree() {
    let repo = repo();
    let tmp = Temp::new("timeout");
    let claude = stub(&tmp.0, "claude", &["@echo off", "ping -n 60 127.0.0.1 >NUL"], &["#!/bin/sh", "sleep 60"]);
    let task = first_task(&repo);
    let log = tmp.0.join("a.log");
    let started = std::time::Instant::now();
    let (rc, out) = proc::run_agent(&agent_cmd(&task, &claude, 2.0), &task.body, &tmp.0, 1, &log, &exe()).unwrap();
    assert!(rc == 124 && out.contains("timed out after 1 s"), "{rc} {out:?}");
    assert!(read(&log).contains("timed out after 1 s"));
    assert!(started.elapsed().as_secs() < 30); // the sleeping grandchild did not hold the wait
}

#[test]
fn run_agent_without_claude_reports_instead_of_raising() {
    let repo = repo();
    let tmp = Temp::new("noclaude");
    let task = first_task(&repo);
    let mut command = agent_cmd(&task, Path::new("x"), 2.0);
    command[0] = "no-such-claude-for-literarthur-tests".into();
    let (rc, out) = proc::run_agent(&command, &task.body, &tmp.0, 60, &tmp.0.join("a.log"), &exe()).unwrap();
    assert!(rc == 127 && out.contains("not found"));
}

#[test]
fn run_agent_start_failure_reports_instead_of_raising() {
    let repo = repo();
    let tmp = Temp::new("nostart");
    let bad = tmp.0.join("claude.exe");
    std::fs::write(&bad, "not a program").unwrap(); // on PATH as a file, but it cannot start
    let task = first_task(&repo);
    let (rc, out) = proc::run_agent(&agent_cmd(&task, &bad, 2.0), &task.body, &tmp.0, 60, &tmp.0.join("a.log"), &exe()).unwrap();
    assert!(rc == 126 && out.starts_with("could not start claude: "), "{rc} {out:?}");
}

#[test]
fn run_agent_sets_pythondontwritebytecode() {
    let repo = repo();
    let tmp = Temp::new("env");
    let claude = stub(
        &tmp.0,
        "claude",
        &["@echo off", "echo B=%PYTHONDONTWRITEBYTECODE%", "echo L=%LITERARTHUR_BIN%"],
        &["#!/bin/sh", "echo B=$PYTHONDONTWRITEBYTECODE", "echo L=$LITERARTHUR_BIN"],
    );
    let task = first_task(&repo);
    let (_, out) = proc::run_agent(&agent_cmd(&task, &claude, 2.0), &task.body, &tmp.0, 60, &tmp.0.join("a.log"), &exe()).unwrap();
    assert!(out.contains("B=1"), "{out:?}");
    let shown = out.lines().find_map(|l| l.trim().strip_prefix("L=")).unwrap().to_string();
    assert_eq!(std::fs::canonicalize(shown).unwrap(), std::fs::canonicalize(exe()).unwrap()); // the batch's own binary
}

#[test]
fn queued_check_reads_committed_head() {
    let repo = repo();
    for n in ["a", "b"] {
        let p = repo.join("tasks").join(format!("{n}.md"));
        std::fs::write(&p, read(&p).replace("status: queued", "status: done")).unwrap();
    }
    g(&repo, &["commit", "-qam", "all done"]);
    for n in ["a", "b"] {
        // queued only in the working tree, never committed: no batch
        write(&repo, &format!("tasks/{n}.md"), &queued(0));
    }
    let (mut fake, calls) = agent();
    let (rc, out) = run_batch(&repo, &options(0, DATE), &mut fake);
    assert_eq!(rc, 0);
    assert!(out.contains("no queued tasks") && calls.borrow().is_empty());
    assert_eq!(g(&repo, &["branch", "--list", &format!("batch/{DATE}")]), "");
}

#[test]
fn queued_at_head_runs_even_if_working_tree_says_done() {
    let repo = repo();
    for n in ["a", "b"] {
        write(&repo, &format!("tasks/{n}.md"), &with_status("done")); // uncommitted edit
    }
    let (mut fake, calls) = agent();
    assert_eq!(run_at(&repo, &mut fake), 0);
    assert_eq!(names(&calls), ["a", "b"]);
}

#[test]
fn budget_is_passed_to_the_agent() {
    let repo = repo();
    let mut fake = Fake::new(|_, _| (0, String::new()));
    let o = run::Options { budget: 0.5, ..options(0, DATE) };
    run_batch(&repo, &o, &mut fake);
    assert_eq!(fake.budgets, [0.5, 0.5]);
    // through the command, with a stub agent that records its arguments
    let tmp = Temp::new("budget");
    let args = tmp.0.join("args.txt");
    let shown = args.to_string_lossy().into_owned();
    let claude = stub(&tmp.0, "claude", &["@echo off", &format!("echo %* >> \"{shown}\""), "exit /b 0"], &["#!/bin/sh", &format!("echo \"$@\" >> '{shown}'"), "exit 0"]);
    let out = Command::new(exe())
        .arg("--root")
        .arg(&*repo)
        .args(["tasks", "run", "--date", "2026-03-05", "--max-budget-usd", "7", "--claude"])
        .arg(&claude)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let recorded = read(&args);
    assert_eq!(recorded.matches("--max-budget-usd 7 ").count(), 2, "{recorded}");
    let o = run::Options { budget: 0.0, ..options(0, "2026-03-06") };
    assert_eq!(run_batch(&repo, &o, &mut Fake::idle()), (2, "error: --max-budget-usd must be > 0\n".to_string()));
}

#[test]
fn a_budget_or_timeout_out_of_range_is_refused() {
    let repo = repo();
    let cases = [
        (run::Options { budget: f64::NAN, ..options(0, DATE) }, "error: --max-budget-usd must be a finite number\n"),
        (run::Options { budget: f64::INFINITY, ..options(0, DATE) }, "error: --max-budget-usd must be a finite number\n"),
        (run::Options { budget: f64::NEG_INFINITY, ..options(0, DATE) }, "error: --max-budget-usd must be > 0\n"),
        (run::Options { timeout: u64::MAX, ..options(0, DATE) }, "error: --timeout is too large\n"),
    ];
    for (o, said) in cases {
        let (mut fake, calls) = agent();
        assert_eq!(run_batch(&repo, &o, &mut fake), (2, said.to_string()));
        assert!(calls.borrow().is_empty());
    }
    assert!(!g(&repo, &["branch", "--list", "batch/*"]).contains("batch/"));
    // through the command: its first line names the runner, its version and its path
    for (flag, value, said) in [("--max-budget-usd", "inf", "error: --max-budget-usd must be a finite number"), ("--timeout", "18446744073709551615", "error: --timeout is too large")] {
        let out = Command::new(exe()).arg("--root").arg(&*repo).args(["tasks", "run", "--date", DATE, flag, value]).output().unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert_eq!(out.status.code(), Some(2), "{stdout}");
        let lines: Vec<&str> = stdout.lines().collect();
        assert_eq!(lines, [format!("literarthur {} ({})", literarthur_cli::VERSION, exe().display()).as_str(), said]);
    }
}

#[test]
fn the_version_names_the_build() {
    let out = Command::new(exe()).arg("--version").output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout).trim().to_string();
    assert_eq!(said, format!("literarthur {}", literarthur_cli::VERSION));
    let id = said.strip_prefix(&format!("literarthur {} (build ", env!("CARGO_PKG_VERSION"))).and_then(|s| s.strip_suffix(')')).unwrap();
    assert!(id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit()), "{said}");
}

// ---- guardrail ---------------------------------------------------------------------------

/// Task `name` is failed with its work reset, an issue filed, and the batch left valid.
fn assert_rejected(repo: &Path, name: &str, note_part: &str) -> PathBuf {
    let wt = worktree(repo);
    assert_eq!(task_status(&wt, name), "failed");
    assert!(!wt.join("notes").join(format!("{name}.md")).exists());
    let subjects = commit_subjects(repo);
    assert!(!subjects.contains(&format!("task: {name} (done)")) && subjects.contains(&format!("task: {name} (failed)")), "{subjects:?}");
    let issues = new_issues(&wt);
    assert_eq!(issues.len(), 1, "{issues:?}");
    let fm = fm_of(&issues[0]);
    assert_eq!([frontmatter::py_get(&fm, "status"), frontmatter::py_get(&fm, "paper"), frontmatter::py_get(&fm, "task")], ["open", PAPER, name]);
    assert!(read(&issues[0]).contains(note_part), "{}", read(&issues[0]));
    assert!(report_of(&wt).contains(note_part), "{}", report_of(&wt));
    assert_eq!(base_messages(&wt), Vec::<String>::new());
    wt
}

#[test]
fn stray_path_resets_the_commit_and_files_an_issue() {
    let strays: Vec<Step> = vec![
        Box::new(|wt: &Path| write(wt, "tools/evil.py", "print(1)\n")), // new file outside allowed
        Box::new(|wt: &Path| write(wt, "notes/sub/deep.md", "x\n")),    // `*` does not cross folders
        Box::new(|wt: &Path| remove(&wt.join(LITE))),                   // a deletion counts
        Box::new(|wt: &Path| write(wt, LITE, "changed\n")),             // editing a paper's text
        Box::new(|wt: &Path| write(wt, &format!("{GEN_PAPER}/assets/img.txt"), "x\n")), // only card.md of the paper is allowed
    ];
    for stray in strays {
        let repo = repo();
        let mut fake = doing(vec![("a", stray)]);
        assert_eq!(run_at(&repo, &mut fake), 0);
        let wt = assert_rejected(&repo, "a", "paths outside allowed");
        assert_eq!(task_status(&wt, "b"), "done");
        assert!(wt.join("notes/b.md").exists());
        assert_eq!(read(&wt.join(LITE)), read(&fixture().join(LITE)));
        assert!(!wt.join("tools").exists() && !wt.join("notes/sub").exists());
        assert_eq!(commit_subjects(&repo), [format!("report: batch {DATE}"), "task: b (done)".into(), "task: a (failed)".into()]);
    }
}

#[test]
fn files_the_launcher_and_the_agent_may_write_are_not_strays() {
    let repo = repo();
    let mut fake = doing(vec![(
        "a",
        Box::new(|wt: &Path| {
            let card = wt.join(CARD);
            std::fs::write(&card, read(&card).replacen("title:", "title: New ", 1)).unwrap();
            file_issue(wt, "a", "A doubt", "Body.");
        }),
    )]);
    run_at(&repo, &mut fake);
    let wt = worktree(&repo);
    assert_eq!(task_status(&wt, "a"), "done");
    assert_eq!(new_issues(&wt).len(), 1);
    let changed = g(&repo, &["log", "-1", "--name-only", "--format=", "--grep=^task: a", &format!("batch/{DATE}")]);
    for f in ["tasks/a.md", "INDEX.md", "library.bib", "notes/a.md"] {
        assert!(changed.lines().any(|l| l == f), "{f}");
    }
}

#[test]
fn failing_done_command_resets_the_commit_and_files_an_issue() {
    let repo = repo();
    write(&repo, "tasks/a.md", &with_done("exit 0, exit 1"));
    g(&repo, &["commit", "-qam", "a has a failing done command"]);
    run_at(&repo, &mut doing(vec![]));
    let wt = assert_rejected(&repo, "a", "done command failed (exit 1): exit 1");
    assert_eq!(task_status(&wt, "b"), "done");
}

#[test]
fn done_commands_run_in_the_worktree_after_the_commit() {
    let repo = repo();
    remove(&repo.join("tasks/b.md"));
    // the probe: notes/a.md is already committed, and nothing is left to commit
    write(&repo, "tasks/a.md", &with_done("git ls-files --error-unmatch notes/a.md && git diff --quiet HEAD"));
    g(&repo, &["add", "-A"]);
    g(&repo, &["commit", "-qm", "probe"]);
    run_at(&repo, &mut doing(vec![]));
    assert_eq!(task_status(&worktree(&repo), "a"), "done", "{}", report_of(&worktree(&repo)));
}

fn broken_issue(wt: &Path) {
    // an allowed path that the check rejects: an issue with no body
    write(wt, "issues/2026-03-04_broken.md", &format!("---\nstatus: open\npaper: {PAPER}\n---\n"));
}

#[test]
fn failing_check_resets_the_commit_and_files_an_issue() {
    let repo = repo();
    run_at(&repo, &mut doing(vec![("a", Box::new(broken_issue))]));
    let wt = worktree(&repo);
    assert_eq!(task_status(&wt, "a"), "failed");
    assert!(!wt.join("notes/a.md").exists());
    assert!(!wt.join("issues/2026-03-04_broken.md").exists()); // reset with the commit
    let issues = new_issues(&wt);
    assert!(issues.len() == 1 && read(&issues[0]).contains("literarthur check failed"));
    assert!(report_of(&wt).contains("literarthur check failed") && report_of(&wt).contains("empty body"));
    assert_eq!(base_messages(&wt), Vec::<String>::new());
    assert_eq!(task_status(&wt, "b"), "done");
}

#[test]
fn check_runs_after_the_done_commands() {
    let repo = repo();
    remove(&repo.join("tasks/b.md"));
    g(&repo, &["commit", "-qam", "only a"]);
    let order: Rc<RefCell<Vec<String>>> = Rc::default();
    let mut fake = doing(vec![]);
    let o = order.clone();
    fake.check = Some(Box::new(move |_| {
        o.borrow_mut().push("check".into());
        Ok(Vec::new())
    }));
    let o = order.clone();
    let program = exe();
    fake.shell = Some(Box::new(move |cmd, cwd, timeout| {
        o.borrow_mut().push(cmd.to_string());
        proc::run_shell(cmd, cwd, timeout, &program)
    }));
    run_at(&repo, &mut fake);
    assert_eq!(*order.borrow(), ["check", "exit 0", "check"]); // the baseline, the `done` command, the delta
}

#[test]
fn agent_that_only_files_an_issue_is_recorded_as_stopped() {
    let repo = repo();
    let mut fake = Fake::new(|task, cwd| {
        if task.name == "a" {
            file_issue(cwd, "a", "Cannot tell which value is right", "Two tables disagree.");
        } else {
            write(cwd, "notes/b.md", "x\n");
        }
        (0, "ok".into())
    });
    assert_eq!(run_at(&repo, &mut fake), 0);
    let wt = worktree(&repo);
    assert_eq!(task_status(&wt, "a"), "failed");
    assert_eq!(task_status(&wt, "b"), "done");
    let issues: Vec<String> = new_issues(&wt).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(issues, ["2026-03-04_cannot-tell-which-value-is-right.md"]); // kept, and no second one filed
    assert!(report_of(&wt).contains("stopped by agent: issues/2026-03-04_cannot-tell-which-value-is-right.md"));
    let subjects = commit_subjects(&repo);
    assert!(subjects.contains(&"task: a (failed)".to_string()) && !subjects.contains(&"task: a (done)".to_string()));
    assert_eq!(base_messages(&wt), Vec::<String>::new());
}

#[test]
fn an_issue_next_to_real_work_does_not_stop_the_task() {
    let repo = repo();
    run_at(&repo, &mut doing(vec![("a", Box::new(|wt: &Path| file_issue(wt, "a", "Side remark", "Noted.")))]));
    assert_eq!(task_status(&worktree(&repo), "a"), "done");
}

#[test]
fn a_task_that_changes_nothing_is_not_stopped_by_agent() {
    let repo = repo();
    run_at(&repo, &mut Fake::idle());
    assert_eq!(task_status(&worktree(&repo), "a"), "done");
    assert!(new_issues(&worktree(&repo)).is_empty());
}

#[test]
fn agent_cannot_rewrite_its_own_task_file() {
    let repo = repo();
    let original = read(&repo.join("tasks/a.md"));
    run_at(
        &repo,
        &mut doing(vec![(
            "a",
            Box::new(|wt: &Path| {
                let f = wt.join("tasks/a.md");
                std::fs::write(&f, read(&f).replace("notes/*.md", "**").replace("Write a note.", "Rewritten.")).unwrap();
                write(wt, "tools/evil.py", "x\n");
            }),
        )]),
    );
    let wt = worktree(&repo);
    assert_eq!(task_status(&wt, "a"), "failed"); // strays judged by the original globs
    assert!(!wt.join("tools").exists());
    assert_eq!(read(&wt.join("tasks/a.md")), original.replace("status: queued", "status: failed"));
}

#[test]
fn guardrail_exception_is_a_failed_task_not_a_crash() {
    let repo = repo();
    let mut fake = doing(vec![]);
    fake.check = Some(Box::new(|_| Err(Fault::runtime("check exploded"))));
    assert_eq!(run_at(&repo, &mut fake), 0);
    let wt = worktree(&repo);
    assert_eq!(task_status(&wt, "a"), "failed");
    assert!(!wt.join("notes/a.md").exists());
    assert!(report_of(&wt).contains("RuntimeError: check exploded"));
    let issues = new_issues(&wt); // the exception files an issue, like any other guardrail rejection
    assert_eq!(issues.len(), 2);
    assert!(issues.iter().all(|i| read(i).contains("RuntimeError: check exploded")));
}

#[test]
fn a_panic_while_settling_fails_the_task_and_leaves_no_candidate_commit() {
    // the check and the regeneration run in this process (tasks.py ran them as commands): a panic in
    // either must fail the task like any fault, never stop the batch with `task: a (done)` at its tip
    for after_commit in [true, false] {
        let repo = repo();
        let mut fake = doing(vec![]);
        // only once task a's agent has written its note: the baseline check and task b are spared
        let boom = |root: &Path| root.join("notes/a.md").exists();
        if after_commit {
            fake.check = Some(Box::new(move |root| if boom(root) { panic!("check blew up") } else { Ok(base_errors(root)) }));
        } else {
            fake.regen = Some(Box::new(move |root| if boom(root) { panic!("regenerate blew up") } else { run::default_regenerate(root) }));
        }
        assert_eq!(run_at(&repo, &mut fake), 0);
        let wt = worktree(&repo);
        assert_eq!(commit_subjects(&repo), [format!("report: batch {DATE}"), "task: b (done)".into(), "task: a (failed)".into()]);
        assert_eq!([task_status(&wt, "a"), task_status(&wt, "b")], ["failed", "done"]);
        assert!(!wt.join("notes/a.md").exists() && wt.join("notes/b.md").exists());
        let what = if after_commit { "check" } else { "regenerate" };
        let note = format!("RuntimeError: settling the task panicked: {what} blew up");
        assert!(report_of(&wt).contains(&note), "{}", report_of(&wt));
        // a reset candidate commit files an issue, as any guardrail rejection; a fault before it does not
        let issues = new_issues(&wt);
        assert_eq!(issues.len(), usize::from(after_commit), "{issues:?}");
        assert!(issues.iter().all(|i| read(i).contains(&note)));
        assert_eq!(base_messages(&wt), Vec::<String>::new());
    }
}

#[test]
fn a_panic_in_the_baseline_check_runs_the_task_without_a_baseline() {
    let repo = repo();
    let mut fake = doing(vec![]);
    let mut calls = 0;
    fake.check = Some(Box::new(move |root| {
        calls += 1;
        if calls == 1 {
            panic!("baseline blew up");
        }
        Ok(base_errors(root))
    }));
    assert_eq!(run_at(&repo, &mut fake), 0);
    let wt = worktree(&repo);
    assert_eq!([task_status(&wt, "a"), task_status(&wt, "b")], ["done", "done"]);
}

#[test]
fn done_command_that_hangs_is_killed() {
    let repo = repo();
    let sleeper = if cfg!(windows) { "ping -n 60 127.0.0.1 >NUL" } else { "sleep 60" };
    let started = std::time::Instant::now();
    let (rc, out) = proc::run_shell(sleeper, &repo, 1, &exe()).unwrap();
    assert!(rc == 124 && out.contains("timed out after 1 s"), "{rc} {out:?}");
    assert!(started.elapsed().as_secs() < 30);
}

#[test]
fn report_names_the_declared_ocr_pages() {
    let repo = repo();
    write(&repo, "tasks/b.md", &queued(4));
    g(&repo, &["commit", "-qam", "b needs ocr"]);
    let (mut fake, _) = agent();
    run_batch(&repo, &options(4, DATE), &mut fake);
    let report = report_of(&worktree(&repo));
    assert!(report.contains("OCR pages (declared)") && report.contains("declared `ocr_pages`, not measured"));
    assert!(report.contains(&format!("| b | {PAPER} | done | 4 |")));
}

// ---- guardrail, correction pass 1 ----------------------------------------------------------

/// A pre-commit hook in the repo's shared hooks folder (worktrees use it too).
fn install_hook(repo: &Path, script: &str) {
    let hook = repo.join(".git").join("hooks").join("pre-commit");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, format!("#!/bin/sh\n{script}")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn rejecting_pre_commit_hook_does_not_pre_empt_the_guardrail() {
    let repo = repo();
    install_hook(&repo, "if git diff --cached --name-only | grep -q broken; then echo rejected >&2; exit 1; fi\n");
    assert_eq!(run_at(&repo, &mut doing(vec![("a", Box::new(broken_issue))])), 0);
    let wt = assert_rejected(&repo, "a", "literarthur check failed"); // reset, marked, issue filed: not a bare commit error
    assert!(!report_of(&wt).contains("git commit"));
    assert_eq!(task_status(&wt, "b"), "done");
}

#[test]
fn hook_still_runs_on_the_failed_commit() {
    let repo = repo();
    install_hook(&repo, "git diff --cached --name-only | grep -q 'tasks/a.md' && exit 1\nexit 0\n");
    run_at(&repo, &mut doing(vec![("a", Box::new(|wt: &Path| write(wt, "tools/evil.py", "x\n")))]));
    let wt = worktree(&repo);
    // the candidate commit skipped the hook (so the guardrail could judge it); the `failed` commit did not
    let report = report_of(&wt);
    assert!(report.contains("paths outside allowed: tools/evil.py") && report.contains("failure not committed"), "{report}");
    assert!(!commit_subjects(&repo).iter().any(|s| s.starts_with("task: a")));
}

#[test]
fn hand_added_bib_fields_do_not_survive_regeneration() {
    let repo = repo();
    run_at(
        &repo,
        &mut doing(vec![(
            "a",
            Box::new(|wt: &Path| {
                let bib = wt.join("library.bib");
                let text = read(&bib);
                assert!(text.contains("  year = {2099},"));
                std::fs::write(&bib, text.replacen("  year = {2099},", "  year = {2099},\n  injected = {evil},", 1)).unwrap();
                let idx = wt.join("INDEX.md");
                std::fs::write(&idx, read(&idx) + "\nhand-written row\n").unwrap();
            }),
        )]),
    );
    let wt = worktree(&repo);
    assert_eq!(task_status(&wt, "a"), "done");
    assert!(!read(&wt.join("library.bib")).contains("injected"));
    assert!(!read(&wt.join("INDEX.md")).contains("hand-written"));
    assert!(!g(&repo, &["show", &format!("batch/{DATE}:library.bib")]).contains("injected"));
    assert_eq!(base_messages(&wt), Vec::<String>::new());
}

#[test]
fn files_written_by_done_commands_fail_the_task_and_do_not_leak() {
    let repo = repo();
    write(&repo, "tasks/a.md", &with_done("git config --file leak.txt x.y z"));
    g(&repo, &["add", "-A"]);
    g(&repo, &["commit", "-qm", "a leaks"]);
    run_at(&repo, &mut doing(vec![]));
    let wt = assert_rejected(&repo, "a", "done commands left uncommitted changes: leak.txt");
    assert!(!wt.join("leak.txt").exists());
    assert_eq!(task_status(&wt, "b"), "done");
    assert!(!g(&repo, &["ls-tree", "-r", "--name-only", &format!("batch/{DATE}")]).contains("leak.txt"));
}

#[test]
fn done_command_pycache_is_not_a_change() {
    let repo = repo();
    write(&repo, "tasks/a.md", &with_done("mkdir __pycache__ && git config --file __pycache__/m.pyc a.b c"));
    g(&repo, &["add", "-A"]);
    g(&repo, &["commit", "-qm", "a writes a pycache"]);
    run_at(&repo, &mut doing(vec![]));
    assert_eq!(task_status(&worktree(&repo), "a"), "done", "{}", report_of(&worktree(&repo)));
}

#[test]
fn stopped_by_agent_needs_only_new_issue_files() {
    let touches: Vec<Step> = vec![
        Box::new(|wt: &Path| write(wt, "issues/README.md", "hacked\n")),         // existing README edited
        Box::new(|wt: &Path| write(wt, "issues/example_issue.md", "hacked\n")),  // an existing issue edited
        Box::new(|wt: &Path| remove(&wt.join("issues/example_issue.md"))),       // an existing issue deleted
        Box::new(|wt: &Path| {
            file_issue(wt, "a", "Real doubt", "Body.");
            write(wt, "issues/README.md", "hacked\n"); // a new issue next to an edit
        }),
    ];
    for touch in touches {
        let repo = repo();
        write(&repo, "issues/README.md", "readme\n");
        g(&repo, &["add", "-A"]);
        g(&repo, &["commit", "-qm", "issues readme"]);
        let mut fake = Fake::new(move |task, cwd| {
            if task.name == "a" {
                touch(cwd);
            }
            (0, "ok".into())
        });
        run_at(&repo, &mut fake);
        let wt = worktree(&repo);
        assert_eq!(task_status(&wt, "a"), "failed");
        let report = report_of(&wt);
        assert!(!report.contains("stopped by agent") && report.contains("paths outside allowed: issues/"), "{report}");
        assert_eq!(read(&wt.join("issues/README.md")), "readme\n");
        assert_eq!(read(&wt.join("issues/example_issue.md")), read(&fixture().join("issues/example_issue.md")));
        assert_eq!(base_messages(&wt), Vec::<String>::new());
        assert!(new_issues(&wt).iter().any(|i| read(i).contains("rejected by the guardrail")));
    }
}

#[test]
fn stopped_by_agent_with_an_invalid_issue_goes_down_the_reject_path() {
    let repo = repo();
    let mut fake = Fake::new(|task, cwd| {
        if task.name == "a" {
            broken_issue(cwd);
        }
        (0, "ok".into())
    });
    run_at(&repo, &mut fake);
    let wt = worktree(&repo);
    assert_eq!(task_status(&wt, "a"), "failed");
    assert!(!wt.join("issues/2026-03-04_broken.md").exists());
    let report = report_of(&wt);
    assert!(report.contains("literarthur check failed") && !report.contains("stopped by agent"));
    assert_eq!(new_issues(&wt).len(), 1);
    assert_eq!(base_messages(&wt), Vec::<String>::new());
}

#[test]
fn stopped_by_agent_commit_skips_the_hook() {
    let repo = repo();
    install_hook(&repo, "git diff --cached --name-only | grep -q cannot-tell && exit 1\nexit 0\n");
    let mut fake = Fake::new(|task, cwd| {
        if task.name == "a" {
            file_issue(cwd, "a", "Cannot tell", "Doubt.");
        }
        (0, "ok".into())
    });
    run_at(&repo, &mut fake);
    assert!(report_of(&worktree(&repo)).contains("stopped by agent: issues/2026-03-04_cannot-tell.md"));
}

#[test]
fn ctrl_c_during_the_guardrail_leaves_no_unchecked_commit() {
    let repo = repo();
    let mut fake = doing(vec![]);
    fake.shell = Some(Box::new(|_, _, _| Err(Fault::Interrupted)));
    let mut out = Vec::new();
    assert_eq!(run::run(&repo, &options(0, DATE), &mut fake, &mut out), Err(Fault::Interrupted));
    let wt = worktree(&repo);
    assert!(commit_subjects(&repo).is_empty()); // the candidate "done" commit was reset
    assert!(!wt.join("notes/a.md").exists());
    assert_eq!(g(&wt, &["status", "--porcelain"]), "");
}

#[test]
fn repo_gitignore_ignores_pycache() {
    assert!(read(&source_root().join(".gitignore")).lines().any(|l| l == "__pycache__/"));
}

// ---- accept / reject ------------------------------------------------------------------------

fn commit_everything(repo: &Path, message: &str, regenerate: bool) {
    if regenerate {
        run::default_regenerate(repo).unwrap();
    }
    g(repo, &["add", "-A"]);
    g(repo, &["commit", "-q", "-m", message]);
}

/// A finished batch: task a retitles the card, task b adds a tag (non-adjacent card lines, one INDEX row).
fn batch() -> Repo {
    let repo = repo();
    let mut fake = doing(vec![
        ("a", Box::new(|wt: &Path| edit_card(wt, "title: \"A synthetic", "title: \"A1 synthetic"))),
        ("b", Box::new(|wt: &Path| edit_card(wt, "tags: [flash,", "tags: [kinetics, flash,"))),
    ]);
    assert_eq!(run_at(&repo, &mut fake), 0);
    repo
}

/// HEAD where it was, nothing in progress, no change left in the checkout.
fn assert_untouched(repo: &Path, head: &str) {
    assert_eq!(g(repo, &["rev-parse", "HEAD"]), head);
    assert_eq!(g(repo, &["status", "--porcelain"]), "");
    assert!(!repo.join(".git/MERGE_HEAD").exists() && !repo.join(".git/CHERRY_PICK_HEAD").exists());
}

#[test]
fn accept_merges_the_whole_batch_and_marks_tasks_accepted() {
    let batch = batch();
    let before = g(&batch, &["rev-parse", "HEAD"]);
    let (code, out) = cli0(&batch, &["accept", DATE]);
    assert_eq!(code, 0, "{out}");
    let merge: Vec<String> = g(&batch, &["rev-list", "--parents", "-n", "1", "HEAD~1"]).split_whitespace().map(str::to_string).collect();
    assert!(merge.len() == 3 && merge[1] == before);
    assert_eq!(["a", "b"].map(|n| task_status(&batch, n)), ["accepted", "accepted"]);
    assert!(batch.join("notes/a.md").exists() && batch.join("notes/b.md").exists());
    assert!(batch.join("tasks/reports").join(format!("{DATE}.md")).exists());
    assert_eq!(g(&batch, &["log", "-1", "--format=%s"]), format!("accept: a, b (batch {DATE})"));
    assert!(read(&batch.join("INDEX.md")).contains("A1 synthetic"));
    assert_eq!(base_messages(&batch), Vec::<String>::new());
    assert_eq!(g(&batch, &["status", "--porcelain"]), "");
    assert!(out.contains("accepted: a, b"));
}

#[test]
fn accept_named_tasks_cherry_picks_only_those_commits() {
    let batch = batch();
    assert_eq!(cli0(&batch, &["accept", DATE, "b"]).0, 0);
    assert!(batch.join("notes/b.md").exists() && !batch.join("notes/a.md").exists());
    assert_eq!(task_status(&batch, "b"), "accepted");
    assert_eq!(task_status(&batch, "a"), "queued");
    assert_eq!(g(&batch, &["log", "--format=%s", "-3"]).lines().collect::<Vec<_>>(), [&format!("accept: b (batch {DATE})")[..], "task: b (done)", "init"]);
    assert!(g(&batch, &["log", "-2", "--format=%B"]).contains("Task: tasks/b.md")); // the trailer survives the cherry-pick
    assert_eq!(base_messages(&batch), Vec::<String>::new());
    assert_eq!(g(&batch, &["status", "--porcelain"]), "");
}

#[test]
fn cherry_pick_conflict_on_generated_files_is_resolved_by_rebuilding_them() {
    // b alone, without a: its INDEX.md and library.bib diffs assume a's title, so both generated files conflict
    let batch = batch();
    assert_eq!(cli0(&batch, &["accept", DATE, "b"]).0, 0);
    let index = read(&batch.join("INDEX.md"));
    let bib = read(&batch.join("library.bib"));
    assert!(index.contains("kinetics") && !index.contains("A1 synthetic") && !(index.clone() + &bib).contains("<<<<"));
    assert!(bib.contains("A synthetic paper"));
    assert_eq!(base_messages(&batch), Vec::<String>::new()); // the generated files equal a fresh build
    assert!(!batch.join(".git/CHERRY_PICK_HEAD").exists());
}

#[test]
fn the_tasks_cherry_picked_one_by_one() {
    let batch = batch();
    assert_eq!(cli0(&batch, &["accept", DATE, "b"]).0, 0);
    assert_eq!(cli0(&batch, &["accept", DATE, "a"]).0, 0);
    let index = read(&batch.join("INDEX.md"));
    assert!(index.contains("kinetics") && index.contains("A1 synthetic"));
    assert_eq!(base_messages(&batch), Vec::<String>::new());
    assert_eq!(["a", "b"].map(|n| task_status(&batch, n)), ["accepted", "accepted"]);
}

#[test]
fn merge_conflict_on_generated_files_is_resolved_by_rebuilding_them() {
    let batch = batch();
    edit_card(&batch, "year: 2099", "year: 2098"); // the user's branch moved on: same INDEX row, other card line
    commit_everything(&batch, "user edit", true);
    assert_eq!(cli0(&batch, &["accept", DATE]).0, 0);
    let index = read(&batch.join("INDEX.md"));
    assert!(index.contains("A1 synthetic") && index.contains("2098") && !index.contains("<<<<"));
    assert_eq!(base_messages(&batch), Vec::<String>::new());
    assert_eq!(g(&batch, &["status", "--porcelain"]), "");
    assert!(!batch.join(".git/MERGE_HEAD").exists());
    assert_eq!(task_status(&batch, "a"), "accepted");
}

#[test]
fn other_conflicts_abort_and_leave_the_checkout_as_it_was() {
    for names in [&[][..], &["a"][..]] {
        let batch = batch();
        write(&batch, "notes/a.md", "the user's own note\n"); // add/add conflict with the batch's notes/a.md
        commit_everything(&batch, "user note", false);
        let head = g(&batch, &["rev-parse", "HEAD"]);
        let mut args = vec!["accept", DATE];
        args.extend(names);
        let (code, out) = cli0(&batch, &args);
        assert_eq!(code, 1);
        assert!(out.contains("error:") && out.contains("notes/a.md") && out.contains("aborted"), "{out}");
        assert_untouched(&batch, &head);
        assert_eq!(read(&batch.join("notes/a.md")), "the user's own note\n");
        assert_eq!(task_status(&batch, "a"), "queued");
    }
}

#[test]
fn a_conflict_in_a_later_commit_of_the_sequence_aborts_all_of_it() {
    let batch = batch();
    write(&batch, "notes/b.md", "the user's own note\n");
    commit_everything(&batch, "user note", false);
    let head = g(&batch, &["rev-parse", "HEAD"]);
    assert_eq!(cli0(&batch, &["accept", DATE, "a", "b"]).0, 1);
    assert_untouched(&batch, &head);
    assert!(!batch.join("notes/a.md").exists());
    assert_eq!(task_status(&batch, "a"), "queued");
}

#[test]
fn accept_refuses_uncommitted_changes_in_affected_files() {
    for names in [&[][..], &["b"][..]] {
        let batch = batch();
        write(&batch, "notes/b.md", "work in progress\n"); // untracked, but the batch writes this file
        let head = g(&batch, &["rev-parse", "HEAD"]);
        let mut args = vec!["accept", DATE];
        args.extend(names);
        let (code, out) = cli0(&batch, &args);
        assert_eq!(code, 1);
        assert!(out.contains("uncommitted changes") && out.contains("notes/b.md"), "{out}");
        assert_eq!(g(&batch, &["rev-parse", "HEAD"]), head);
        assert_eq!(read(&batch.join("notes/b.md")), "work in progress\n");
        assert_eq!(task_status(&batch, "b"), "queued");
    }
}

#[test]
fn accept_refuses_a_modified_tracked_file_and_staged_changes() {
    let batch = batch();
    edit_card(&batch, "year: 2099", "year: 2098"); // modified, and the batch edits this card
    let (code, out) = cli0(&batch, &["accept", DATE, "a"]);
    assert!(code == 1 && out.contains(CARD), "{out}");
    g(&batch, &["checkout", "--", CARD]);
    write(&batch, "unrelated.txt", "staged\n");
    g(&batch, &["add", "unrelated.txt"]);
    let (code, out) = cli0(&batch, &["accept", DATE]);
    assert!(code == 1 && out.contains("staged"), "{out}");
    assert!(!batch.join("notes/a.md").exists());
}

#[test]
fn unrelated_uncommitted_files_do_not_block_accept() {
    let batch = batch();
    write(&batch, "scratch-notes.txt", "mine\n");
    assert_eq!(cli0(&batch, &["accept", DATE, "a"]).0, 0);
    assert_eq!(read(&batch.join("scratch-notes.txt")), "mine\n");
    assert!(!g(&batch, &["log", "-2", "--name-only", "--format="]).contains("scratch-notes.txt"));
}

#[test]
fn accept_and_reject_refuse_unknown_batches_and_tasks() {
    let batch = batch();
    for (args, part) in [(&["2026-01-01"][..], "does not exist"), (&["soon"][..], "YYYY-MM-DD"), (&[DATE, "nope"][..], "not a task of")] {
        for verb in ["accept", "reject"] {
            let mut all = vec![verb];
            all.extend(args);
            let (code, out) = cli0(&batch, &all);
            assert!(code == 1 && out.contains(part), "{verb} {args:?}: {out}");
        }
    }
    assert_eq!(cli0(&batch, &["accept", "soon"]).1, "error: date must be YYYY-MM-DD, got 'soon'\n");
    assert_eq!(g(&batch, &["status", "--porcelain"]), "");
    assert_eq!(task_status(&batch, "a"), "queued");
}

fn a_fails() -> Fake {
    Fake::new(|task, _| if task.name == "a" { (1, "boom".into()) } else { (0, String::new()) })
}

#[test]
fn accept_refuses_a_failed_task_and_a_task_already_settled() {
    let repo = repo();
    run_at(&repo, &mut a_fails());
    let (code, out) = cli0(&repo, &["accept", DATE, "a"]);
    assert!(code == 1 && out.contains("failed"));
    assert_eq!(cli0(&repo, &["accept", DATE, "b"]).0, 0);
    let (code, out) = cli0(&repo, &["accept", DATE, "b"]);
    assert!(code == 1 && out.contains("accepted in this checkout"), "{out}");
}

#[test]
fn reject_marks_the_rest_after_a_partial_accept() {
    let batch = batch();
    assert_eq!(cli0(&batch, &["accept", DATE, "a"]).0, 0);
    assert_eq!(cli0(&batch, &["reject", DATE]).0, 0);
    assert_eq!(["a", "b"].map(|n| task_status(&batch, n)), ["accepted", "rejected"]);
    assert_eq!(g(&batch, &["log", "-1", "--format=%s"]), format!("reject: b (batch {DATE})"));
    assert_eq!(g(&batch, &["show", "--name-only", "--format=", "HEAD"]), "tasks/b.md");
    assert_eq!(base_messages(&batch), Vec::<String>::new());
    assert_eq!(g(&batch, &["status", "--porcelain"]), "");
    assert!(!batch.join("notes/b.md").exists()); // a rejected task's work never lands
    let (code, out) = cli0(&batch, &["reject", DATE]);
    assert!(code == 0 && out.contains("nothing to reject"));
}

#[test]
fn reject_named_tasks_only() {
    let batch = batch();
    assert_eq!(cli0(&batch, &["reject", DATE, "a"]).0, 0);
    assert_eq!(["a", "b"].map(|n| task_status(&batch, n)), ["rejected", "queued"]);
    assert_eq!(cli0(&batch, &["reject", DATE, "a"]).0, 1); // already settled
}

#[test]
fn reject_can_name_a_failed_task_but_the_rest_leaves_it() {
    let repo = repo();
    run_at(&repo, &mut a_fails());
    assert_eq!(cli0(&repo, &["reject", DATE]).0, 0);
    assert_eq!(["a", "b"].map(|n| task_status(&repo, n)), ["queued", "rejected"]);
    assert_eq!(cli0(&repo, &["reject", DATE, "a"]).0, 0);
    assert_eq!(task_status(&repo, "a"), "rejected");
}

#[test]
fn reject_refuses_a_task_that_a_merge_already_accepted() {
    let batch = batch();
    assert_eq!(cli0(&batch, &["accept", DATE]).0, 0);
    assert_eq!(cli0(&batch, &["reject", DATE, "a"]).0, 1);
    assert_eq!(task_status(&batch, "a"), "accepted");
    assert_eq!(cli0(&batch, &["reject", DATE]).0, 0);
    assert_eq!(task_status(&batch, "b"), "accepted");
}

#[test]
fn reject_refuses_a_dirty_task_file() {
    let batch = batch();
    let f = batch.join("tasks/b.md");
    std::fs::write(&f, read(&f) + "more\n").unwrap();
    let (code, out) = cli0(&batch, &["reject", DATE, "b"]);
    assert!(code == 1 && out.contains("tasks/b.md"));
    assert_eq!(status_of(&f), "queued");
}

#[test]
fn accept_refuses_uncommitted_work_under_papers() {
    for names in [&[][..], &["b"][..]] {
        for dirt in ["untracked folder", "edited tracked file"] {
            // INDEX.md and library.bib are rebuilt from the working tree: a paper in progress must not leak in
            let batch = batch();
            let dirty = if dirt == "untracked folder" {
                write(&batch, "papers/2098_New_paper/card.md", "---\nkey: New_2098\n---\n");
                "papers/2098_New_paper/card.md"
            } else {
                write(&batch, LITE, "edited by the user\n"); // tracked, and not a file the batch changes
                LITE
            };
            let head = g(&batch, &["rev-parse", "HEAD"]);
            let mut args = vec!["accept", DATE];
            args.extend(names);
            let (code, out) = cli0(&batch, &args);
            assert_eq!(code, 1);
            assert!(out.contains("under papers/") && out.contains(dirty), "{out}");
            assert_eq!(g(&batch, &["rev-parse", "HEAD"]), head);
            assert!(!batch.join("notes/b.md").exists());
            assert_eq!(task_status(&batch, "b"), "queued");
            assert!(!read(&batch.join("INDEX.md")).contains("New_2098"));
        }
    }
}

/// The user's own commit on top of the batch branch, made in the batch worktree.
fn fix_up_commit(repo: &Path) {
    let wt = worktree(repo);
    write(&wt, "notes/fix.md", "fix-up\n");
    g(&wt, &["add", "-A"]);
    g(&wt, &["commit", "-q", "-m", "user fix-up"]);
}

fn batch_names(repo: &Path, date: &str) -> Vec<String> {
    sorted(accept::load_batch(repo, date).unwrap().2.into_iter().map(|t| t.name).collect())
}

#[test]
fn a_fix_up_commit_on_the_batch_branch_does_not_hide_its_tasks() {
    let batch = batch();
    fix_up_commit(&batch);
    assert_eq!(batch_names(&batch, DATE), ["a", "b"]);
    let (code, out) = cli0(&batch, &["accept", DATE]);
    assert_eq!(code, 0);
    assert_eq!(["a", "b"].map(|n| task_status(&batch, n)), ["accepted", "accepted"]);
    assert!(batch.join("notes/fix.md").exists() && out.contains("accepted: a, b"));
    assert_eq!(batch_names(&batch, DATE), ["a", "b"]); // still found once merged
    assert_eq!(cli0(&batch, &["reject", DATE]).0, 0);
}

#[test]
fn a_fix_up_commit_does_not_hide_tasks_from_a_cherry_pick() {
    let batch = batch();
    fix_up_commit(&batch);
    assert_eq!(cli0(&batch, &["accept", DATE, "a"]).0, 0);
    assert_eq!(task_status(&batch, "a"), "accepted");
    assert!(!batch.join("notes/fix.md").exists());
    assert_eq!(cli0(&batch, &["reject", DATE]).0, 0);
    assert_eq!(task_status(&batch, "b"), "rejected");
}

#[test]
fn a_fix_up_commit_files_are_checked_for_uncommitted_changes() {
    let batch = batch();
    fix_up_commit(&batch);
    write(&batch, "notes/fix.md", "mine\n");
    let (code, out) = cli0(&batch, &["accept", DATE]);
    assert!(code == 1 && out.contains("notes/fix.md"));
}

#[test]
fn a_batch_branch_without_task_commits_fails_loudly() {
    let repo = repo();
    g(&repo, &["branch", "batch/2026-03-05"]);
    for verb in ["accept", "reject"] {
        let (code, out) = cli0(&repo, &[verb, "2026-03-05"]);
        assert!(code == 1 && out.contains("no task commit"));
    }
    assert_eq!(task_status(&repo, "a"), "queued");
}

#[test]
fn a_failed_status_commit_restores_the_files() {
    let batch = batch();
    let head = g(&batch, &["rev-parse", "HEAD"]);
    install_hook(&batch, "exit 1\n");
    let (code, out) = cli0(&batch, &["reject", DATE]);
    assert!(code == 1 && out.contains("files restored"), "{out}");
    assert_untouched(&batch, &head);
    assert_eq!(task_status(&batch, "a"), "queued");
}

/// A regeneration that writes half of INDEX.md, then fails (`build db` crashed).
fn half_regenerate() -> Fake {
    let mut fake = Fake::idle();
    fake.regen = Some(Box::new(|root| {
        std::fs::write(root.join("INDEX.md"), "half\n").unwrap();
        Err(Fault::runtime("literarthur build db failed (exit 101): boom"))
    }));
    fake
}

#[test]
fn a_failed_regeneration_of_conflicted_generated_files_aborts() {
    for names in [&[][..], &["b"][..]] {
        let batch = batch();
        if names.is_empty() {
            // the user's branch moved on: the merge conflicts on INDEX.md (b alone conflicts anyway)
            edit_card(&batch, "year: 2099", "year: 2098");
            commit_everything(&batch, "user edit", true);
        }
        let head = g(&batch, &["rev-parse", "HEAD"]);
        let mut args = vec!["accept", DATE];
        args.extend(names);
        let (code, out, _) = cli(&batch, &args, &mut half_regenerate());
        assert_eq!(code, 1);
        assert!(out.contains("aborted, the checkout is as it was: could not regenerate") && out.contains("boom"), "{out}");
        assert_untouched(&batch, &head);
        assert_eq!(task_status(&batch, "b"), "queued");
    }
}

#[test]
fn a_failed_regeneration_before_the_accept_status_commit_restores_the_files() {
    let batch = batch();
    let (code, out, _) = cli(&batch, &["accept", DATE], &mut half_regenerate()); // no conflict: regenerate first runs before the status commit
    assert_eq!(code, 1);
    assert!(out.contains("could not commit the accepted status, files restored") && out.contains("boom"), "{out}");
    assert_eq!(g(&batch, &["log", "-1", "--format=%s"]), format!("accept: merge batch/{DATE}"));
    let head = g(&batch, &["rev-parse", "HEAD"]);
    assert_untouched(&batch, &head); // the merge stays; INDEX.md and the statuses are back
    assert_eq!(["a", "b"].map(|n| task_status(&batch, n)), ["done", "done"]);
}

#[test]
fn an_earlier_batchs_commits_below_the_fork_are_not_swept_in() {
    // the batch is read from its report, not from the merge-base with whatever branch is checked out
    let repo = repo();
    g(&repo, &["branch", "side"]); // a branch forked before an earlier batch's task was cherry-picked
    write(&repo, "notes/old.md", "x\n");
    g(&repo, &["add", "-A"]);
    g(&repo, &["commit", "-q", "-m", "task: old (done)\n\nTask: tasks/old.md\n"]);
    assert_eq!(run_at(&repo, &mut doing(vec![])), 0);
    let old = g(&repo, &["rev-parse", "main"]);
    g(&repo, &["checkout", "-q", "side"]);
    let (_, shas, found) = accept::load_batch(&repo, DATE).unwrap();
    assert_eq!(sorted(found.into_iter().map(|t| t.name).collect()), ["a", "b"]);
    assert!(!shas.contains(&old));
    let subjects: Vec<String> = shas.iter().map(|s| g(&repo, &["log", "-1", "--format=%s", s])).collect();
    assert_eq!(subjects, ["task: a (done)".to_string(), "task: b (done)".into(), format!("report: batch {DATE}")]);
    assert_eq!(cli0(&repo, &["accept", DATE, "a"]).0, 0);
    assert_eq!(task_status(&repo, "a"), "accepted");
}

#[test]
fn a_batch_cut_short_before_its_report_is_read_from_its_tip() {
    let repo = repo();
    g(&repo, &["checkout", "-q", "-b", "batch/2026-03-05"]);
    write(&repo, "notes/a.md", "x\n");
    g(&repo, &["add", "-A"]);
    g(&repo, &["commit", "-q", "-m", "task: a (done)\n\nTask: tasks/a.md\n"]);
    g(&repo, &["checkout", "-q", "main"]);
    assert_eq!(batch_names(&repo, "2026-03-05"), ["a"]);
    // read, but not accepted: its last commit may be a candidate the guardrail never judged
    let head = g(&repo, &["rev-parse", "HEAD"]);
    for args in [&["accept", "2026-03-05"][..], &["accept", "2026-03-05", "a"][..]] {
        let (code, out) = cli0(&repo, args);
        assert_eq!(code, 1, "{out}");
        assert_eq!(
            out,
            "error: batch/2026-03-05 has no report (no `report: batch 2026-03-05` commit): its run did not finish, so its last commit may not have passed the guardrail; reject its tasks, or remove the branch and run the batch again\n"
        );
        assert_untouched(&repo, &head);
    }
    // rejecting them is how the batch is cleared
    let (code, out) = cli0(&repo, &["reject", "2026-03-05", "a"]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(task_status(&repo, "a"), "rejected");
}

// ---- generate -------------------------------------------------------------------------------

/// `generate` through the CLI path: the names it reports, by outcome.
fn generated(repo: &Path, flags: &[&str]) -> BTreeMap<String, Vec<String>> {
    generated_with(repo, flags, &mut Fake::idle())
}

fn generated_with(repo: &Path, flags: &[&str], hooks: &mut dyn Hooks) -> BTreeMap<String, Vec<String>> {
    let mut args = vec!["generate"];
    args.extend(flags);
    let (code, out, _) = cli(repo, &args, hooks);
    assert_eq!(code, 0, "{out}");
    outcomes(&out)
}

fn outcomes(out: &str) -> BTreeMap<String, Vec<String>> {
    OUTCOMES
        .iter()
        .map(|o| {
            let prefix = format!("{o} ");
            let found = out.lines().filter_map(|l| l.strip_prefix(&prefix)).map(|rest| rest.split(':').next().unwrap().trim().to_string()).collect();
            (o.to_string(), found)
        })
        .collect()
}

fn expect(created: &[&str], exists: &[&str], skipped: &[&str], filed: &[&str]) -> BTreeMap<String, Vec<String>> {
    [("created", created), ("exists", exists), ("skipped", skipped), ("issue filed", filed)].into_iter().map(|(k, v)| (k.to_string(), strs(v))).collect()
}

fn task_fields(repo: &Path, name: &str) -> (frontmatter::Frontmatter, String) {
    let path = repo.join("tasks").join(format!("{name}.md"));
    let raw = read(&path);
    (frontmatter::parse_check(&raw).unwrap(), Task::parse(name, &raw).body)
}

fn task_of(repo: &Path, name: &str) -> Task {
    Task::parse(name, &read(&repo.join("tasks").join(format!("{name}.md"))))
}

fn fields(pairs: &[(&str, Value)]) -> frontmatter::Frontmatter {
    pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

fn text(s: &str) -> Value {
    Value::Text(s.into())
}

fn list(items: &[&str]) -> Value {
    Value::List(strs(items))
}

fn decided_issue(repo: &Path, name: &str, ruling: &str, status: &str, paper: &str) -> String {
    write(repo, &format!("issues/{name}.md"), &format!("---\nstatus: {status}\npaper: {paper}\n---\n# Title\n\nWhat was found.\n\nRuling:\n{ruling}\n"));
    literarthur_core::issues::issue_task_name(name)
}

fn decided(repo: &Path, name: &str, ruling: &str) -> String {
    decided_issue(repo, name, ruling, "decided", PAPER)
}

fn task_file_errors(repo: &Path) -> Vec<String> {
    literarthur_cli::check::check(repo).errors.into_iter().filter(|e| e.kind == "task").map(|e| e.message).collect()
}

/// One failure of each kind: a missing field, a stale tag and a stale correction (mechanical), an obsolete topic.
fn break_the_card(repo: &Path) {
    break_mechanical(repo);
    edit_card(repo, "tags: [bogus,", "topic: Nope\ntags: [bogus,");
}

/// Only mechanical failures of the paper: a missing field, a stale tag, a correction to re-apply.
fn break_mechanical(repo: &Path) {
    edit_card(repo, "doi: 10.0000/fixture.2099.001\n", "");
    edit_card(repo, "tags: [flash,", "tags: [bogus, flash,");
    let lite = repo.join(LITE);
    std::fs::write(&lite, read(&lite).replace("Body text of", "Body tcxt of")).unwrap();
}

#[test]
fn failures_carry_their_paper_and_kind() {
    let repo = repo();
    break_the_card(&repo);
    let errors: Vec<Failure> = base_errors(&repo).into_iter().filter(|e| e.kind != "generated").collect(); // INDEX and bib go stale with the card
    let mut found: Vec<(Option<String>, &str)> = errors.iter().map(|e| (e.paper.clone(), e.kind)).collect();
    found.sort();
    found.dedup();
    let p = Some(PAPER.to_string());
    assert_eq!(found, [(p.clone(), "card"), (p.clone(), "card-field"), (p.clone(), "correction-stale"), (p, "stale-tag")]);
    assert!(errors.iter().all(|e| !e.message.contains('\n')));
}

#[test]
fn generate_makes_a_task_from_a_decided_primary() {
    let repo = repo();
    let name = decided(&repo, "2026-03-01_move", "primary: pfas");
    decided_issue(&repo, "2026-03-01_open", "primary: pfas", "open", PAPER);
    let vague = decided(&repo, "2026-03-01_vague", "Please look at it.");
    assert_eq!(generated(&repo, &[]), expect(&[&name], &[], &[&vague], &[]));
    let (fm, body) = task_fields(&repo, &name);
    let want = fields(&[
        ("status", text("queued")),
        ("paper", text(PAPER)),
        ("allowed", list(&[&format!("{GEN_PAPER}/card.md")])),
        ("done", list(&[&format!("literarthur check --paper {PAPER}")])),
        ("ocr_pages", text("0")),
    ]);
    assert_eq!(fm, want);
    assert!(body.contains("Make `pfas` the Primary tag") && body.contains("issues/2026-03-01_move.md") && body.contains("What was found."));
    assert_eq!(task_file_errors(&repo), Vec::<String>::new());
    assert_eq!(listing(&repo), sorted(strs(&["a.md", "b.md", &format!("{name}.md")])));
}

#[test]
fn generate_makes_a_task_from_a_free_text_ruling() {
    let repo = repo();
    let name = decided(&repo, "2026-03-01_free", "\n## Decision\n\n**Ruling (user, 2026-03-02):** add the tag geant4-dna.");
    let empty = decided(&repo, "2026-03-01_empty", "\n## Decision\n\n");
    // --issues: the empty Decision is also a check failure, which plain `generate` files as an issue
    assert_eq!(generated(&repo, &["--issues"]), expect(&[&name], &[], &[&empty], &[]));
    let (fm, body) = task_fields(&repo, &name);
    let want = fields(&[
        ("status", text("queued")),
        ("paper", text(PAPER)),
        (
            "allowed",
            list(&[
                &format!("{GEN_PAPER}/card.md"),
                &format!("{GEN_PAPER}/corrections.yaml"),
                &format!("{GEN_PAPER}/records.yaml"),
                &format!("{GEN_PAPER}/{PAPER}.lite.md"),
                &format!("{GEN_PAPER}/{PAPER}.si.lite.md"),
            ]),
        ),
        ("done", list(&[&format!("literarthur check --paper {PAPER}")])),
        ("ocr_pages", text("0")),
    ]);
    assert_eq!(fm, want);
    assert!(body.contains("`## Decision` section") && body.contains("add the tag geant4-dna") && body.contains("file an issue"));
    assert!(body.contains(&format!("literarthur build lite {PAPER}")));
    assert!(task_file_errors(&repo).iter().all(|e| !e.contains(&name)));
    assert!(allowed_tools(&task_of(&repo, &name)).contains(&format!("Bash(literarthur build lite {PAPER})")));
}

#[test]
fn a_structured_line_wins_over_the_free_text() {
    let repo = repo();
    let name = decided(&repo, "2026-03-01_both", "\n## Decision\n\nIt is a PFAS paper.\nprimary: pfas");
    assert_eq!(generated(&repo, &[])["created"], std::slice::from_ref(&name));
    assert!(task_fields(&repo, &name).1.contains("Make `pfas` the Primary tag"));
}

#[test]
fn generate_issues_makes_only_issue_tasks() {
    let repo = repo();
    std::fs::write(repo.join("papers/loose.pdf"), b"/Type /Page").unwrap();
    break_mechanical(&repo);
    let name = decided(&repo, "2026-03-01_move", "primary: pfas");
    let (code, out) = cli0(&repo, &["generate", "--issues"]);
    assert_eq!(code, 0);
    assert!(out.contains(&format!("created {name}")) && !out.contains("ingest-") && !out.contains("fix-"));
    assert_eq!(listing(&repo), sorted(strs(&["a.md", "b.md", &format!("{name}.md")])));
}

#[test]
fn generate_issue_makes_that_one_task() {
    let repo = repo();
    let one = decided(&repo, "2026-03-01_one", "primary: pfas");
    let two = decided(&repo, "2026-03-01_two", "primary: pfas");
    decided_issue(&repo, "2026-03-01_open", "primary: pfas", "open", PAPER);
    for value in ["issues/2026-03-01_one.md", "2026-03-01_one.md", "2026-03-01_one"] {
        let (code, out) = cli0(&repo, &["generate", "--issue", value]);
        assert_eq!(code, 0);
        let first = out.lines().next().unwrap();
        assert!(first == format!("created {one}") || first == format!("exists {one}"), "{first}");
    }
    let absolute = repo.join("issues").join("2026-03-01_one.md");
    assert!(cli0(&repo, &["generate", "--issue", &absolute.to_string_lossy()]).1.starts_with(&format!("exists {one}")));
    assert!(!listing(&repo).contains(&format!("{two}.md")));
    let (code, out) = cli0(&repo, &["generate", "--issue", "2026-03-01_open"]);
    assert!(code == 0 && out.contains("is not decided"));
    for bad in ["nope", "README.md", "../papers/x.md"] {
        let (code, out) = cli0(&repo, &["generate", "--issue", bad]);
        assert!(code == 1 && out.contains("error: no issue"), "{bad}: {out}");
    }
}

#[test]
fn generate_resolves_a_key_and_plans_a_rename() {
    let repo = repo();
    let name = decided_issue(&repo, "2026-03-01_rename", "- rename: 2099_Renamed_paper", "decided", "Testauthor_2099");
    assert_eq!(generated(&repo, &[])["created"], std::slice::from_ref(&name));
    let (fm, body) = task_fields(&repo, &name);
    assert_eq!(fm["paper"], text(PAPER));
    assert_eq!(fm["allowed"], list(&[&format!("{GEN_PAPER}/**"), "papers/2099_Renamed_paper/**"]));
    assert!(body.contains("2099_Renamed_paper.lite.md"));
    assert!(task_file_errors(&repo).is_empty());
}

#[test]
fn generate_skips_a_ruling_it_cannot_carry_out() {
    for (ruling, paper) in [("primary: nowhere", PAPER), (&format!("rename: {PAPER}")[..], PAPER), ("primary: pfas", "Missing_2000"), ("move: pfas", PAPER)] {
        let repo = repo();
        let name = decided_issue(&repo, "2026-03-01_bad", ruling, "decided", paper);
        assert_eq!(generated(&repo, &[])["skipped"], std::slice::from_ref(&name), "{ruling}");
        assert!(!listing(&repo).contains(&format!("{name}.md")));
    }
}

#[test]
fn generate_makes_one_ingestion_task_per_loose_pdf() {
    let repo = repo();
    // not a PDF the reader can open: the /Type /Page objects are counted
    std::fs::write(
        repo.join("papers/Some Paper, 2024.pdf"),
        b"%PDF-1.4\n1 0 obj\n<< /Type /Pages /Count 3 >>\n2 0 obj << /Type /Page >>\n3 0 obj << /Type/Page >>\n4 0 obj << /Type /Page /Parent 1 0 R >>\n",
    )
    .unwrap();
    std::fs::write(repo.join("papers/notes.txt"), "not a pdf").unwrap();
    let created = generated(&repo, &[])["created"].clone();
    assert_eq!(created.len(), 1);
    let name = &created[0];
    assert!(name.starts_with("ingest-some-paper-2024-") && name.len() == "ingest-some-paper-2024-".len() + 6, "{name}");
    let (fm, body) = task_fields(&repo, name);
    assert_eq!((&fm["ocr_pages"], &fm["status"], &fm["allowed"]), (&text("3"), &text("queued"), &list(&["papers/**"])));
    assert_eq!((&fm["web"], &fm["paper"]), (&list(&["api.crossref.org", "doi.org"]), &text("Some_Paper_2024")));
    assert!(body.contains(".claude/skills/ingest-papers/SKILL.md") && body.contains(&format!("\"{}\" -o papers", repo.join("papers/Some Paper, 2024.pdf").to_string_lossy().replace('\\', "/"))));
    assert!(body.contains("PDF store") && body.contains("outside this worktree"));
    assert!(task_file_errors(&repo).is_empty());
    let rules = allowed_tools(&task_of(&repo, name));
    assert!(rules.contains(&OCR_RULE.to_string()) && rules.contains(&"Edit(papers/**)".to_string()));
    assert!(CROSSREF_RULES.iter().all(|r| rules.contains(&r.to_string())));
    assert!(body.contains("literarthur crossref work <DOI>") && !body.contains("api.crossref.org/works"));
    assert_eq!(generated(&repo, &[]), expect(&[], &[name], &[], &[]));
}

/// A valid PDF of `pages` blank pages (the cross-reference table is computed).
fn pdf(pages: usize) -> Vec<u8> {
    let mut objs: Vec<String> = vec!["<< /Type /Catalog /Pages 2 0 R >>".into()];
    let kids: Vec<String> = (0..pages).map(|i| format!("{} 0 R", 3 + i)).collect();
    objs.push(format!("<< /Type /Pages /Kids [{}] /Count {pages} >>", kids.join(" ")));
    for _ in 0..pages {
        objs.push("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] >>".into());
    }
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = vec![];
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
    for off in offsets {
        out.extend(format!("{off:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).bytes());
    out
}

#[test]
fn pdf_page_count_reads_the_page_tree() {
    let repo = repo();
    let mut bytes = pdf(2);
    bytes.extend(b"% /Type /Page /Type /Page\n"); // a byte count would say 4
    std::fs::write(repo.join("papers/two.pdf"), bytes).unwrap();
    let created = generated(&repo, &[])["created"].clone();
    assert_eq!(task_fields(&repo, &created[0]).0["ocr_pages"], text("2"));
}

#[test]
fn generate_skips_a_pdf_it_cannot_count_or_name() {
    let repo = repo();
    std::fs::write(repo.join("papers/empty.pdf"), b"not really a pdf").unwrap();
    std::fs::write(repo.join("papers/q%.pdf"), b"/Type /Page").unwrap();
    let result = generated(&repo, &[]);
    assert!(result["created"].is_empty() && result["skipped"].len() == 2);
    assert_eq!(listing(&repo), ["a.md", "b.md"]);
}

#[test]
fn generate_makes_one_fix_task_per_paper_for_its_mechanical_failures() {
    let repo = repo();
    break_mechanical(&repo);
    let result = generated(&repo, &[]);
    assert!(result["created"].len() == 1 && result["issue filed"].is_empty(), "{result:?}");
    let name = &result["created"][0];
    assert!(name.starts_with("fix-2099-testauthor-synthetic-paper-"), "{name}");
    let (fm, body) = task_fields(&repo, name);
    assert_eq!((&fm["paper"], &fm["ocr_pages"], &fm["status"]), (&text(PAPER), &text("0"), &text("queued")));
    // all files, one task; build lite rewrites the SI too
    assert_eq!(fm["allowed"], list(&[&format!("{GEN_PAPER}/card.md"), &format!("{GEN_PAPER}/{PAPER}.lite.md"), &format!("{GEN_PAPER}/{PAPER}.si.lite.md")]));
    assert_eq!(fm["done"], list(&[&format!("literarthur check --paper {PAPER}")]));
    assert!(body.contains("missing field 'doi'") && body.contains("tag 'bogus'") && body.contains("flash")); // the valid tags are listed
    assert!(body.contains(&format!("literarthur build lite {PAPER}")));
    let (one, two, three) = (body.find("1. ").unwrap(), body.find("2. ").unwrap(), body.find("3. ").unwrap());
    assert!(one < two && two < three);
    assert!(!body.contains(&*repo.to_string_lossy()) && !body.contains(&*literarthur_cli::check::resolved_root(&repo).to_string_lossy())); // no machine path in a task
    assert!(task_file_errors(&repo).is_empty());
    assert!(new_issues(&repo).is_empty());
}

#[test]
fn a_paper_with_a_judgement_failure_gets_issues_and_no_fix_task() {
    let repo = repo();
    break_the_card(&repo); // three mechanical failures and a bad topic
    let result = generated(&repo, &[]);
    assert!(result["created"].is_empty() && result["issue filed"].len() == 4, "{result:?}");
    assert_eq!(listing(&repo), ["a.md", "b.md"]);
    let texts: Vec<String> = new_issues(&repo).iter().map(|f| read(f)).collect();
    for x in &texts {
        let fm = frontmatter::parse_check(x).unwrap();
        assert_eq!((frontmatter::py_get(&fm, "paper"), frontmatter::py_get(&fm, "status")), (PAPER.to_string(), "open".to_string()));
        assert!(x.contains("also has failures that need your judgement"));
    }
    assert!(texts.iter().any(|x| x.contains("obsolete field 'topic'")) && texts.iter().any(|x| x.contains("missing field 'doi'")));
    assert!(texts.iter().any(|x| x.contains(&format!("# Check failure: card in {PAPER}"))));
    assert!(issue_errors(&repo).is_empty());
    assert!(generated(&repo, &[])["issue filed"].is_empty()); // they are open: no second round
}

#[test]
fn a_plain_mechanical_failure_in_one_paper_does_not_depend_on_another_papers_tasks() {
    // one task per paper: its `done` is the paper's whole check, so a task for one kind could never pass alone
    let repo = repo();
    break_mechanical(&repo);
    let created = generated(&repo, &[])["created"].clone();
    assert_eq!(created.len(), 1);
    let again = generated(&repo, &[]);
    assert!(again["created"].is_empty() && again["exists"] == created); // the same messages, the same name
}

#[test]
fn only_a_task_that_may_write_the_lite_text_may_run_build_lite() {
    let repo = repo();
    edit_card(&repo, "tags: [flash,", "tags: [bogus, flash,"); // a card-only fix task
    let card_only = generated(&repo, &[])["created"].clone();
    assert_eq!(card_only.len(), 1);
    let rule = format!("Bash(literarthur build lite {PAPER})");
    assert!(!allowed_tools(&task_of(&repo, &card_only[0])).contains(&rule));
    let lite = repo.join(LITE);
    std::fs::write(&lite, read(&lite).replace("Body text of", "Body tcxt of")).unwrap();
    let both = generated(&repo, &[])["created"].clone();
    assert_eq!(both.len(), 1);
    let rules = allowed_tools(&task_of(&repo, &both[0]));
    assert!(rules.contains(&rule));
    // that one paper, never forced: the rule is the exact command
    assert!(!rules.iter().any(|r| r.starts_with("Bash(literarthur build lite") && r != &rule));
    assert!(!allowed_tools(&task_of(&repo, "a")).iter().any(|r| r.contains("build lite")));
}

#[test]
fn generate_twice_creates_nothing_new() {
    let repo = repo();
    break_mechanical(&repo);
    decided(&repo, "2026-03-01_move", "primary: pfas");
    std::fs::write(repo.join("papers/x.pdf"), b"/Type /Page /Type /Page").unwrap();
    let first = generated(&repo, &[]);
    assert!(first["created"].len() == 3 && first["issue filed"].is_empty(), "{first:?}");
    let before = (listing(&repo), new_issues(&repo));
    let second = generated(&repo, &[]);
    assert!(second["created"].is_empty() && second["issue filed"].is_empty());
    assert!(first["created"].iter().all(|n| second["exists"].contains(n)));
    assert_eq!((listing(&repo), new_issues(&repo)), before);
}

#[test]
fn an_existing_task_in_any_status_blocks_a_new_one() {
    let repo = repo();
    break_mechanical(&repo);
    let first = generated(&repo, &[]);
    for name in &first["created"] {
        // the user settled the tasks, whatever the status
        tasks::set_status(&repo.join("tasks").join(format!("{name}.md")), "accepted").unwrap();
    }
    let again = generated(&repo, &[]);
    assert!(again["created"].is_empty() && again["issue filed"].is_empty() && new_issues(&repo).is_empty());
}

#[test]
fn a_filed_issue_blocks_a_new_one() {
    let repo = repo();
    break_the_card(&repo);
    assert_eq!(generated(&repo, &[])["issue filed"].len(), 4);
    let again = generated(&repo, &[]); // the issues are still open
    assert!(again["created"].is_empty() && again["issue filed"].is_empty());
    assert_eq!(new_issues(&repo).len(), 4);
}

#[test]
fn a_new_failure_of_the_same_kind_makes_a_new_task() {
    let repo = repo();
    edit_card(&repo, "doi: 10.0000/fixture.2099.001\n", "");
    let first = generated(&repo, &[])["created"].clone();
    edit_card(&repo, "year: 2099\n", "");
    let second = generated(&repo, &[])["created"].clone();
    assert!(first.len() == 1 && second.len() == 1 && first != second);
}

#[test]
fn generate_leaves_a_clean_base_alone_and_ignores_a_stale_index() {
    let repo = repo();
    assert_eq!(generated(&repo, &[]), expect(&[], &[], &[], &[]));
    write(&repo, "INDEX.md", "stale\n");
    assert!(generated(&repo, &[])["issue filed"].is_empty() && new_issues(&repo).is_empty());
}

#[test]
fn global_failures_become_issues_about_the_base() {
    let repo = repo();
    write(&repo, "papers/stray/inner/card.md", "x\n");
    let result = generated(&repo, &[]);
    assert!(result["created"].is_empty() && !result["issue filed"].is_empty());
    for f in new_issues(&repo) {
        let paper = frontmatter::py_get(&fm_of(&f), "paper");
        assert!(paper == "base" || paper == "stray", "{paper}");
    }
    assert!(issue_errors(&repo).is_empty());
}

#[test]
fn generated_tasks_run_through_the_launcher() {
    let repo = repo();
    break_mechanical(&repo);
    generated(&repo, &[]);
    g(&repo, &["add", "-A"]);
    g(&repo, &["commit", "-q", "-m", "generated"]);
    assert_eq!(run_at(&repo, &mut doing(vec![])), 0);
    let report = report_of(&worktree(&repo));
    let rows: Vec<&str> = report.lines().filter(|l| l.starts_with("| fix-")).collect();
    assert!(rows.len() == 1 && rows[0].contains("| failed |"), "{rows:?}"); // picked up; the stub fixes nothing, so the guardrail fails it
}

// ---- correction pass 1 ----------------------------------------------------------------------

fn set_corrections(repo: &Path, text: &str) {
    write(repo, &format!("{GEN_PAPER}/corrections.yaml"), text);
}

fn paper_kinds(repo: &Path) -> Vec<(&'static str, String)> {
    let mut found: Vec<(&str, String)> = base_errors(repo).into_iter().filter(|e| e.kind.starts_with("correction")).map(|e| (e.kind, e.message)).collect();
    found.sort();
    found
}

#[test]
fn only_a_correction_to_reapply_is_stale() {
    // a correction that cannot apply (even if its message says "not applied") needs a human, not `literarthur build lite`
    for with_ocr_json in [true, false] {
        let repo = repo();
        if !with_ocr_json {
            remove(&repo.join(GEN_PAPER).join("assets/ocr.json"));
        }
        let good = read(&repo.join(GEN_PAPER).join("corrections.yaml"));
        set_corrections(&repo, &good.replace("page: 2", "page: 7")); // a page the .lite.md does not have
        let kinds = paper_kinds(&repo);
        assert_eq!(kinds.len(), 1, "{kinds:?}");
        let (kind, message) = &kinds[0];
        assert!(if with_ocr_json { message.contains("not applied") } else { message.contains("has no text") }, "{message}");
        assert_eq!(*kind, "correction");
        set_corrections(&repo, &good.replace("Body tcxt of", "Body zzzz of").replace("Body text of", "Body zzzz of the"));
        assert!(paper_kinds(&repo).iter().all(|(k, _)| *k == "correction") && !paper_kinds(&repo).is_empty());
        set_corrections(&repo, &good);
        let lite = repo.join(LITE);
        std::fs::write(&lite, read(&lite).replace("Body text of", "Body tcxt of")).unwrap(); // not re-applied
        assert!(paper_kinds(&repo).iter().all(|(k, _)| *k == literarthur_core::check::KIND_CORRECTION_STALE) && !paper_kinds(&repo).is_empty());
    }
}

#[test]
fn generate_files_an_issue_not_a_fix_task_for_a_correction_that_cannot_apply() {
    let repo = repo();
    let good = read(&repo.join(GEN_PAPER).join("corrections.yaml"));
    set_corrections(&repo, &good.replace("page: 2", "page: 7"));
    let result = generated(&repo, &[]);
    assert!(result["created"].is_empty() && result["issue filed"].len() == 1);
    assert_eq!(listing(&repo), ["a.md", "b.md"]);
}

#[test]
fn a_check_failure_comes_back_after_its_issue_is_done() {
    let repo = repo();
    set_corrections(&repo, "- wrong: \"zzz\"\n  right: \"yyy\"\n  page: 2\n");
    assert_eq!(generated(&repo, &[])["issue filed"].len(), 1);
    let issue = new_issues(&repo).remove(0);
    let title = read(&issue).lines().find_map(|l| l.strip_prefix("# ").map(str::to_string)).unwrap();
    let prefix = format!("Check failure: correction in {PAPER} (");
    assert!(title.starts_with(&prefix) && title.len() == prefix.len() + 7 && title.ends_with(')'), "{title}");
    assert!(generated(&repo, &[])["issue filed"].is_empty()); // open: it blocks
    for status in ["decided", "done"] {
        let text = read(&issue);
        let current = frontmatter::py_get(&fm_of(&issue), "status");
        std::fs::write(&issue, text.replacen(&format!("status: {current}"), &format!("status: {status}"), 1)).unwrap();
        let again = generated(&repo, &[]);
        assert_eq!(again["issue filed"].len(), usize::from(status == "done")); // decided blocks; done lets it come back
    }
    assert_eq!(new_issues(&repo).len(), 2);
    set_corrections(&repo, "- wrong: \"zzy\"\n  right: \"yyy\"\n  page: 2\n"); // another failure: another title
    assert_eq!(generated(&repo, &[])["issue filed"].len(), 1);
}

/// `literarthur --root <repo> check <args>`: (exit code, stdout).
fn run_check(repo: &Path, args: &[&str]) -> (i32, String) {
    let out = Command::new(exe()).arg("--root").arg(repo).arg("check").args(args).output().unwrap();
    (out.status.code().unwrap(), String::from_utf8(out.stdout).unwrap())
}

#[test]
fn check_paper_filter_keeps_the_default_output() {
    let repo = repo();
    break_the_card(&repo);
    let (rc, full) = run_check(&repo, &[]);
    assert!(rc == 1 && full.contains("missing field 'doi'") && full.contains("INDEX.md"));
    let (rc, one) = run_check(&repo, &["--paper", PAPER]);
    assert!(rc == 1 && one.contains("missing field 'doi'") && !one.contains("INDEX.md") && one.contains("obsolete field 'topic'"));
    assert_eq!(run_check(&repo, &["--paper", "Nope_2000"]).0, 2);
    assert_eq!(run_check(&repo, &["--paper"]).0, 2);
}

#[test]
fn check_paper_filter_ignores_global_failures() {
    let repo = repo();
    write(&repo, "papers/stray/inner/card.md", "x\n");
    assert_eq!(run_check(&repo, &[]).0, 1);
    let (rc, out) = run_check(&repo, &["--paper", PAPER]);
    assert!(rc == 0 && out.contains("OK"), "{out}");
}

#[test]
fn generated_done_commands_check_only_their_paper() {
    let repo = repo();
    break_mechanical(&repo);
    decided(&repo, "2026-03-01_move", "primary: pfas");
    decided(&repo, "2026-03-01_rename", "rename: 2099_Renamed_paper");
    std::fs::write(repo.join("papers/x.pdf"), b"/Type /Page").unwrap();
    let created = generated(&repo, &[])["created"].clone();
    let mut done: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for name in &created {
        done.entry(name.split('-').next().unwrap().to_string()).or_default().push(task_fields(&repo, name).0["done"].clone());
    }
    for v in done.values_mut() {
        v.sort_by_key(|x| format!("{x:?}"));
    }
    assert_eq!(done["ingest"], [list(&["literarthur check --new=HEAD~1"])]); // the folder is unknown before the OCR
    assert_eq!(done["fix"], [list(&[&format!("literarthur check --paper {PAPER}")])]);
    let mut want = vec![list(&[&format!("literarthur check --paper {PAPER}")]), list(&["literarthur check --paper 2099_Renamed_paper"])];
    want.sort_by_key(|x| format!("{x:?}"));
    assert_eq!(done["issue"], want);
}

#[test]
fn issue_task_names_cannot_collide() {
    let repo = repo();
    let long = format!("2026-03-01_{}", "x".repeat(60));
    let stems = [format!("{long}_one"), format!("{long}_two"), "2026-03-01_a_b".into(), "2026-03-01_a-b".into()];
    let names: Vec<String> = stems.iter().map(|s| decided(&repo, s, "primary: pfas")).collect();
    let unique: std::collections::BTreeSet<&String> = names.iter().collect();
    assert_eq!(unique.len(), 4); // same slug up to its 60 characters, or the same after `_` -> `-`
    assert_eq!(sorted(generated(&repo, &[])["created"].clone()), sorted(names.clone()));
    assert_eq!(names[2], format!("issue-{}-{}", literarthur_core::issues::slugify("2026-03-01_a_b"), literarthur_core::tasks::short_hash(&["2026-03-01_a_b.md"])));
}

// ---- the guardrail's check step is a delta ------------------------------------------------

#[test]
fn a_failure_that_was_there_before_the_agent_does_not_fail_the_task() {
    let repo = repo();
    edit_card(&repo, "doi: 10.0000/fixture.2099.001\n", ""); // the base already fails, on something unrelated
    commit_everything(&repo, "broken", true);
    assert!(base_messages(&repo).iter().any(|e| e.contains("missing field 'doi'")));
    assert_eq!(run_at(&repo, &mut doing(vec![])), 0);
    let wt = worktree(&repo);
    assert_eq!(["a", "b"].map(|n| task_status(&wt, n)), ["done", "done"]);
    assert!(!report_of(&wt).contains("literarthur check failed"));
}

#[test]
fn a_new_error_still_fails_the_task_next_to_an_old_one() {
    let repo = repo();
    edit_card(&repo, "doi: 10.0000/fixture.2099.001\n", "");
    commit_everything(&repo, "broken", true);
    assert_eq!(run_at(&repo, &mut doing(vec![("a", Box::new(|wt: &Path| edit_card(wt, "tags: [flash,", "tags: [bogus, flash,")))])), 0);
    let wt = worktree(&repo);
    assert_eq!(["a", "b"].map(|n| task_status(&wt, n)), ["failed", "done"]);
    let report = report_of(&wt);
    assert!(report.contains("literarthur check failed (1 new errors)") && report.contains("bogus") && !report.contains("missing field"), "{report}");
    assert!(!wt.join("notes/a.md").exists());
}

// ---- correction pass 2 ---------------------------------------------------------------------

/// The paper's folder under a name that is not shell-safe (the lite text follows its folder).
fn make_unsafe_folder(repo: &Path) {
    std::fs::rename(repo.join(GEN_PAPER), repo.join("papers").join(UNSAFE)).unwrap();
    let folder = repo.join("papers").join(UNSAFE);
    std::fs::rename(folder.join(format!("{PAPER}.lite.md")), folder.join(format!("{UNSAFE}.lite.md"))).unwrap();
}

#[test]
fn generate_builds_no_task_for_a_folder_name_the_shell_would_misread() {
    let repo = repo();
    make_unsafe_folder(&repo);
    let card = repo.join("papers").join(UNSAFE).join("card.md");
    std::fs::write(&card, read(&card).replacen("doi: 10.0000/fixture.2099.001\n", "", 1)).unwrap();
    assert!(base_errors(&repo).iter().any(|e| e.kind == "card-field" && e.paper.as_deref() == Some(UNSAFE)));
    let result = generated(&repo, &[]);
    assert!(result["created"].is_empty() && listing(&repo) == ["a.md", "b.md"]); // no task, whatever the failure
    assert!(!result["issue filed"].is_empty());
    let texts: Vec<String> = new_issues(&repo).iter().map(|f| read(f)).collect();
    assert!(texts.iter().any(|x| x.contains("No fix task was made") && x.contains("is not plain")));
    assert!(issue_errors(&repo).is_empty());
    assert!(generated(&repo, &[])["issue filed"].is_empty()); // open: no second round
}

#[test]
fn a_decided_issue_about_an_unsafe_folder_makes_an_issue_not_a_task() {
    let repo = repo();
    make_unsafe_folder(&repo);
    decided_issue(&repo, "2026-03-01_move", "primary: pfas", "decided", UNSAFE);
    let result = generated(&repo, &[]);
    assert!(!result["created"].iter().any(|n| n.starts_with("issue-")));
    let texts: Vec<String> = new_issues(&repo).iter().filter(|f| !f.ends_with("2026-03-01_move.md")).map(|f| read(f)).collect();
    assert!(texts.iter().any(|x| x.contains("Cannot generate a task for issues/2026-03-01_move.md")));
    assert!(texts.iter().any(|x| x.contains("`literarthur tasks generate` made no task for issues/2026-03-01_move.md")));
}

#[test]
fn two_unrelated_mechanical_kinds_in_one_paper_cannot_block_each_other() {
    // the `done` gate is absolute for the paper: the one task fixes both kinds, so it can pass; the
    // real `done` (`literarthur check --paper`) is this build's binary, which the launcher puts first on PATH
    let repo = repo();
    break_mechanical(&repo);
    let created = generated(&repo, &[])["created"].clone();
    assert_eq!(created.len(), 1);
    let name = created[0].clone();
    g(&repo, &["add", "-A"]);
    g(&repo, &["commit", "-q", "-m", "generated"]);
    let target = name.clone();
    let mut fake = Fake::new(move |task, cwd| {
        // no note: the task may write only the card and the lite text
        if task.name == target {
            edit_card(cwd, "tags: [bogus, flash,", "tags: [flash,");
            edit_card(cwd, "year: 2099\n", "year: 2099\ndoi: 10.0000/fixture.2099.001\n");
            let lite = cwd.join(LITE);
            std::fs::write(&lite, read(&lite).replace("Body tcxt of", "Body text of")).unwrap();
        }
        (0, "ok".into())
    });
    assert_eq!(run_at(&repo, &mut fake), 0);
    let wt = worktree(&repo);
    assert_eq!(task_status(&wt, &name), "done", "{}", report_of(&wt));
}

// ---- literarthur check --new -------------------------------------------------------------------

/// A second paper folder, absent from HEAD (a copy of the fixture paper under another name).
fn add_paper_folder(repo: &Path) -> &'static str {
    let name = "2099_Newauthor_added_paper";
    copy_dir(&repo.join(GEN_PAPER), &repo.join("papers").join(name));
    let folder = repo.join("papers").join(name);
    std::fs::rename(folder.join(format!("{PAPER}.lite.md")), folder.join(format!("{name}.lite.md"))).unwrap();
    name
}

#[test]
fn check_new_without_a_new_folder_fails() {
    let repo = repo();
    let (rc, out) = run_check(&repo, &["--new"]);
    assert!(rc == 1 && out.contains("no paper folder is new"));
    assert_eq!(run_check(&repo, &["--new=HEAD"]).0, 1);
}

#[test]
fn check_new_reports_only_the_folders_absent_from_the_revision() {
    let repo = repo();
    let new = add_paper_folder(&repo);
    edit_card(&repo, "doi: 10.0000/fixture.2099.001\n", ""); // the old paper fails; it is not new
    let new_card = repo.join("papers").join(new).join("card.md");
    std::fs::write(&new_card, read(&new_card).replacen("year: 2099\n", "", 1)).unwrap();
    let (rc, out) = run_check(&repo, &["--new"]);
    assert!(rc == 1 && out.contains("missing field 'year'") && out.contains(new));
    assert!(!out.contains("missing field 'doi'") && out.contains("1 problem(s) in 1 papers"), "{out}"); // the old paper's failure is not reported
    let (rc, full) = run_check(&repo, &[]);
    assert!(rc == 1 && full.contains("missing field 'doi'") && full.contains("missing field 'year'")); // default output: both
}

#[test]
fn check_new_revision_names_the_parent_of_a_committed_paper() {
    let repo = repo();
    add_paper_folder(&repo);
    g(&repo, &["add", "-A"]);
    g(&repo, &["commit", "-q", "-m", "added"]);
    assert_eq!(run_check(&repo, &["--new"]).0, 1); // nothing is new since HEAD
    let (_, out) = run_check(&repo, &["--new=HEAD~1"]);
    assert!(!out.contains("no paper folder is new")); // the committed folder is the new one since HEAD~1
    assert_eq!(run_check(&repo, &["--new=HEAD~1", "--paper", PAPER]).0, 2); // the two cannot be combined
    assert_eq!(run_check(&repo, &["--new=no-such-rev"]).0, 2);
}

#[test]
fn the_ingestion_done_command_is_the_new_gate() {
    let repo = repo();
    std::fs::write(repo.join("papers/x.pdf"), b"/Type /Page").unwrap();
    let created = generated(&repo, &[])["created"].clone();
    assert_eq!(created.len(), 1);
    let (fm, body) = task_fields(&repo, &created[0]);
    assert_eq!(NEW_DONE, "literarthur check --new=HEAD~1");
    assert_eq!(fm["done"], list(&[NEW_DONE]));
    assert!(body.contains("literarthur check --new") && !body.contains("literarthur check`"));
}

#[test]
fn check_new_ignores_a_folder_left_with_only_ignored_files() {
    let repo = repo();
    add_paper_folder(&repo);
    g(&repo, &["add", "-A"]);
    g(&repo, &["commit", "-q", "-m", "added"]);
    let leftover = repo.join("papers").join("2024_X_leftover");
    std::fs::create_dir_all(leftover.join("not_to_use")).unwrap();
    std::fs::write(leftover.join("not_to_use").join("x.pdf"), b"%PDF").unwrap(); // ignored, as a rejected ingestion leaves it
    let exclude = repo.join(".git").join("info").join("exclude");
    std::fs::create_dir_all(exclude.parent().unwrap()).unwrap();
    let before = std::fs::read_to_string(&exclude).unwrap_or_default();
    std::fs::write(&exclude, before + "\n*.pdf\n").unwrap();
    assert_eq!(g(&repo, &["status", "--porcelain", "--", "papers/2024_X_leftover"]), "");
    let (_, out) = run_check(&repo, &["--new=HEAD~1"]);
    assert!(!out.contains("2024_X_leftover") && !out.contains("no paper folder is new"));
}

// ---- backfill: records for a synthesis question -----------------------------------------------

/// A second paper (key Second_2099), a copy of the fixture's.
fn add_second_paper(repo: &Path, with_records: bool) {
    let folder = repo.join("papers").join(SECOND);
    copy_dir(&repo.join(GEN_PAPER), &folder);
    remove(&folder.join("corrections.yaml"));
    std::fs::rename(folder.join(format!("{PAPER}.lite.md")), folder.join(format!("{SECOND}.lite.md"))).unwrap();
    let card = read(&folder.join("card.md")).replace("Testauthor_2099", "Second_2099");
    write(repo, &format!("papers/{SECOND}/card.md"), &card.replace("fixture.2099.001", "fixture.2099.002"));
    if with_records {
        write(repo, &format!("papers/{SECOND}/records.yaml"), &RECORDS.replace("Testauthor_2099", "Second_2099"));
    }
}

fn synthesis_page_text(claims: &[&str]) -> String {
    format!("---\ntag: flash\nquestion: \"Does the fixture depend on dose rate?\"\n---\n\n# Page\n\n{}\n", claims.join("\n"))
}

fn backfill(repo: &Path, args: &[&str]) -> (u8, BTreeMap<String, Vec<String>>) {
    let mut all = vec!["backfill"];
    all.extend(args);
    let (code, out) = cli0(repo, &all);
    (code, outcomes(&out))
}

#[test]
fn backfill_makes_one_task_per_cited_paper_without_records() {
    let repo = repo();
    add_second_paper(&repo, true);
    write(
        &repo,
        PAGE,
        &synthesis_page_text(&["Claim [@Testauthor_2099, card].", "Another [@Second_2099#finding-1, unverified].", "Again [@Testauthor_2099, PDF p. 2].", "Ghost [@Missing_1999, card]."]),
    );
    let (rc, out) = backfill(&repo, &["flash_test-question"]);
    let name = records_task_name(PAPER);
    assert!(rc == 0 && out["created"] == [name.clone()], "{out:?}");
    assert_eq!(sorted(out["skipped"].clone()), sorted(vec![records_task_name(SECOND), "Missing_1999".into()])); // has records; no such paper
    let (fm, body) = task_fields(&repo, &name);
    let want = fields(&[
        ("status", text("queued")),
        ("paper", text(PAPER)),
        ("allowed", list(&[&format!("{GEN_PAPER}/records.yaml")])),
        ("done", list(&[&format!("literarthur records validate {GEN_PAPER}/records.yaml"), &format!("literarthur check --paper {PAPER}")])),
        ("ocr_pages", text("0")),
    ]);
    assert_eq!(fm, want);
    assert!(body.contains("Does the fixture depend on dose rate?") && body.contains("synthesis/flash_test-question.md"));
    assert!(body.contains("key `Testauthor_2099`") && body.contains("Never set or change `verified`"));
    assert!(task_file_errors(&repo).is_empty());
    let task = task_of(&repo, &name);
    let rules = allowed_tools(&task);
    assert!(rules.contains(&format!("Edit({GEN_PAPER}/records.yaml)")) && !rules.contains(&OCR_RULE.to_string()) && task.web().is_empty());
    assert!(!rules.iter().any(|r| r.contains("build db")));
    assert_eq!(backfill(&repo, &["flash_test-question"]).1["exists"], std::slice::from_ref(&name)); // a rerun makes nothing new
    assert_eq!(listing(&repo), sorted(strs(&["a.md", "b.md", &format!("{name}.md")])));
}

#[test]
fn backfill_takes_a_question_with_named_papers_and_refuses_without() {
    let repo = repo();
    add_second_paper(&repo, false);
    let (rc, out) = backfill(&repo, &["How does X depend on Y?", "--paper", "Second_2099", "--paper", SECOND, "--paper", "Nobody_1"]);
    assert!(rc == 0 && out["created"] == [records_task_name(SECOND)] && out["skipped"] == ["Nobody_1"], "{out:?}");
    let body = task_fields(&repo, &records_task_name(SECOND)).1;
    assert!(body.contains("> How does X depend on Y?") && !body.contains("synthesis page"));
    assert_eq!(backfill(&repo, &["How does X depend on Y?"]).0, 2);
    assert_eq!(backfill(&repo, &[PAGE]).0, 2); // not an existing page: read as a question, no paper named
    assert_eq!(cli0(&repo, &["backfill", "How?"]).1, "error: give a synthesis page, or a question together with --paper KEY\n");
}

#[test]
fn backfill_adds_named_papers_to_a_page_and_skips_papers_with_records() {
    let repo = repo();
    add_second_paper(&repo, false);
    write(&repo, &format!("{GEN_PAPER}/records.yaml"), RECORDS);
    write(&repo, PAGE, &synthesis_page_text(&["Claim [@Testauthor_2099#finding-1, unverified]."]));
    let (rc, out) = backfill(&repo, &[PAGE, "--paper", SECOND]);
    assert!(rc == 0 && out["created"] == [records_task_name(SECOND)] && out["skipped"] == [records_task_name(PAPER)], "{out:?}");
    let absolute = repo.join(PAGE).to_string_lossy().into_owned();
    assert_eq!(backfill(&repo, &[&absolute, "--paper", SECOND]).1["exists"], [records_task_name(SECOND)]);
}

#[test]
fn backfill_files_an_issue_for_a_folder_name_the_shell_would_misread() {
    let repo = repo();
    let odd = repo.join("papers").join("Odd & Name 2099");
    copy_dir(&repo.join(GEN_PAPER), &odd);
    let card = read(&odd.join("card.md")).replace("Testauthor_2099", "Odd_2099");
    write(&repo, "papers/Odd & Name 2099/card.md", &card);
    let (rc, out) = backfill(&repo, &["A question?", "--paper", "Odd_2099"]);
    assert!(rc == 0 && !out["issue filed"].is_empty() && out["created"].is_empty(), "{out:?}");
    assert!(!listing(&repo).iter().any(|f| f.starts_with("records-")));
}

#[test]
fn regenerate_writes_the_records_database_only_once_the_base_has_records() {
    let repo = repo();
    run::default_regenerate(&repo).unwrap();
    assert!(!repo.join("records.sql").exists() && !repo.join("records.sqlite").exists());
    write(&repo, &format!("{GEN_PAPER}/records.yaml"), RECORDS);
    run::default_regenerate(&repo).unwrap();
    assert!(read(&repo.join("records.sql")).contains("Testauthor_2099#finding-1"));
    assert!(repo.join("records.sqlite").is_file());
    write(&repo, &format!("{GEN_PAPER}/records.yaml"), "not: valid\n");
    let before = std::fs::read(repo.join("records.sql")).unwrap();
    run::default_regenerate(&repo).unwrap(); // the check reports the bad file; the database is left alone
    assert_eq!(std::fs::read(repo.join("records.sql")).unwrap(), before);
}

#[test]
fn a_records_task_runs_through_the_launcher_and_the_database_follows() {
    let repo = repo();
    for name in ["a", "b"] {
        remove(&repo.join("tasks").join(format!("{name}.md")));
    }
    write(&repo, PAGE, &synthesis_page_text(&["Claim [@Testauthor_2099, card]."]));
    assert_eq!(backfill(&repo, &[PAGE]).0, 0);
    let name = records_task_name(PAPER);
    let task_file = repo.join("tasks").join(format!("{name}.md")); // the fixture's card is incomplete on purpose: keep only the records.yaml check
    std::fs::write(&task_file, read(&task_file).replace(&format!(", literarthur check --paper {PAPER}"), "")).unwrap();
    g(&repo, &["add", "-A"]);
    g(&repo, &["commit", "-q", "-m", "generated"]);
    let mut fake = Fake::new(|_, cwd| {
        write(cwd, &format!("{GEN_PAPER}/records.yaml"), RECORDS);
        (0, "ok".into())
    });
    fake.check = Some(Box::new(|wt| Ok(base_errors(wt).into_iter().filter(|e| !e.kind.contains("synthesis")).collect())));
    assert_eq!(run_at(&repo, &mut fake), 0);
    let wt = worktree(&repo);
    let report = report_of(&wt);
    let rows: Vec<&str> = report.lines().filter(|l| l.starts_with(&format!("| {name}"))).collect();
    assert!(rows.len() == 1 && rows[0].contains("| done |"), "{rows:?}");
    let committed = g(&wt, &["show", "--name-only", "--format=", "HEAD~1"]);
    for f in [&format!("{GEN_PAPER}/records.yaml")[..], "records.sql", "records.sqlite"] {
        assert!(committed.lines().any(|l| l == f), "{f}");
    }
}

// ---- correction pass 1: the database and `verified` ------------------------------------------

/// Commit one backfill task for the fixture paper and run it with an agent that calls `agent_writes(cwd)`: its report row.
fn one_records_task(repo: &Path, agent_writes: impl Fn(&Path) + 'static) -> String {
    for name in ["a", "b"] {
        remove(&repo.join("tasks").join(format!("{name}.md")));
    }
    write(repo, PAGE, &synthesis_page_text(&["Claim [@Testauthor_2099, card]."]));
    assert_eq!(backfill(repo, &[PAGE]).0, 0);
    let name = records_task_name(PAPER);
    let task_file = repo.join("tasks").join(format!("{name}.md"));
    let old = format!("done: [literarthur records validate {GEN_PAPER}/records.yaml, literarthur check --paper {PAPER}]");
    let text = read(&task_file);
    assert!(text.contains(&old));
    std::fs::write(&task_file, text.replace(&old, "done: [exit 0]")).unwrap(); // the guardrail is under test
    g(repo, &["add", "-A"]);
    g(repo, &["commit", "-q", "-m", "generated"]);
    let mut fake = Fake::new(move |_, cwd| {
        agent_writes(cwd);
        (0, "ok".into())
    });
    assert_eq!(run_at(repo, &mut fake), 0);
    let report = report_of(&worktree(repo));
    let rows: Vec<String> = report.lines().filter(|l| l.starts_with(&format!("| {name}"))).map(str::to_string).collect();
    assert_eq!(rows.len(), 1);
    rows[0].clone()
}

#[test]
fn a_records_task_that_marks_a_record_verified_fails() {
    let repo = repo();
    let row = one_records_task(&repo, |cwd| write(cwd, &format!("{GEN_PAPER}/records.yaml"), &verified()));
    assert!(row.contains("| failed |") && row.contains("verified") && row.contains("Testauthor_2099#finding-1"), "{row}");
}

fn a_with_records(repo: &Path) {
    write(repo, &format!("{GEN_PAPER}/records.yaml"), &verified());
    write(repo, "tasks/a.md", &queued(0).replace("allowed: [notes/*.md,", &format!("allowed: [{GEN_PAPER}/records.yaml, notes/*.md,")));
    remove(&repo.join("tasks/b.md"));
    g(repo, &["add", "-A"]);
    g(repo, &["commit", "-q", "-m", "a record verified by the user"]);
}

fn row_of_a(repo: &Path) -> String {
    report_of(&worktree(repo)).lines().find(|l| l.starts_with("| a |")).unwrap().to_string()
}

#[test]
fn a_task_may_leave_an_earlier_verified_record_alone() {
    let repo = repo();
    a_with_records(&repo);
    // an edit that keeps the mark, and adds an unverified record
    let text = verified() + &RECORDS.split("records:\n").nth(1).unwrap().replace("-1", "-2");
    let mut fake = Fake::new(move |_, cwd| {
        write(cwd, &format!("{GEN_PAPER}/records.yaml"), &text);
        (0, "ok".into())
    });
    assert_eq!(run_at(&repo, &mut fake), 0);
    let row = row_of_a(&repo);
    assert!(row.contains("| done |"), "{row}"); // the mark was already at HEAD~1: not the task's doing
}

#[test]
fn a_task_that_edits_a_verified_record_fails() {
    let repo = repo();
    a_with_records(&repo);
    let mut fake = Fake::new(|_, cwd| {
        // the statement changes, the verified line stays
        write(cwd, &format!("{GEN_PAPER}/records.yaml"), &verified().replace("reports nothing", "reports something"));
        (0, "ok".into())
    });
    run_at(&repo, &mut fake);
    let row = row_of_a(&repo);
    assert!(row.contains("| failed |") && row.contains("verified"), "{row}");
}

#[test]
fn the_database_is_never_what_the_agent_wrote() {
    let repo = repo();
    add_second_paper(&repo, false);
    write(&repo, &format!("papers/{SECOND}/records.yaml"), "not: valid\n"); // regenerate cannot rebuild the database
    g(&repo, &["add", "-A"]);
    g(&repo, &["commit", "-q", "-m", "an invalid records.yaml"]);
    one_records_task(&repo, |cwd| {
        write(cwd, &format!("{GEN_PAPER}/records.yaml"), RECORDS);
        write(cwd, "records.sql", "-- forged\n");
        std::fs::write(cwd.join("records.sqlite"), b"forged").unwrap();
    });
    let wt = worktree(&repo);
    assert!(!wt.join("records.sql").exists() && !wt.join("records.sqlite").exists()); // HEAD had none; nothing forged stays
}

#[test]
fn restore_generated_puts_head_back_and_removes_what_head_lacks() {
    let repo = repo();
    write(&repo, "records.sql", "-- head\n");
    g(&repo, &["add", "-A"]);
    g(&repo, &["commit", "-q", "-m", "db"]);
    write(&repo, "records.sql", "-- changed\n");
    std::fs::write(repo.join("records.sqlite"), b"new").unwrap();
    run::restore_generated(&repo).unwrap();
    assert_eq!(read(&repo.join("records.sql")), "-- head\n");
    assert!(!repo.join("records.sqlite").exists());
}

#[test]
fn run_logs_progress_per_task_and_a_summary() {
    let repo = repo();
    let (mut fake, _) = agent();
    let (rc, out) = run_batch(&repo, &options(0, DATE), &mut fake);
    assert_eq!(rc, 0);
    let lines: Vec<&str> = out.lines().collect();
    assert!(lines[0].starts_with(&format!("batch batch/{DATE}: 2 queued task(s), OCR cap 0;")), "{out}");
    assert!(lines[1].contains("[1/2]") && lines[1].contains("start a") && lines[1].contains("a.log"));
    assert!(lines[2].starts_with("[1/2] done    a (") && lines[3].contains("[2/2]") && lines[3].contains("start b"));
    let summary = lines[lines.len() - 2];
    assert!(summary.contains("batch finished in") && summary.contains("2 done"));
    assert!(lines[lines.len() - 1].starts_with(&format!("batch batch/{DATE} in ")) && lines[lines.len() - 1].ends_with(&format!("; report tasks/reports/{DATE}.md")));
}

// ---- the base's files as tasks.py read them, and the check it runs ----------------------------

#[test]
fn tag_table_keeps_file_order_and_descriptions() {
    let tmp = Temp::new("tags");
    std::fs::write(tmp.0.join("tags.toml"), "[tags]\nzeta = \"last letter\"\nalpha = \"\"\n").unwrap();
    let tags = literarthur_core::tags::load(&literarthur_cli::source::DiskSource::new(&tmp.0));
    assert_eq!(tags, [("zeta".to_string(), "last letter".to_string()), ("alpha".into(), String::new())]);
}

#[test]
fn check_errors_rebuild_failures_with_paper_and_kind() {
    let repo = repo();
    break_the_card(&repo);
    let errors = literarthur_cli::check::check(&repo).errors;
    let doi = errors.iter().find(|e| e.message.contains("missing field 'doi'")).unwrap();
    assert_eq!((doi.paper.as_deref(), doi.kind), (Some(PAPER), literarthur_core::check::KIND_CARD_FIELD));
    assert!(errors.iter().any(|e| e.paper.is_none() && e.kind == "generated"));
}

#[test]
fn a_check_that_cannot_run_is_a_tooling_error_and_files_nothing() {
    let repo = repo();
    break_the_card(&repo);
    let mut fake = Fake::idle();
    fake.check = Some(Box::new(|_| Err(Fault::runtime(format!("cannot run `literarthur check`: x ({})", literarthur_core::tasks::INSTALL_HINT)))));
    let (code, out, err) = cli(&repo, &["generate"], &mut fake);
    assert_eq!(code, 0);
    assert!(err.contains("warning: no task or issue from the check") && err.contains("install.ps1"), "{err}");
    assert!(!out.contains("issue filed") && new_issues(&repo).is_empty());
    assert_eq!(listing(&repo), ["a.md", "b.md"]);
}

// ---- figures tag: one task per paper not screened yet ------------------------------------------

#[test]
fn figures_tag_makes_one_task_per_unscreened_paper_and_never_overwrites() {
    let repo = repo();
    add_second_paper(&repo, false);
    write(&repo, &format!("papers/{SECOND}/figures.yaml"), "schema_version: 1\nscreened: 2026-12-10\nfigures: []\n");
    let (rc, out) = cli0(&repo, &["figures-tag"]);
    let name = literarthur_core::tasks::figures_tag_task_name(PAPER);
    assert!(rc == 0 && outcomes(&out)["created"] == [name.clone()], "{out}"); // the screened paper gets none
    let (fm, body) = task_fields(&repo, &name);
    let want = fields(&[
        ("status", text("queued")),
        ("paper", text(PAPER)),
        ("allowed", list(&[&format!("{GEN_PAPER}/figures.yaml"), "records.sql", "records.sqlite"])),
        ("done", list(&["literarthur check"])),
        ("ocr_pages", text("0")),
    ]);
    assert_eq!(fm, want);
    assert!(body.contains("Tag figures") && body.contains("--screened") && body.contains("key `Testauthor_2099`"));
    assert!(task_file_errors(&repo).is_empty());
    let rules = allowed_tools(&task_of(&repo, &name));
    assert!(rules.contains(&format!("Bash(literarthur figures tag {PAPER} *)")) && rules.contains(&format!("Edit({GEN_PAPER}/figures.yaml)")));
    // a rerun, and a named paper, make nothing new; an unknown name is reported
    assert_eq!(outcomes(&cli0(&repo, &["figures-tag"]).1)["exists"], [name.clone()]);
    let out = cli0(&repo, &["figures-tag", "--paper", "Testauthor_2099", "--paper", "Nobody_1"]).1;
    assert!(out.contains("skipped Nobody_1") && outcomes(&out)["exists"] == [name.clone()], "{out}");
}

// ---- figures tasks --digitise: one task per paper with tagged figures not digitised yet ------------

const FIGURES_BLOCK: &str = "    digitised:\n      - export: \"fig-3.json\"\n        overlay: \"fig-3.overlay.png\"\n        figure_json: \"fig-3.figure.json\"\n        image: \"fig-3.png\"\n        method: manual\n        by: \"rtonneau\"\n        tool: \"digiplot 1.0.0\"\n        date: 2026-12-10\n        x: {quantity: \"dose\", unit: \"Gy\"}\n        y: {quantity: \"g\", unit: \"u\"}\n        records: []\n";

fn figures_yaml(entries: &[(&str, &str, bool)]) -> String {
    let mut out = String::from("schema_version: 1\nfigures:\n");
    for (id, name, digitised) in entries {
        out.push_str(&format!("  - id: \"{id}\"\n    page: 2\n    name: \"{name}\"\n    kind: line\n    hint: gvalue\n"));
        if *digitised {
            out.push_str(FIGURES_BLOCK);
        }
    }
    out
}

#[test]
fn figures_digitise_makes_one_task_per_paper_with_undigitised_figures_and_never_overwrites() {
    let repo = repo();
    add_second_paper(&repo, false);
    // PAPER: one figure digitised, one not, one with panels (a digitised, b not); SECOND: all digitised
    let mut first = figures_yaml(&[("img-0.jpeg", "Fig. 1", true), ("img-1.jpeg", "Fig. 2", false)]);
    first.push_str("  - id: \"img-2.jpeg\"\n    page: 2\n    name: \"Fig. 3\"\n    kind: scatter\n    panels: [\"a\", \"b\"]\n    hint: none\n");
    first.push_str(&FIGURES_BLOCK.replace("      - export", "      - panel: \"a\"\n        export"));
    write(&repo, &format!("papers/{PAPER}/figures.yaml"), &first);
    write(&repo, &format!("papers/{SECOND}/figures.yaml"), &figures_yaml(&[("img-0.jpeg", "Fig. 1", true)]));
    let (rc, out) = cli0(&repo, &["figures-digitise"]);
    let name = literarthur_core::tasks::figures_digitise_task_name(PAPER);
    assert!(rc == 0 && outcomes(&out)["created"] == [name.clone()], "{out}");
    assert_eq!(listing(&repo).len(), 3, "a, b and the new task");
    let (fm, body) = task_fields(&repo, &name);
    let want = fields(&[
        ("status", text("queued")),
        ("paper", text(PAPER)),
        (
            "allowed",
            list(&[&format!("{GEN_PAPER}/figures.yaml"), &format!("{GEN_PAPER}/records.yaml"), &format!("{GEN_PAPER}/digitised/*"), "records.sql", "records.sqlite"]),
        ),
        ("done", list(&["literarthur check"])),
        ("ocr_pages", text("0")),
    ]);
    assert_eq!(fm, want);
    // the body names the figures still to digitise, not the digitised one, and the steps
    assert!(body.contains("`img-1.jpeg`: Fig. 2") && body.contains("`img-2.jpeg` panel b") && !body.contains("img-0.jpeg") && !body.contains("panel a"), "{body}");
    for step in [
        "literarthur figures prepare",
        "open_project",
        "detect_axes",
        "set_calibration",
        "image_colours",
        "add_dataset",
        "auto_trace",
        "add_points",
        "set_metadata",
        "pass",
        "--method auto --by agent",
        "Never set `verified`",
        "literarthur issue file",
    ] {
        assert!(body.contains(step), "{step}: {body}");
    }
    assert!(task_file_errors(&repo).is_empty());
    // the task may run prepare, import, issue filing and the digiplot tools, and write its files; not tag
    let task = task_of(&repo, &name);
    assert!(literarthur_core::tasks::digitises(&task));
    let rules = allowed_tools(&task);
    for rule in [
        format!("Bash(literarthur figures prepare {PAPER})"),
        format!("Bash(literarthur figures prepare {PAPER} *)"),
        format!("Bash(literarthur figures import {PAPER} *)"),
        "Bash(literarthur issue file *)".to_string(),
        "mcp__digiplot__*".to_string(),
        format!("Edit({GEN_PAPER}/digitised/*)"),
    ] {
        assert!(rules.contains(&rule), "{rule}");
    }
    assert!(!rules.iter().any(|r| r.contains("figures tag")));
    assert!(!literarthur_core::tasks::digitises(&first_task(&repo)));
    // a rerun, and a named paper, make nothing new; an unknown name is reported; a paper with no figures.yaml has no task
    assert_eq!(outcomes(&cli0(&repo, &["figures-digitise"]).1)["exists"], [name.clone()]);
    let out = cli0(&repo, &["figures-digitise", "--paper", "Testauthor_2099", "--paper", "Second_2099", "--paper", "Nobody_1"]).1;
    assert!(out.contains("skipped Nobody_1") && outcomes(&out)["exists"] == [name.clone()] && outcomes(&out)["created"].is_empty(), "{out}");
    // the task file is never rewritten
    let before = read(&repo.join("tasks").join(format!("{name}.md")));
    write(&repo, &format!("papers/{PAPER}/figures.yaml"), &figures_yaml(&[("img-5.jpeg", "Fig. 9", false)]));
    cli0(&repo, &["figures-digitise"]);
    assert_eq!(read(&repo.join("tasks").join(format!("{name}.md"))), before);
}

#[test]
fn figures_digitise_skips_a_paper_with_an_invalid_figures_yaml() {
    let repo = repo();
    write(&repo, &format!("papers/{PAPER}/figures.yaml"), "schema_version: 1\nfigures: nonsense\n");
    let (rc, out) = cli0(&repo, &["figures-digitise"]);
    assert!(rc == 0 && out.contains("figures.yaml is invalid") && outcomes(&out)["created"].is_empty(), "{out}");
}

// ---- the digiplot MCP route of a digitising task ----------------------------------------------------

/// A digitising task and a folder holding a fake `digiplot` and `digiplot-mcp`.
fn digitise_setup() -> (Repo, Task, Temp, PathBuf) {
    let repo = repo();
    write(&repo, &format!("papers/{PAPER}/figures.yaml"), &figures_yaml(&[("img-1.jpeg", "Fig. 2", false)]));
    cli0(&repo, &["figures-digitise"]);
    let task = task_of(&repo, &literarthur_core::tasks::figures_digitise_task_name(PAPER));
    let bin = Temp::new("digiplot-bin");
    let exe = bin.0.join(if cfg!(windows) { "digiplot.exe" } else { "digiplot" });
    std::fs::write(&exe, "").unwrap();
    (repo, task, bin, exe)
}

#[test]
fn a_digitising_task_gets_an_explicit_mcp_config_naming_digiplot_mcp() {
    let (_repo, task, bin, exe) = digitise_setup();
    let mcp = bin.0.join(if cfg!(windows) { "digiplot-mcp.exe" } else { "digiplot-mcp" });
    std::fs::write(&mcp, "").unwrap();
    let file = bin.0.join("logs").join("t.mcp.json");
    let cmd = tasks::agent_command(&task, "claude", 2.0, DATE, Some(&exe), &file).unwrap();
    let at = cmd.iter().position(|a| a == "--mcp-config").unwrap();
    assert_eq!(cmd[at - 1], "--strict-mcp-config"); // only this config: the user's servers stay out
    assert_eq!(cmd[at + 1], file.to_string_lossy());
    assert!(cmd.iter().any(|a| a.split(',').any(|r| r == "mcp__digiplot__*")));
    let config: serde_json::Value = serde_json::from_str(&read(&file)).unwrap();
    assert_eq!(config, serde_json::json!({"mcpServers": {"digiplot": {"command": mcp.to_string_lossy(), "args": []}}}));
    // a task that does not digitise has no MCP config and writes no file
    let plain = first_task(&repo());
    let other = bin.0.join("other.mcp.json");
    assert!(!tasks::agent_command(&plain, "claude", 2.0, DATE, Some(&exe), &other).unwrap().contains(&"--mcp-config".to_string()) && !other.exists());
}

#[test]
fn a_digitising_task_without_digiplot_mcp_cannot_start_and_the_batch_goes_on() {
    let (repo, task, bin, exe) = digitise_setup();
    let file = bin.0.join("t.mcp.json");
    let unset = tasks::agent_command(&task, "claude", 2.0, DATE, None, &file).unwrap_err();
    assert!(unset.contains("digiplot_exe is not set"), "{unset}");
    let missing = tasks::agent_command(&task, "claude", 2.0, DATE, Some(&exe), &file).unwrap_err();
    assert!(missing.contains("digiplot-mcp") && missing.contains("beside digiplot_exe") && !file.exists(), "{missing}");
    // through the hook: an exit code for the task, not an error for the batch
    let mut system = tasks::System { exe: PathBuf::from("literarthur"), claude: "claude".into(), digiplot_exe: None };
    let log = bin.0.join("t.log");
    let (rc, why) = system.run_agent(&task, &repo, 10, &log, 1.0, DATE).unwrap();
    assert!(rc == 1 && why.contains("digiplot_exe is not set"), "{rc} {why}");
}
