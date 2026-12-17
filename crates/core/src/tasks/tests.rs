//! The pure parts of the former tests/test_tasks.py (each test names the Python test it ports), and
//! the reading of task files against tasks.py's own reading of them.

use super::*;

const PAPER: &str = "2099_Testauthor_synthetic_paper";

fn task_text(ocr_pages: u64, status: &str, body: &str, done: &str) -> String {
    format!("---\nstatus: {status}\npaper: {PAPER}\nallowed: [notes/*.md, papers/{PAPER}/card.md]\ndone: [{done}]\nocr_pages: {ocr_pages}\n---\n{body}\n")
}

fn queued(ocr_pages: u64) -> Task {
    Task::parse("a", &task_text(ocr_pages, "queued", "Write a note.", "exit 0"))
}

fn allowed_rules(cmd: &[String]) -> Vec<String> {
    let i = cmd.iter().position(|a| a == "--allowedTools").unwrap();
    cmd[i + 1].split(',').map(str::to_string).collect()
}

fn arg<'a>(cmd: &'a [String], flag: &str) -> &'a str {
    &cmd[cmd.iter().position(|a| a == flag).unwrap() + 1]
}

fn bash_patterns(task: &Task) -> Vec<String> {
    allowed_rules(&agent_command(task, "claude", DEFAULT_BUDGET, "2000-01-01"))
        .into_iter()
        .filter_map(|r| r.strip_prefix("Bash(").map(|c| c[..c.len() - 1].to_string()))
        .collect()
}

/// `fnmatch.fnmatchcase`: `*` any run (`/` included), `?` one character, no classes in these patterns.
fn fnmatch(name: &str, pattern: &str) -> bool {
    let (n, p): (Vec<char>, Vec<char>) = (name.chars().collect(), pattern.chars().collect());
    fn go(n: &[char], p: &[char]) -> bool {
        match p.first() {
            None => n.is_empty(),
            Some('*') => (0..=n.len()).any(|i| go(&n[i..], &p[1..])),
            Some('?') => !n.is_empty() && go(&n[1..], &p[1..]),
            Some(c) => n.first() == Some(c) && go(&n[1..], &p[1..]),
        }
    }
    go(&n, &p)
}

fn matches(command: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|p| fnmatch(command, p))
}

// test_set_status_changes_only_the_status_line
#[test]
fn set_status_changes_only_the_status_line() {
    let text = task_text(2, "queued", "status: not me\nbody", "exit 0");
    assert_eq!(set_status_text(&text, "running").unwrap(), text.replacen("status: queued", "status: running", 1));
    // tasks.py's own reading: CRLF kept but on the status line, the first `status:` line of the block only
    // (values printed by tasks.py's own `set_status` regexes)
    assert_eq!(
        set_status_text("---\r\nstatus: a\r\nx: 1\r\n---\r\nstatus: b\r\n", "done").unwrap(),
        "---\r\nstatus: done\nx: 1\r\n---\r\nstatus: b\r\n"
    );
    assert_eq!(
        set_status_text("---\r\nx: 1\r\nstatus: a\r\n---\r\n", "done").unwrap(),
        "---\r\nx: 1\r\nstatus: done\r\n---\r\n"
    );
    assert_eq!(set_status_text("---\npaper: P\n---\nstatus: x\n", "done"), Err("no status field"));
    assert_eq!(set_status_text("status: x\n", "done"), Err("no frontmatter"));
    assert_eq!(set_status_text("---\nstatus: x\n", "done"), Err("no frontmatter"));
}

// test_agent_command_scopes_tools_and_web
// scenario: task-batches/Agent works without prompts and without git
#[test]
fn agent_command_scopes_tools_and_web() {
    let task = queued(0);
    let cmd = agent_command(&task, "claude", DEFAULT_BUDGET, "2000-01-01");
    assert_eq!(cmd[..2], ["claude", "-p"]);
    assert_eq!(arg(&cmd, "--permission-mode"), "dontAsk");
    assert_eq!(arg(&cmd, "--tools"), "Read,Glob,Grep,Edit,Write,Bash"); // no web tool: no web key
    let rules = allowed_rules(&cmd);
    assert!(
        rules.contains(&"Edit(notes/*.md)".into())
            && rules.contains(&format!("Edit(papers/{PAPER}/card.md)"))
            && rules.contains(&"Edit(issues/*.md)".into())
    );
    assert!(!rules.iter().any(|r| r.starts_with("Write("))); // claude ignores Write(path) rules; Edit covers writes
    assert!(!rules.iter().any(|r| r.starts_with("WebFetch")));
    assert!(cmd.iter().all(|c| !c.contains('\n') && !c.contains('"')));
    // the fixture's example_task.md lists web: [doi.org]
    let web = Task::parse(
        "example_task",
        &std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixture/tasks/example_task.md"))
            .unwrap(),
    );
    let cmd = agent_command(&web, "claude", DEFAULT_BUDGET, "2000-01-01");
    assert!(arg(&cmd, "--tools").ends_with(",WebFetch"));
    assert!(allowed_rules(&cmd).contains(&"WebFetch(domain:doi.org)".into()));
}

// test_agent_command_isolation_flags
// scenario: task-batches/Agent works without prompts and without git
#[test]
fn agent_command_isolation_flags() {
    let task = queued(0);
    let cmd = agent_command(&task, "claude", 1.5, "2000-01-01");
    assert!(cmd.contains(&"--restricted".into())); // ignores settings files, confines file tools to the Staging copy
    assert_eq!(arg(&cmd, "--disallowedTools"), "Bash(git *)");
    assert_eq!(arg(&cmd, "--max-budget-usd"), "1.5");
    assert!(cmd.contains(&"--strict-mcp-config".into()) && cmd.contains(&"--no-session-persistence".into()));
    let default = agent_command(&task, "claude", DEFAULT_BUDGET, "2000-01-01");
    assert_eq!(arg(&default, "--max-budget-usd"), "2");
}

// test_bash_rules_exclude_dangerous_scripts (its 11 cases; `merlit tasks run` stands for `tasks.py run`)
// scenario: task-batches/Shell is limited to named commands
#[test]
fn bash_rules_exclude_dangerous_scripts() {
    let task = queued(0);
    assert_eq!(task.ocr_pages(), 0);
    for command in [
        "merlit flatten",
        "merlit flatten --reverse m.json",
        "merlit tasks run --ocr-cap 5",
        "merlit build lite --all",
        "merlit build lite --force 2099_Testauthor_synthetic_paper",
        "merlit --root /elsewhere build lite 2099_Testauthor_synthetic_paper",
        "merlit --root /elsewhere build index",
        "merlit build index --root /elsewhere",
        "merlit ocr x.pdf --force",
        "merlit ocr x.pdf", // not for a task without OCR pages
    ] {
        assert!(!matches(command, &bash_patterns(&task)), "{command}");
    }
}

// test_bash_rules_include_the_checks_and_ocr_only_for_ocr_tasks
// scenario: task-batches/Shell is limited to named commands
#[test]
fn bash_rules_include_the_checks_and_ocr_only_for_ocr_tasks() {
    let task = queued(0);
    for command in [
        "merlit check",
        &format!("merlit check --paper {PAPER}"),
        "merlit build index",
        "merlit build bib",
        "merlit page Chappuis_2024 3 --png",
    ] {
        assert!(matches(command, &bash_patterns(&task)), "{command}");
    }
    let ocr = queued(9);
    assert!(matches("merlit ocr x.pdf -o papers --dry-run", &bash_patterns(&ocr)));
    assert!(!matches("merlit ocr x.pdf", &bash_patterns(&task)));
}

fn with_web(web: &str) -> Task {
    let text = task_text(0, "queued", "Write a note.", "exit 0")
        .replace("ocr_pages: 0\n", &format!("ocr_pages: 0\nweb: [{web}]\n"));
    Task::parse("a", &text)
}

// test_a_crossref_web_entry_grants_the_shared_client_not_webfetch
#[test]
fn a_crossref_web_entry_grants_the_shared_client_not_webfetch() {
    let task = with_web("api.crossref.org, doi.org");
    let cmd = agent_command(&task, "claude", DEFAULT_BUDGET, "2000-01-01");
    let rules = allowed_rules(&cmd);
    assert!(CROSSREF_RULES.iter().all(|r| rules.contains(&r.to_string())));
    assert_eq!(
        CROSSREF_RULES,
        ["Bash(merlit crossref work *)", "Bash(merlit crossref search *)", "Bash(merlit crossref bibtex *)"]
    );
    assert!(
        rules.contains(&"WebFetch(domain:doi.org)".into())
            && !rules.contains(&"WebFetch(domain:api.crossref.org)".into())
    );
    assert!(arg(&cmd, "--tools").ends_with(",WebFetch"));
    assert!(arg(&cmd, "--append-system-prompt").contains("merlit crossref work *"));
    assert!(matches("merlit crossref search \"Some title, with a comma\"", &bash_patterns(&task)));
    assert!(!matches("merlit crossref status", &bash_patterns(&task)));
    let task = with_web("crossref.org"); // Crossref only: no WebFetch tool at all
    let cmd = agent_command(&task, "claude", DEFAULT_BUDGET, "2000-01-01");
    assert_eq!(arg(&cmd, "--tools"), "Read,Glob,Grep,Edit,Write,Bash");
    assert!(CROSSREF_RULES.iter().all(|r| allowed_rules(&cmd).contains(&r.to_string())));
    let task = queued(0);
    assert!(!allowed_tools(&task).iter().any(|r| CROSSREF_RULES.contains(&r.as_str())));
}

// test_agent_prompt_lists_shell_commands_and_issue_form
#[test]
fn agent_prompt_lists_shell_commands_and_issue_form() {
    let task = queued(0);
    let notes = agent_command(&task, "claude", DEFAULT_BUDGET, "2000-01-01").pop().unwrap();
    assert!(notes.contains("merlit check") && notes.contains("merlit build index"));
    assert!(notes.contains("that one command only") && notes.contains("always run merlit check"));
    assert!(notes.contains("issues/2000-01-01_SLUG.md") && notes.contains(&format!("task: {}", task.name)));
    assert!(!notes.chars().any(|c| "\"%<>|&\n".contains(c))); // one plain line through the .cmd shim
}

// test_glob_match (its 13 cases)
#[test]
fn glob_match_cases() {
    for (pattern, path, expected) in [
        ("notes/*.md", "notes/a.md", true),
        ("notes/*.md", "notes/sub/a.md", false),
        ("notes/*.md", "x/notes/a.md", false),
        ("notes/**", "notes/sub/a.md", true),
        ("notes/**/*.md", "notes/a.md", true),
        ("notes/**/*.md", "notes/a/b/c.md", true),
        ("papers/X/card.md", "papers/X/card.md", true),
        ("papers/X/card.md", "papers/X/card.md.bak", false),
        ("papers/*/card.md", "papers/X/Y/card.md", false),
        ("./notes/*.md", "notes/a.md", true),
        ("a?.md", "ab.md", true),
        ("a?.md", "a/.md", false),
        ("notes/a+b.md", "notes/aab.md", false),
    ] {
        assert_eq!(glob_match(pattern, path), expected, "{pattern} {path}");
    }
}

// test_duration_format
#[test]
fn duration_format() {
    assert_eq!(duration(65.0), "1m05s");
    assert_eq!(duration(3725.0), "1h02m05s");
}

// test_cited_keys_skips_code_and_repeats
#[test]
fn cited_keys_skips_code_and_repeats() {
    let text = "A [@One_2020#finding-1]. B [@Two_2021, card]. `[@Code_2022]` again [@One_2020, PDF p. 3]\n```\n[@Fenced_2023]\n```\n";
    assert_eq!(cited_keys(text), ["One_2020", "Two_2021"]);
    // a fence closes only on its own kind, at a line start; an unclosed one hides nothing
    assert_eq!(cited_keys("~~~\n[@A_1]\n```\n[@B_2]\n~~~ \n[@C_3]\n```\n[@D_4]\n"), ["C_3", "D_4"]);
}

// test_check_paper_done_accepts_only_plain_folder_names
#[test]
fn check_paper_done_accepts_only_plain_folder_names() {
    for bad in ["Smith & Jones 2020", "x&echo hi", "a;b", "a b", "a|b", "$(x)", "a\"b", ""] {
        assert!(check_paper_done(bad).is_err(), "{bad}");
    }
    assert_eq!(
        check_paper_done("a b").unwrap_err(),
        "the folder name 'a b' is not plain (only letters, digits, `_`, `.`, `-`)"
    );
    assert_eq!(check_paper_done(PAPER).unwrap(), format!("merlit check --paper {PAPER}"));
}

// test_list_items_keep_inner_quotes (the reader is the core's `frontmatter::parse_check`)
#[test]
fn list_items_keep_inner_quotes() {
    let task = Task::parse("t", "---\ndone: [python -c \"raise SystemExit(3)\", \"quoted\", 'single']\n---\n");
    assert_eq!(task.done(), ["python -c \"raise SystemExit(3)\"", "quoted", "single"]);
}

#[test]
fn short_hashes_and_names_are_tasks_pys() {
    // values printed by tools/base/tasks.py before its removal
    assert_eq!(
        short_hash(&["2026-03-01_a_b.md"]),
        crate::issues::issue_task_name("2026-03-01_a_b")[crate::issues::issue_task_name("2026-03-01_a_b").len() - 6..]
    );
    assert_eq!(short_hash(&["a", "b"]), &sha1_hex(b"a\0b")[..6]);
    assert_eq!(ingest_paper("Some Paper, 2024"), "Some_Paper_2024");
    assert_eq!(ingest_paper("  ,  "), "new_paper");
    assert!(ingest_task_name("Some Paper, 2024", "Some Paper, 2024.pdf").starts_with("ingest-some-paper-2024-"));
}

// scenario: task-batches/Task past the OCR cap is skipped
// scenario: task-batches/Task with a waiting Change set is not run again
#[test]
fn plan_skips_invalid_files_and_what_passes_the_cap() {
    // test_ocr_cap_skips_tasks_that_would_pass_it: b (5 + 10 > 8) is skipped, c (5 + 3 <= 8) still fits
    let q = |valid, pages, pending: Option<&str>| Queued { valid, pages, pending: pending.map(str::to_string) };
    let p = plan(&[q(true, 5, None), q(true, 10, None), q(false, 0, None), q(true, 3, None)], 8);
    assert_eq!(p, [None, Some(Skip::Cap { spent: 5, pages: 10, cap: 8 }), Some(Skip::Invalid), None]);
    assert_eq!(p[1].as_ref().unwrap().note(), "skipped: 5 + 10 OCR pages would pass the cap of 8");
    assert_eq!(Skip::Invalid.note(), "skipped: invalid task file (run merlit check)");
    // a task whose Change set waits is skipped without spending its pages: the next one still fits
    let p = plan(&[q(true, 5, Some("2026-03-01")), q(true, 6, None), q(false, 0, Some("2026-03-01"))], 8);
    assert_eq!(p, [Some(Skip::Pending { batch: "2026-03-01".into() }), None, Some(Skip::Invalid)]);
    assert_eq!(
        p[0].as_ref().unwrap().note(),
        "skipped: its Change set of batch 2026-03-01 waits to be accepted or rejected"
    );
}

#[test]
fn report_and_progress_lines() {
    let rows = [
        Row {
            name: "a".into(),
            paper: "P".into(),
            status: "done".into(),
            ocr_pages: 0,
            files: Some(3),
            note: String::new(),
        },
        Row {
            name: "b".into(),
            paper: "P".into(),
            status: "queued".into(),
            ocr_pages: 4,
            files: None,
            note: "x | y\nz".into(),
        },
        Row {
            name: "c".into(),
            paper: "P".into(),
            status: "failed".into(),
            ocr_pages: 0,
            files: Some(1),
            note: "agent exited 1".into(),
        },
    ];
    assert_eq!(
        report_text("2026-03-04", 3, 0, &rows),
        "# Batch 2026-03-04\n\n- OCR pages: 0 spent, cap 3 (declared `ocr_pages`, not measured)\n\
         - Review: the Dashboard's Tasks view, or `merlit tasks accept 2026-03-04 [TASK...]` / `merlit tasks reject 2026-03-04 [TASK...]`\n\n\
         | Task | Paper | Status | OCR pages (declared) | Files | Note |\n|---|---|---|---|---|---|\n\
         | a | P | done | 0 | 3 |  |\n| b | P | queued | 4 | - | x / y z |\n| c | P | failed | 0 | 1 | agent exited 1 |\n"
    );
    assert_eq!(progress_line(1, 3, &rows[0], Some("0m01s")), "[1/3] done    a (0m01s) 3 files");
    assert_eq!(progress_line(2, 3, &rows[1], None), "[2/3] queued  b  x | y\nz");
    assert_eq!(progress_line(3, 3, &rows[2], None), "[3/3] failed  c 1 file agent exited 1");
    assert_eq!(summary(&rows), "1 done, 1 failed, 1 queued");
}

#[test]
fn decisions_and_rulings() {
    assert_eq!(
        ruling("x\n- Rename: 2099_New.paper \ny").unwrap(),
        ("rename".to_string(), "2099_New.paper".to_string())
    );
    assert_eq!(ruling("move: pfas"), None);
    assert_eq!(decision_text("# T\n\n## Decision\n\nDo it.\n"), Some("Do it.".into()));
    assert_eq!(decision_text("# T\n```\n## Decision\n```\n"), None);
    assert_eq!(decision_text("# T\n"), None);
}

#[test]
fn task_file_text_refuses_what_the_reader_would_misread() {
    let text = task_file_text("P", &["a".into()], &["exit 0".into()], 3, "  Body.  \n", &["doi.org".into()]).unwrap();
    assert_eq!(
        text,
        "---\nstatus: queued\npaper: P\nallowed: [a]\ndone: [exit 0]\nocr_pages: 3\nweb: [doi.org]\n---\nBody.\n"
    );
    assert_eq!(task_file_text("P#x", &[], &[], 0, "b", &[]).unwrap_err(), "not a plain frontmatter value: 'P#x'");
    assert!(task_file_text("P", &["a,b".into()], &[], 0, "b", &[]).is_err());
}

/// tasks.py's own reading of task files, captured from `tools/base/tasks.py` (its `Task` and
/// `task_errors`) before it was removed, on the samples the Dashboard's batch preview was tested
/// with: (text, status ("[list]" for a list), paper ("" for a list), OCR pages, valid). One
/// validity differs from tasks.py on purpose, marked where it is.
const LAUNCHER_READS: &[(&str, &str, &str, u64, bool)] = &[
    ("---\nstatus: queued\n---\nbody\n", "queued", "", 0, false),
    ("---\r\nstatus: queued\r\npaper: P_x\r\n---\r\n", "queued", "P_x", 0, false),
    ("\u{feff}---\nstatus: queued\n---\n", "", "", 0, false),
    ("---\n---\nstatus: queued\n---\n", "queued", "", 0, false),
    ("---\nstatus: done\nstatus: queued\n---\n", "queued", "", 0, false),
    ("---\n status: queued\n---\n", "", "", 0, false),
    ("---\nstatus:queued\n---\n", "queued", "", 0, false),
    ("---\nstatus: queued # later\n---\n", "queued", "", 0, false),
    ("---\nstatus: queued\t# x\n---\n", "queued", "", 0, false),
    ("---\nstatus: queued#x\n---\n", "queued#x", "", 0, false),
    ("---\nstatus: 'queued'\n---\n", "queued", "", 0, false),
    ("---\nstatus: \"queued\n---\n", "queued", "", 0, false),
    ("---\nstatus: \"que\" ued\n---\n", "que", "", 0, false),
    ("---\nstatus: [queued]\n---\n", "[list]", "", 0, false),
    ("---\nstatus: queued\n--- \n", "queued", "", 0, false),
    ("---\nstatus: queued\n--- x\nstatus: done\n---\n", "done", "", 0, false),
    ("---\nstatus: queued\n----\nx\n---\n", "queued", "", 0, false),
    ("---\nstatus: queued\n", "", "", 0, false),
    ("---\nstatus: queued\n---", "queued", "", 0, false),
    ("--- \nstatus: queued\n---\n", "", "", 0, false),
    ("---\nocr_pages: 12\nstatus: queued\npaper: P_x\n---\n", "queued", "P_x", 12, false),
    ("---\nocr_pages: +5\nstatus: queued\n---\n", "queued", "", 0, false),
    ("---\nocr_pages: '7'\n---\n", "", "", 7, false),
    ("---\nocr_pages: 7 # pages\npaper: [a, b]\n---\n", "", "", 7, false),
    ("---\nstatus: queued  \n---\n", "queued", "", 0, false),
    ("---\n_status: queued\nstatus-x: done\n---\n", "", "", 0, false),
    ("---\nstatus : queued\n---\n", "", "", 0, false),
    ("---\nkey with space: v\nstatus: queued\n---\n", "queued", "", 0, false),
    ("---\nstatus: queued\n\n---\nstatus: done\n", "queued", "", 0, false),
    ("---\n# status: done\nstatus: queued\n---\n", "queued", "", 0, false),
    ("no frontmatter\nstatus: queued\n", "", "", 0, false),
    // tasks.py: valid (it then ran the agent and failed on `no frontmatter` when setting the status);
    // invalid now, on purpose: the launcher cannot rewrite a lone-CR status line (status_rewrite_error)
    ("---\rstatus: queued\rpaper: P\rallowed: [a]\rdone: [b]\rocr_pages: 1\r---\rbody\r", "queued", "P", 1, false),
    ("---\r\nstatus: queued\rpaper: P\n---\n", "queued", "P", 0, false),
    ("---\nstatus: done\rstatus: queued\n---\n", "queued", "", 0, false),
    ("---\nstatus: queued\rx\n---\n", "queued", "", 0, false),
    ("---\nstatus: queued\npaper: P\nallowed: [a]\ndone: [b]\nocr_pages: 2\n---\r\rbody", "queued", "P", 2, true),
    ("---\nstatus: queued\npaper: P\nallowed: [a]\ndone: [b]\nocr_pages: 0\n---\nbody\n", "queued", "P", 0, true),
    ("---\nstatus: queued\npaper: P\ndone: [b]\nocr_pages: 0\n---\nbody\n", "queued", "P", 0, false),
    ("---\nstatus: queued\npaper: P\nallowed: []\ndone: [b]\nocr_pages: 0\n---\nbody\n", "queued", "P", 0, false),
    ("---\nstatus: queued\npaper: P\nallowed: [ , ]\ndone: [b]\nocr_pages: 0\n---\nbody\n", "queued", "P", 0, false),
    ("---\nstatus: queued\npaper: P\nallowed: a\ndone: [b]\nocr_pages: 0\n---\nbody\n", "queued", "P", 0, false),
    ("---\nstatus: queued\npaper: P\nallowed: [a\ndone: [b]\nocr_pages: 0\n---\nbody\n", "queued", "P", 0, true),
    ("---\nstatus: queued\npaper: P\nallowed: [a]\ndone: \"\"\nocr_pages: 0\n---\nbody\n", "queued", "P", 0, false),
    ("---\nstatus: queued\npaper: P\nallowed: [a]\ndone: [b]\nweb: x\nocr_pages: 0\n---\nbody\n", "queued", "P", 0, false),
    ("---\nstatus: queued\npaper: P\nallowed: [a]\ndone: [b]\nweb: []\nocr_pages: 0\n---\nbody\n", "queued", "P", 0, true),
    ("---\nstatus: queued\npaper: [P]\nallowed: [a]\ndone: [b]\nocr_pages: 0\n---\nbody\n", "queued", "", 0, false),
    ("---\nstatus: queued\npaper: \"\"\nallowed: [a]\ndone: [b]\nocr_pages: 0\n---\nbody\n", "queued", "", 0, false),
    ("---\nstatus: queued\npaper: P\nallowed: [a]\ndone: [b]\nocr_pages: x\n---\nbody\n", "queued", "P", 0, false),
    ("---\nstatus: queued\npaper: P\nallowed: [a]\ndone: [b]\nocr_pages: -1\n---\nbody\n", "queued", "P", 0, false),
    ("---\nstatus: queued\npaper: P\nallowed: [a]\ndone: [b]\nocr_pages: '5'\n---\nbody\n", "queued", "P", 5, true),
    ("---\nstatus: queued\npaper: P\nallowed: [a]\ndone: [b]\nocr_pages:\n---\nbody\n", "queued", "P", 0, false),
    ("---\nstatus: bogus\npaper: P\nallowed: [a]\ndone: [b]\nocr_pages: 0\n---\nbody\n", "bogus", "P", 0, false),
    ("---\nstatus: queued\npaper: P\nallowed: [a]\ndone: [b]\nocr_pages: 0\n---\n\n  \t\n", "queued", "P", 0, false),
    ("---\nstatus: queued\npaper: P\nallowed: [a]\ndone: [b]\nocr_pages: 0\n---\n\u{c}\u{b}", "queued", "P", 0, false),
    ("---\nstatus: queued\npaper: P\nallowed: [a]\ndone: [b]\nocr_pages: 0\n---", "queued", "P", 0, false),
    ("---\nstatus: queued\npaper: P\nallowed: [a]\ndone: [b]\nocr_pages: 0\n---\n\u{e9}t\u{e9} x\n", "queued", "P", 0, true),
    ("---\nstatus: queued\npaper: M\u{fc}ller_2020\nallowed: [papers/M\u{fc}ller_2020/card.md]\ndone: [b]\nocr_pages: 4\n---\nbody\n", "queued", "M\u{fc}ller_2020", 4, true),
    ("---\nstatus: queued\npaper: \u{e9}  # not\u{e9}\nstatus\u{e9}: done\nallowed: [\u{3b1}, \u{3b2}]\ndone: [\u{2014}]\nocr_pages: 0\n---\nbody\n", "queued", "\u{e9}", 0, true),
    ("---\nstatus: \"queued\u{e9}\"\npaper: '\u{4e2d}'\nallowed: [a]\ndone: [b]\nocr_pages: 0\n---\nbody\n", "queued\u{e9}", "\u{4e2d}", 0, false),
    ("---\npaper: a\u{a0}b\n---\n", "", "a\u{a0}b", 0, false),
    ("---\nstatus: q\u{2028}\n---\n", "q", "", 0, false),
    ("---\nstatus: q\u{b}\n---\n", "q", "", 0, false),
    ("---\nstatus: q\u{1c}\n---\n", "q", "", 0, false),
    ("---\nstatus: q\u{85}\n---\n", "q", "", 0, false),
    ("---\nocr_pages: \u{663}\n---\n", "", "", 3, false),
    ("---\nstatus: queued\npaper: P\nallowed: [a]\ndone: [b]\nocr_pages: 0\n---\n\u{3000}\u{1c}\n", "queued", "P", 0, false),
];

/// A task file whose status the launcher could not set is invalid, though `merlit check`
/// passes it: lines ended by a lone CR, or two `status:` lines (the last is read, the first rewritten).
#[test]
fn a_task_whose_status_cannot_be_set_is_invalid() {
    let rest = "paper: P\nallowed: [a]\ndone: [b]\nocr_pages: 0\n";
    let good = format!("---\nstatus: queued\n{rest}---\nbody\n");
    assert_eq!(task_errors("t.md", &good), Vec::<String>::new());
    assert_eq!(
        status_rewrite_error(&format!("---\r\nstatus: queued\r\n{}---\r\nbody\r\n", rest.replace('\n', "\r\n"))),
        None
    );
    let lone_cr = good.replace('\n', "\r");
    assert!(crate::check::task_text_errors("t.md", &universal_newlines(&lone_cr)).is_empty());
    assert_eq!(
        task_errors("t.md", &lone_cr),
        ["t.md: the launcher cannot rewrite its status line (no frontmatter at LF or CRLF line ends)"]
    );
    for twice in [
        format!("---\nstatus: done\nstatus: queued\n{rest}---\nbody\n"),
        format!("---\nstatus: queued\n{rest}status: queued\n---\nbody\n"),
    ] {
        assert_eq!(Task::parse("t", &twice).status(), "queued");
        assert!(crate::check::task_text_errors("t.md", &twice).is_empty(), "{twice:?}");
        assert_eq!(
            task_errors("t.md", &twice),
            ["t.md: the launcher would rewrite another `status:` line than the one it reads (more than one `status:` line?)"],
            "{twice:?}"
        );
    }
    // a file the check already rejects gets no second message about its status
    let bad = "---\nstatus: queued\nstatus: done\n---\nbody\n";
    assert_eq!(task_errors("t.md", bad), crate::check::task_text_errors("t.md", bad));
    assert!(!task_errors("t.md", bad).is_empty());
}

/// Each sample read as tasks.py read it: the same status, paper, OCR pages and validity.
#[test]
fn a_task_is_read_as_tasks_py_read_it() {
    for &(text, status, paper, pages, valid) in LAUNCHER_READS {
        let t = Task::parse("t", text);
        let list = |k: &str| matches!(t.fm.get(k), Some(Value::List(_)));
        let got_status = if list("status") { "[list]" } else { t.status() };
        let got_paper = t.paper();
        let got = (got_status, got_paper, t.ocr_pages(), task_errors("t.md", text).is_empty());
        assert_eq!(got, (status, paper, pages, valid), "{text:?}");
    }
}

/// The `claude -p` command lines (and their allowed-rule lists) tasks.py's `agent_command` and
/// `allowed_tools` gave, captured before tasks.py was removed: every task `generate` and `backfill`
/// made for the ticket-24 comparison base, the plain tasks of tests/tasks.rs, and hand-written ones
/// (web domains, OCR pages, quoted globs, an empty frontmatter); two budgets and batch dates each.
const AGENT_COMMANDS: &str = include_str!("agent_commands.json");

#[test]
fn agent_commands_are_tasks_pys() {
    let rows: Vec<serde_json::Value> = serde_json::from_str(AGENT_COMMANDS).unwrap();
    assert!(rows.len() >= 15);
    let strings = |v: &serde_json::Value| -> Vec<String> {
        v.as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_string()).collect()
    };
    for row in &rows {
        let task = Task::parse(row["name"].as_str().unwrap(), row["text"].as_str().unwrap());
        assert_eq!(allowed_tools(&task), strings(&row["allowed"]), "{}", task.name);
        for run in row["runs"].as_array().unwrap() {
            let got = agent_command(&task, "claude", run["budget"].as_f64().unwrap(), run["day"].as_str().unwrap());
            assert_eq!(got, strings(&run["command"]), "{} {run}", task.name);
        }
    }
}
