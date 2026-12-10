//! The pure side of `literarthur tasks` (formerly `tools/base/tasks.py`; format: tasks/README.md):
//! how a task file reads, the permission rules and the `claude -p` command line of a task, the
//! guardrail's path rules, the batch plan (which queued task runs, which is skipped and why), the
//! report and the texts the generator writes (task files, issue titles and bodies). The command
//! itself (git, the agents, the files) is `literarthur_cli::tasks`.
//!
//! Every text here is byte for byte what tasks.py wrote, and every reading is its reading.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use regex::Regex;

use crate::frontmatter::{self, Frontmatter, Value};
use crate::issues::{sha1_hex, slugify};
use crate::pytext::{self, digit_value, int_of_digits, is_space, is_word, splitlines, strip, universal_newlines};

pub const TASKS_DIR: &str = "tasks";
pub const ISSUES_DIR: &str = "issues";
pub const PAPERS_DIR: &str = "papers";
pub const SYNTHESIS_DIR: &str = "synthesis";
pub const REPORTS_DIR: &str = "reports";
/// Where `run` puts the batch worktrees (gitignored).
pub const WORKTREES_DIR: &str = ".scratch/worktrees";
pub const BATCH_PREFIX: &str = "batch/";
/// Seconds per task.
pub const DEFAULT_TIMEOUT: u64 = 3600;
/// Seconds per `done` command.
pub const DONE_TIMEOUT: u64 = 600;
/// US dollars of API spend per task (`claude --max-budget-usd`).
pub const DEFAULT_BUDGET: f64 = 2.0;
/// The statuses of a task.
pub const TASK_STATUSES: [&str; 6] = ["queued", "running", "done", "failed", "accepted", "rejected"];
/// The statuses `accept` and `reject` leave a task in.
pub const SETTLED: [&str; 2] = ["accepted", "rejected"];
/// Edit rights every task gets besides its `allowed` globs: the issues folder, where an agent files
/// what it must not settle itself.
pub const ISSUE_GLOB: &str = "issues/*.md";
pub const READ_TOOLS: [&str; 3] = ["Read", "Glob", "Grep"];
/// Explicit Bash rules, never a wildcard: `literarthur flatten` writes to the PDF store, `literarthur
/// install-hooks` rewrites the shared git hook, `literarthur tasks` would launch a batch, `literarthur
/// build lite` rewrites papers, and a bare `*` would let `..` leave the folder. `literarthur build
/// index|bib` get no argument: `--root` could write INDEX.md elsewhere.
pub const BASH_RULES: [&str; 5] = [
    "Bash(literarthur check)",
    "Bash(literarthur check *)",
    "Bash(literarthur build index)",
    "Bash(literarthur build bib)",
    "Bash(literarthur page *)",
];
/// The MCP server name of digiplot, and the permission rule that allows all its tools (digitising tasks).
pub const DIGIPLOT_MCP_SERVER: &str = "digiplot";
pub const DIGIPLOT_MCP_RULE: &str = "mcp__digiplot__*";
/// The `allowed` glob of a paper's digitised files, below `papers/<folder>/`.
pub const DIGITISED_GLOB: &str = "digitised/*";
/// Only for tasks with `ocr_pages` > 0.
pub const OCR_RULE: &str = "Bash(literarthur ocr *)";
/// Crossref is reached through `literarthur crossref` (the shared client: Contact e-mail, Metadata
/// Plus key, backoff, cache), never by WebFetch: a `web` entry naming one of these domains grants
/// [`CROSSREF_RULES`] instead.
pub const CROSSREF_DOMAINS: [&str; 2] = ["api.crossref.org", "crossref.org"];
pub const CROSSREF_CLI: &str = "literarthur crossref";
pub const CROSSREF_RULES: [&str; 3] = [
    "Bash(literarthur crossref work *)",
    "Bash(literarthur crossref search *)",
    "Bash(literarthur crossref bibtex *)",
];
/// Generated from the records.yaml files (`literarthur build db`).
pub const DB_FILES: [&str; 2] = ["records.sql", "records.sqlite"];
/// Generated from the cards.
pub const GENERATED: [&str; 2] = ["INDEX.md", "library.bib"];
/// The `done` command of an ingestion task, run on the candidate commit: the papers absent from its parent.
pub const NEW_DONE: &str = "literarthur check --new=HEAD~1";
pub const INGEST_SKILL: &str = ".claude/skills/ingest-papers/SKILL.md";
/// The check failure kinds an agent can repair from the base itself.
pub const MECHANICAL: [&str; 3] = [crate::check::KIND_CARD_FIELD, crate::check::KIND_STALE_TAG, crate::check::KIND_CORRECTION_STALE];
/// INDEX.md / library.bib out of date: every task and `accept` regenerates them.
pub const SKIPPED_KINDS: [&str; 1] = ["generated"];
/// What the install step is, in the messages of a `literarthur` that cannot run.
pub const INSTALL_HINT: &str = "run dashboard/install.ps1 (it runs `cargo install --path crates/cli`), or set LITERARTHUR_BIN";

// ---- a task file ---------------------------------------------------------------

/// A parsed `tasks/<name>.md`, read as tasks.py's `Task` read it: `read_text` (universal newlines),
/// the frontmatter reader of `literarthur check` (no frontmatter: no field), the body after it,
/// stripped.
#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub name: String,
    pub fm: Frontmatter,
    pub body: String,
}

impl Task {
    /// The task `name` (the file stem) of the file text `raw`.
    pub fn parse(name: &str, raw: &str) -> Task {
        let text = universal_newlines(raw);
        let fm = frontmatter::parse_check(&text).unwrap_or_default();
        let body = strip(frontmatter::check_body(&text)).to_string();
        Task { name: name.to_string(), fm, body }
    }

    /// `tasks/<name>.md`.
    pub fn rel(&self) -> String {
        format!("{TASKS_DIR}/{}.md", self.name)
    }

    fn text(&self, key: &str) -> &str {
        match self.fm.get(key) {
            Some(Value::Text(t)) => t,
            _ => "",
        }
    }

    fn list(&self, key: &str) -> Vec<String> {
        match self.fm.get(key) {
            Some(Value::List(items)) => items.clone(),
            _ => Vec::new(),
        }
    }

    /// The `status:` text ("" when absent or a list: no status test matches it).
    pub fn status(&self) -> &str {
        self.text("status")
    }

    /// The status as `list` prints it: the value (a list as Python shows it), `?` when empty.
    pub fn status_shown(&self) -> String {
        shown(self.fm.get("status"))
    }

    /// The `paper:` text ("" when absent).
    pub fn paper(&self) -> &str {
        self.text("paper")
    }

    /// The paper as `list` prints it.
    pub fn paper_shown(&self) -> String {
        shown(self.fm.get("paper"))
    }

    pub fn allowed(&self) -> Vec<String> {
        self.list("allowed")
    }

    pub fn done(&self) -> Vec<String> {
        self.list("done")
    }

    pub fn web(&self) -> Vec<String> {
        self.list("web")
    }

    /// `int(v)` when `ocr_pages` is a text of digits, else 0.
    pub fn ocr_pages(&self) -> u64 {
        int_of_digits(self.text("ocr_pages")).unwrap_or(0)
    }
}

fn shown(v: Option<&Value>) -> String {
    match v {
        Some(v) if v.truthy() => v.py_str(),
        _ => "?".into(),
    }
}

/// The errors `literarthur check` finds in one task file (`f`: its path as the message names it;
/// `raw`: its text), the rules `run` applies to skip an invalid task before it starts. One more rule
/// than the check's (and than tasks.py's): the launcher must be able to set the status it reads,
/// see [`status_rewrite_error`].
pub fn task_errors(f: &str, raw: &str) -> Vec<String> {
    let mut errors = crate::check::task_text_errors(f, &universal_newlines(raw));
    if errors.is_empty() {
        errors.extend(status_rewrite_error(raw).map(|e| format!("{f}: {e}")));
    }
    errors
}

/// Why [`set_status_text`] cannot set the status of a task file the parser reads (`Task::parse`
/// reads lines ended by CR too): a frontmatter it cannot find (lines ended by a lone CR), or a
/// rewritten `status:` line other than the one read (two `status:` lines: the last one is read, the
/// first rewritten). tasks.py ran such a task and then failed or left a stale status; it is now
/// skipped as invalid before its agent starts. None when every status write lands.
pub fn status_rewrite_error(raw: &str) -> Option<String> {
    for status in ["running", "failed"] {
        match set_status_text(raw, status) {
            Err(e) => return Some(format!("the launcher cannot rewrite its status line ({e} at LF or CRLF line ends)")),
            Ok(text) if Task::parse("", &text).status() != status => {
                return Some("the launcher would rewrite another `status:` line than the one it reads (more than one `status:` line?)".into())
            }
            Ok(_) => {}
        }
    }
    None
}

/// The task file text `raw` with its `status:` line set to `status`, as tasks.py's `set_status`
/// rewrote it: the frontmatter block runs from the opening `---` line to the first `\n---` after
/// it; its first line that starts with `status:` is replaced up to its line feed (a carriage return
/// before it goes too); the rest is kept byte for byte. Err: `no frontmatter` or `no status field`.
pub fn set_status_text(raw: &str, status: &str) -> Result<String, &'static str> {
    let start = if raw.starts_with("---\r\n") {
        5
    } else if raw.starts_with("---\n") {
        4
    } else {
        return Err("no frontmatter");
    };
    let close = raw[start..].find("\n---").map(|i| start + i).ok_or("no frontmatter")?;
    let end = if close > start && raw.as_bytes()[close - 1] == b'\r' { close - 1 } else { close };
    let head = &raw[start..end];
    let mut at = 0;
    for line in head.split_inclusive('\n') {
        if line.starts_with("status:") {
            let len = line.strip_suffix('\n').map_or(line.len(), str::len);
            return Ok(format!("{}status: {status}{}", &raw[..start + at], &raw[start + at + len..]));
        }
        at += line.len();
    }
    Err("no status field")
}

// ---- permissions and the agent's command line ------------------------------------

fn is_crossref(domain: &str) -> bool {
    let d = strip(domain).to_lowercase();
    CROSSREF_DOMAINS.contains(&d.as_str())
}

/// `[A-Za-z0-9_.-]+`: a folder name a shell reads as it is.
pub fn plain_folder(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

/// The task's `web` domains reached with WebFetch: every one but Crossref's (see [`CROSSREF_RULES`]).
pub fn webfetch_domains(task: &Task) -> Vec<String> {
    task.web().into_iter().filter(|d| !is_crossref(d)).collect()
}

/// The permission rules of one task: reads, the shell commands, scoped edits, scoped web.
pub fn allowed_tools(task: &Task) -> Vec<String> {
    let mut rules: Vec<String> = READ_TOOLS.iter().chain(BASH_RULES.iter()).map(|s| s.to_string()).collect();
    if task.ocr_pages() > 0 {
        rules.push(OCR_RULE.into());
    }
    let web = task.web();
    if web.iter().any(|d| is_crossref(d)) {
        rules.extend(CROSSREF_RULES.iter().map(|s| s.to_string()));
    }
    let allowed = task.allowed();
    let paper = task.paper();
    if plain_folder(paper) && allowed.contains(&format!("{PAPERS_DIR}/{paper}/{paper}.lite.md")) {
        // that one paper's text: no `--all`, `--force`, `--root`
        rules.push(format!("Bash(literarthur build lite {paper})"));
    }
    if plain_folder(paper) && allowed.contains(&format!("{PAPERS_DIR}/{paper}/records.yaml")) {
        // read-only
        rules.push(format!("Bash(literarthur records validate {PAPERS_DIR}/{paper}/records.yaml)"));
    }
    if plain_folder(paper) && allowed.contains(&format!("{PAPERS_DIR}/{paper}/figures.yaml")) {
        // that one paper's figures: list and tag, or (a digitising task) list, prepare and import
        let verbs: &[&str] = if digitises(task) { &["list", "prepare", "import"] } else { &["list", "tag"] };
        rules.extend(verbs.iter().map(|verb| format!("Bash(literarthur figures {verb} {paper} *)")));
        rules.push(format!("Bash(literarthur figures list {paper})"));
        if digitises(task) {
            rules.push(format!("Bash(literarthur figures prepare {paper})"));
            rules.push(DIGIPLOT_MCP_RULE.into());
            rules.push("Bash(literarthur issue file *)".into());
        }
    }
    // Edit(glob) covers every file-writing tool (Write included); a Write(glob) rule is ignored by claude.
    rules.extend(allowed.iter().map(String::as_str).chain([ISSUE_GLOB]).map(|g| format!("Edit({g})")));
    rules.extend(webfetch_domains(task).into_iter().map(|d| format!("WebFetch(domain:{d})")));
    rules
}

/// The `claude -p` command line of a task (the prompt goes in on stdin); `claude` is the program,
/// `issue_day` the date the agent's issues carry (the batch date).
pub fn agent_command(task: &Task, claude: &str, budget: f64, issue_day: &str) -> Vec<String> {
    let mut tools = vec!["Read", "Glob", "Grep", "Edit", "Write", "Bash"];
    if !webfetch_domains(task).is_empty() {
        tools.push("WebFetch");
    }
    let rules = allowed_tools(task);
    let commands: Vec<&str> = rules.iter().filter_map(|r| r.strip_prefix("Bash(").map(|c| &c[..c.len() - 1])).collect();
    let writable: Vec<String> = task.allowed().into_iter().chain([ISSUE_GLOB.to_string()]).collect();
    let name = &task.name;
    // `paper: {task.paper}` is not interpolated: tasks.py wrote it so (not an f-string), kept byte for byte.
    let notes = format!(
        "You run unattended as the batch task {name} in this git worktree. Follow AGENTS.md. \
         Write only files matching: {}. \
         Do not run git; the launcher commits. \
         The only shell commands allowed are these patterns, run as written from the worktree root: \
         {}. Any other shell command is denied. A denial refuses that one \
         command only: the shell is still available, so run the allowed ones, and always run \
         literarthur check before you finish. \
         If you cannot finish, stop and file an issue instead of guessing: write it by hand with the \
         Write tool as issues/{issue_day}_SLUG.md (SLUG: lowercase words joined by hyphens; add -2 \
         if the name exists), with the frontmatter status: open, paper: {{task.paper}}, \
         task: {name}, then a # title line and the body (format: issues/README.md). \
         Do not try to call file_issue: python -c is not allowed.",
        writable.join(", "),
        commands.join("; "),
    );
    let notes = one_plain_line(&notes);
    [
        claude,
        "-p",
        "--restricted", // ignores user/project/local settings files; file tools stay in the cwd
        "--permission-mode",
        "dontAsk",
        "--tools",
        &tools.join(","),
        "--allowedTools",
        &rules.join(","),
        "--disallowedTools",
        "Bash(git *)",
        "--max-budget-usd",
        &crate::digitise::fmt_g(budget, 6),
        "--strict-mcp-config",
        "--no-session-persistence",
        "--append-system-prompt",
        &notes,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// Does the task digitise the figures of its paper? It may write that paper's `digitised/` files.
pub fn digitises(task: &Task) -> bool {
    let paper = task.paper();
    plain_folder(paper) && task.allowed().contains(&format!("{PAPERS_DIR}/{paper}/{DIGITISED_GLOB}"))
}

/// The `claude` MCP config naming digiplot's MCP server, started with no arguments (Headless mode).
/// `exe` is the path of `digiplot-mcp`. `claude -p --restricted --strict-mcp-config` sees no MCP
/// server of the user's configuration, so a digitising task names this one explicitly.
pub fn digiplot_mcp_config(exe: &str) -> String {
    serde_json::json!({"mcpServers": {DIGIPLOT_MCP_SERVER: {"command": exe, "args": []}}}).to_string()
}

/// `command` (from [`agent_command`]) with `--mcp-config <file>` after `--strict-mcp-config`.
pub fn with_mcp_config(mut command: Vec<String>, file: &str) -> Vec<String> {
    let at = command.iter().position(|a| a == "--strict-mcp-config").map_or(command.len(), |i| i + 1);
    command.splice(at..at, ["--mcp-config".to_string(), file.to_string()]);
    command
}

/// `re.sub(r'["%\r\n]+', " ", text)`: one plain line, safe through a Windows .cmd shim.
fn one_plain_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = false;
    for c in text.chars() {
        if matches!(c, '"' | '%' | '\r' | '\n') {
            if !run {
                out.push(' ');
            }
            run = true;
        } else {
            out.push(c);
            run = false;
        }
    }
    out
}

// ---- the guardrail's path rules ---------------------------------------------------

/// Does the POSIX-style `path` match the glob `pattern`? `*` and `?` stay inside one folder, `**`
/// crosses folders (the rules of the `Edit(<glob>)` permissions).
pub fn glob_match(pattern: &str, path: &str) -> bool {
    let pattern = pattern.strip_prefix("./").unwrap_or(pattern);
    let mut rx = String::from("^(?:");
    let mut rest = pattern;
    while let Some(c) = rest.chars().next() {
        if let Some(r) = rest.strip_prefix("**/") {
            rx.push_str("(?:.*/)?");
            rest = r;
        } else if let Some(r) = rest.strip_prefix("**") {
            rx.push_str(".*");
            rest = r;
        } else {
            match c {
                '*' => rx.push_str("[^/]*"),
                '?' => rx.push_str("[^/]"),
                _ => rx.push_str(&regex::escape(c.encode_utf8(&mut [0; 4]))),
            }
            rest = &rest[c.len_utf8()..];
        }
    }
    rx.push_str(")$");
    Regex::new(&rx).is_ok_and(|r| r.is_match(path))
}

/// The paths the launcher itself rewrites for a task.
pub fn launcher_paths(task: &Task) -> Vec<String> {
    let mut v = vec![task.rel()];
    v.extend(GENERATED.iter().chain(DB_FILES.iter()).map(|s| s.to_string()));
    v
}

/// The paths of `entries` (status, path) that match neither the task's `allowed` globs nor a
/// launcher path. issues/*.md is open to new files only: an edit or a deletion there is a stray.
pub fn stray_paths(task: &Task, entries: &[(String, String)]) -> Vec<String> {
    let ok: Vec<String> = task.allowed().into_iter().chain(launcher_paths(task)).collect();
    entries
        .iter()
        .filter(|(s, p)| !ok.iter().any(|g| glob_match(g, p)) && !(s == "A" && glob_match(ISSUE_GLOB, p)))
        .map(|(_, p)| p.clone())
        .collect()
}

/// The new issues the agent filed, when that is all it did: only new issues/*.md files besides the
/// task file, INDEX.md and library.bib. Empty when it changed any other path, touched an existing
/// issue (README included), or filed nothing.
pub fn stopped_by_agent(task: &Task, entries: &[(String, String)]) -> Vec<String> {
    let launcher = launcher_paths(task);
    let issues: Vec<&(String, String)> = entries.iter().filter(|(_, p)| glob_match(ISSUE_GLOB, p)).collect();
    let others = entries.iter().any(|e| !launcher.contains(&e.1) && !issues.contains(&e));
    if others || issues.iter().any(|(s, _)| s != "A") {
        return Vec::new();
    }
    issues.into_iter().map(|(_, p)| p.clone()).collect()
}

/// The commit message of a task's commit.
pub fn commit_message(task: &Task, summary: &str) -> String {
    format!("task: {} ({summary})\n\nTask: {}\n", task.name, task.rel())
}

/// `" ".join(str(text).split())[:limit]`.
pub fn one_line(text: &str, limit: usize) -> String {
    pytext::head(&pytext::split(text).collect::<Vec<_>>().join(" "), limit)
}

/// `", ".join(items[:5])` plus ` (+N more)` past five.
pub fn first_five(items: &[String]) -> String {
    let head = items.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
    if items.len() > 5 {
        format!("{head} (+{} more)", items.len() - 5)
    } else {
        head
    }
}

// ---- the batch -----------------------------------------------------------------

/// `^\d{4}-\d{2}-\d{2}$` as Python's `re.match` reads it (`\d` any decimal digit, `$` also before a
/// final line feed).
pub fn valid_date(date: &str) -> bool {
    let d = date.strip_suffix('\n').unwrap_or(date);
    let chars: Vec<char> = d.chars().collect();
    chars.len() == 10 && chars.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == '-' } else { digit_value(*c).is_some() })
}

/// Why `run` skips a queued task: its file is invalid (it spends nothing), or its OCR pages would
/// take the running total past the cap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Skip {
    Invalid,
    Cap { spent: u64, pages: u64, cap: u64 },
}

impl Skip {
    /// The note of the report row.
    pub fn note(&self) -> String {
        match self {
            Skip::Invalid => "skipped: invalid task file (run literarthur check)".into(),
            Skip::Cap { spent, pages, cap } => format!("skipped: {spent} + {pages} OCR pages would pass the cap of {cap}"),
        }
    }
}

/// The decisions of `run` over its queued tasks, in its order, each (valid, OCR pages): None runs
/// it, else why it is skipped. A task that runs spends its pages whatever its outcome.
pub fn plan(tasks: &[(bool, u64)], cap: u64) -> Vec<Option<Skip>> {
    let mut spent = 0u64;
    tasks
        .iter()
        .map(|&(valid, pages)| {
            if !valid {
                Some(Skip::Invalid)
            } else if spent.saturating_add(pages) > cap {
                Some(Skip::Cap { spent, pages, cap })
            } else {
                spent += pages;
                None
            }
        })
        .collect()
}

/// One row of the batch report.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Row {
    pub name: String,
    pub paper: String,
    pub status: String,
    pub ocr_pages: u64,
    pub commit: String,
    pub note: String,
}

/// tasks/reports/<date>.md.
pub fn report_text(date: &str, ocr_cap: u64, spent: u64, rows: &[Row]) -> String {
    let mut lines = vec![
        format!("# Batch {date}"),
        String::new(),
        format!("- Branch: `{BATCH_PREFIX}{date}`"),
        format!("- OCR pages: {spent} spent, cap {ocr_cap} (declared `ocr_pages`, not measured)"),
        String::new(),
        "| Task | Paper | Status | OCR pages (declared) | Commit | Note |".into(),
        "|---|---|---|---|---|---|".into(),
    ];
    for r in rows {
        let note = r.note.replace('|', "/").replace('\n', " ");
        let commit = if r.commit.is_empty() { "-" } else { &r.commit };
        lines.push(format!("| {} | {} | {} | {} | {commit} | {note} |", r.name, r.paper, r.status, r.ocr_pages));
    }
    lines.join("\n") + "\n"
}

/// `1m05s`, `1h02m05s`.
pub fn duration(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    let (m, s) = (total / 60, total % 60);
    let (h, m) = (m / 60, m % 60);
    if h > 0 {
        format!("{h}h{m:02}m{s:02}s")
    } else {
        format!("{m}m{s:02}s")
    }
}

/// The progress line of a finished (or skipped) task: `[i/N] <status:7> <name>[ (took)] <commit> <note>`, right-stripped.
pub fn progress_line(i: usize, n: usize, row: &Row, took: Option<&str>) -> String {
    let took = took.map(|t| format!(" ({t})")).unwrap_or_default();
    let line = format!("[{i}/{n}] {:<7} {}{took} {} {}", row.status, row.name, row.commit, row.note);
    pytext::rstrip(&line).to_string()
}

/// The `status counts` summary of a batch: `N status`, by status name.
pub fn summary(rows: &[Row]) -> String {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for r in rows {
        *counts.entry(r.status.as_str()).or_default() += 1;
    }
    counts.iter().map(|(s, n)| format!("{n} {s}")).collect::<Vec<_>>().join(", ")
}

// ---- accept / reject ---------------------------------------------------------------

/// `^Task: tasks/([^/\s]+)\.md\s*$` (multi-line): the task a commit message names.
pub fn trailer_task(message: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?m)^Task: tasks/([^/\s]+)\.md\s*$").expect("trailer"));
    re.captures(message).map(|c| c[1].to_string())
}

/// `^task: .+ \((done|failed)\)$`: the outcome a task commit's subject names.
pub fn subject_outcome(subject: &str) -> Option<&'static str> {
    let s = subject.strip_suffix('\n').unwrap_or(subject);
    let rest = s.strip_prefix("task: ")?;
    let (outcome, name) = if let Some(n) = rest.strip_suffix(" (done)") {
        ("done", n)
    } else {
        ("failed", rest.strip_suffix(" (failed)")?)
    };
    (!name.is_empty() && !name.contains('\n')).then_some(outcome)
}

/// The task names a report lists: `^\| ([\w.\-]+) \|` (multi-line).
pub fn report_names(report: &str) -> Vec<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?m)^\| ([\p{L}\p{N}_.\-]+) \|").expect("report row"));
    re.captures_iter(report).map(|c| c[1].to_string()).collect()
}

// ---- generate: the texts --------------------------------------------------------------

/// `hashlib.sha1("\0".join(parts)).hexdigest()[:6]`.
pub fn short_hash(parts: &[&str]) -> String {
    sha1_hex(parts.join("\0").as_bytes())[..6].to_string()
}

/// The `done` command of a task about one paper: `literarthur check` limited to that folder. The
/// command goes through the shell, so a folder name is accepted only when it is plain; Err is why.
pub fn check_paper_done(folder: &str) -> Result<String, String> {
    if !plain_folder(folder) {
        return Err(format!("the folder name {} is not plain (only letters, digits, `_`, `.`, `-`)", pytext::repr_str(folder)));
    }
    Ok(format!("literarthur check --paper {folder}"))
}

/// `[^,\[\]\r\n#]+`: a value the flat frontmatter reader reads back as written.
fn plain_value(value: &str) -> bool {
    !value.is_empty() && !value.chars().any(|c| matches!(c, ',' | '[' | ']' | '\r' | '\n' | '#'))
}

/// The text of a new queued task file. Err: a value the frontmatter cannot hold (`not a plain
/// frontmatter value: '<v>'`).
pub fn task_file_text(paper: &str, allowed: &[String], done: &[String], ocr_pages: u64, body: &str, web: &[String]) -> Result<String, String> {
    for value in std::iter::once(paper).chain(allowed.iter().map(String::as_str)).chain(done.iter().map(String::as_str)).chain(web.iter().map(String::as_str)) {
        if !plain_value(value) {
            return Err(format!("not a plain frontmatter value: {}", pytext::repr_str(value)));
        }
    }
    let mut lines = vec![
        "---".to_string(),
        "status: queued".into(),
        format!("paper: {paper}"),
        format!("allowed: [{}]", allowed.join(", ")),
        format!("done: [{}]", done.join(", ")),
        format!("ocr_pages: {ocr_pages}"),
    ];
    if !web.is_empty() {
        lines.push(format!("web: [{}]", web.join(", ")));
    }
    lines.extend(["---".to_string(), strip(body).to_string(), String::new()]);
    Ok(lines.join("\n"))
}

/// A ruling line of a decided issue: `primary: <tag>` or `rename: <folder>` (a list bullet allowed,
/// case-insensitive verb): (verb in lower case, target).
pub fn ruling(text: &str) -> Option<(String, String)> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(?im)^[ \t]*(?:[-*][ \t]+)?(primary|rename)[ \t]*:[ \t]*([\p{L}\p{N}_.\-]+)[ \t]*$").expect("ruling")
    });
    re.captures(text).map(|c| (c[1].to_lowercase(), c[2].to_string()))
}

/// The text of an issue's `## Decision` section (after its last heading outside code fences), or None.
pub fn decision_text(text: &str) -> Option<String> {
    let lines = splitlines(text);
    let mut fenced = false;
    let mut head = None;
    for (n, line) in lines.iter().enumerate() {
        let lead = line.trim_start_matches(is_space);
        if lead.starts_with("```") || lead.starts_with("~~~") {
            fenced = !fenced;
        } else if !fenced && pytext::rstrip(line) == crate::issues::DECISION_HEADING {
            head = Some(n);
        }
    }
    head.map(|h| strip(&lines[h + 1..].join("\n")).to_string())
}

/// The task name of the PDF file `pdf_name` (stem `stem`) an ingestion task is made for.
pub fn ingest_task_name(stem: &str, pdf_name: &str) -> String {
    format!("ingest-{}-{}", pytext::head(&slugify(stem), 40), short_hash(&[pdf_name]))
}

/// `re.sub(r"[^\w.\-]+", "_", stem).strip("_")[:80] or "new_paper"`: the `paper:` of an ingestion task.
pub fn ingest_paper(stem: &str) -> String {
    let mut out = String::new();
    let mut run = false;
    for c in stem.chars() {
        if is_word(c) || c == '.' || c == '-' {
            out.push(c);
            run = false;
        } else if !run {
            out.push('_');
            run = true;
        }
    }
    let p = pytext::head(out.trim_matches('_'), 80);
    if p.is_empty() { "new_paper".into() } else { p }
}

/// A PDF name a task cannot carry (a quote, `%` or line break would break the agent's command line).
pub fn unsafe_pdf_name(name: &str) -> bool {
    name.contains(['"', '%', '\r', '\n'])
}

/// The path of a loose PDF of the user's `papers/`, from the batch worktree.
pub fn pdf_relpath(pdf_name: &str) -> String {
    let ups = WORKTREES_DIR.split('/').count() + 1;
    let mut parts = vec![".."; ups];
    parts.extend([PAPERS_DIR, pdf_name]);
    parts.join("/")
}

/// The body of an ingestion task.
pub fn ingestion_body(pdf_name: &str, relpath: &str) -> String {
    format!(
        "Ingest one new paper into this knowledge base: the PDF `{pdf_name}`, dropped loose in the user's `papers/`.
Follow `{INGEST_SKILL}` (and AGENTS.md), with these changes because you run unattended in a batch worktree:

- The PDF is not in this worktree (PDFs are gitignored). It is in the user's checkout, three folders up from
  here: `{relpath}`. Step 1 (the scan) and step 2 (go / no-go) are done: the user queued this task and set the
  OCR page budget. Convert only this PDF.
- Step 3: run `literarthur ocr \"{relpath}\" -o papers --dry-run` first, then the same command
  without `--dry-run`. `-o papers` writes `papers/<Year>_<Author>_<keywords>/` here, in the worktree; the command
  also moves the PDF into that folder's `not_to_use/`. Never pass `--force`. Never read or print the API key.
- Step 4 (DOI, duplicates): look the DOI up with `{CROSSREF_CLI} work <DOI>` (which also gives volume, issue,
  pages, publisher and URL), find a missing DOI with `{CROSSREF_CLI} search \"<title>\"` and get its BibTeX with
  `{CROSSREF_CLI} bibtex <DOI>`. Use WebFetch on `https://doi.org/<DOI>` only when the command exits 3 (the DOI is
  not on Crossref); curl is not available. If the DOI is already in `library.bib` or in
  another card, this PDF is a duplicate: write no card, and file an issue (`issues/README.md`) naming both
  folders; the launcher will then reject the task, which is what is wanted.
- Step 5 (the PDF store) is not yours: the store is outside this worktree. Leave the PDF in `not_to_use/` and
  `assets/ocr.json` where they are (both gitignored); the user moves them to the store after accepting the batch.
- Step 6: write `card.md`. Use only the tags of the AGENTS.md list and never edit AGENTS.md: when the paper needs a
  tag the list lacks, file an issue. When the Primary tag (the first tag) is genuinely doubtful, file an issue instead of asking.
- Step 7 (records): write `records.yaml` as the skill says, unverified. Do not run `literarthur build db`: you may not, and the
  launcher rebuilds `records.sql` and `records.sqlite` itself.
- Step 8: run `literarthur build index` and `literarthur build bib`, then `literarthur check --new`
  until it prints OK. It checks only the paper folder you added, so a failure elsewhere in the base is not yours to fix.
- Step 9 (the report): skip it. Say nothing but what the launcher needs: the folder you wrote and any issue filed.
"
    )
}

/// What a decided issue asks: (`allowed` globs, the instruction), for the verbs `primary`,
/// `ruling` (free text) and `rename`; `base` is `papers/<folder>`.
pub fn issue_todo(verb: &str, target: &str, base: &str, folder: &str) -> (Vec<String>, String) {
    match verb {
        "primary" => (
            vec![format!("{base}/card.md")],
            format!(
                "Make `{target}` the Primary tag of `{base}/card.md`: the first entry of its `tags:` list. Move it \
                 to the front if the card has it, add it there if not, and keep the other tags in their order. \
                 The paper keeps its folder; the card has no `topic:` field."
            ),
        ),
        "ruling" => (
            // the two texts only so that `literarthur build lite` may rewrite them after a corrections.yaml change
            vec![
                format!("{base}/card.md"),
                format!("{base}/corrections.yaml"),
                format!("{base}/records.yaml"),
                format!("{base}/{folder}.lite.md"),
                format!("{base}/{folder}.si.lite.md"),
            ],
            format!(
                "The ruling is the text of the issue's `## Decision` section, in the user's own words. Carry it out \
                 by editing only the paper's `card.md`, `corrections.yaml` and `records.yaml`. Never edit a `.lite.md` \
                 by hand: after a `corrections.yaml` change run `literarthur build lite {folder}`, which \
                 rewrites it. If the ruling needs anything else (another file, a tag added to tags.toml, a \
                 synthesis page, a folder rename), or you cannot tell what it asks, change nothing and file an issue \
                 that says why."
            ),
        ),
        _ => (
            vec![format!("{base}/**"), format!("{PAPERS_DIR}/{target}/**")],
            format!(
                "Rename the folder `{base}` to `{PAPERS_DIR}/{target}`: the paper's files keep their relative \
                 paths, and `{folder}.lite.md` becomes `{target}.lite.md`, and a supplement's `{folder}.si.lite.md` \
                 becomes `{target}.si.lite.md` (`literarthur check` wants both named after their folder). Leave the card's `key:` as it is. You have no tool to delete or move a file: \
                 if you cannot finish the rename, stop and file an issue instead of leaving two folders."
            ),
        ),
    }
}

/// The body of a decided issue's task; `issue_name` is the issue's file name, `paper` its `paper:`
/// value, `text` the whole issue.
pub fn issue_body(issue_name: &str, paper: &str, todo: &str, done: &str, text: &str) -> String {
    format!(
        "Carry out the ruling the user wrote in `{ISSUES_DIR}/{issue_name}` for the paper `{paper}`.\n\n\
         {todo}\n\nWrite only the allowed paths; do not edit the issue (the user marks it `done` after \
         reviewing your work). Run `{done}` when done: it must \
         print OK.\n\n\
         The issue, as the user left it:\n\n{}\n",
        strip(text)
    )
}

/// The steps of a fix task, by check failure kind, in their order.
fn fix_step(kind: &str, card: &str, lite: &str, folder: &str, tags: &str) -> String {
    match kind {
        crate::check::KIND_CARD_FIELD => format!(
            "Fill every missing field in `{card}`. Take each value from the paper itself (the first \
             page of its `.lite.md`, `assets/references.md`) or, for a DOI, from `{CROSSREF_CLI} work <DOI>` or \
             `{CROSSREF_CLI} search \"<title>\"` when the task has Crossref access; never guess. `doi: none` when the paper prints no DOI. The card format is step 6 of \
             `{INGEST_SKILL}`. When a value cannot be found, stop and file an issue."
        ),
        crate::check::KIND_STALE_TAG => format!(
            "Fix the tags of `{card}`. A tag the list lacks is replaced by the list tag that means the \
             same, or dropped when another tag already says it; the list is `tags.toml`, which \
             you must not edit. The tags in the list: {tags}. When the paper truly needs a tag that is not in the \
             list, stop and file an issue."
        ),
        _ => format!(
            "The paper's `corrections.yaml` is valid but its `.lite.md` does not carry the corrections. Run \
             `literarthur build lite {folder}` (from this worktree's root); it rewrites \
             `{lite}` (and the supplement's `.si.lite.md`, when the paper has one). When it reports a difference and writes nothing, the text was edited by hand or the correction \
             no longer matches: stop and file an issue; never edit the `.lite.md` or `corrections.yaml` yourself."
        ),
    }
}

/// A fix task for the mechanical failures of one paper: (name, allowed, done, body). `kinds` maps a
/// kind to its messages; `tags` is the tag list as (name, description), sorted by name. Err: the
/// folder name is not plain.
pub fn fix_task(paper: &str, kinds: &BTreeMap<String, Vec<String>>, tags: &[(String, String)]) -> Result<(String, Vec<String>, Vec<String>, String), String> {
    let mut messages: Vec<&str> = kinds.values().flatten().map(String::as_str).collect();
    messages.sort_unstable();
    let mut parts = vec![paper];
    parts.extend(messages.iter().copied());
    let name = format!("fix-{}-{}", pytext::head(&slugify(paper), 40), short_hash(&parts));
    let done = check_paper_done(paper)?;
    let folder = format!("{PAPERS_DIR}/{paper}");
    let lite = format!("{folder}/{paper}.lite.md");
    let card = format!("{folder}/card.md");
    let has = |k: &str| kinds.contains_key(k);
    let mut allowed = Vec::new();
    if has(crate::check::KIND_CARD_FIELD) || has(crate::check::KIND_STALE_TAG) {
        allowed.push(card.clone());
    }
    if has(crate::check::KIND_CORRECTION_STALE) {
        // build lite rewrites both
        allowed.extend([lite.clone(), format!("{folder}/{paper}.si.lite.md")]);
    }
    let tag_list = tags.iter().map(|(n, d)| if d.is_empty() { n.clone() } else { format!("{n} ({d})") }).collect::<Vec<_>>().join(", ");
    let steps = MECHANICAL
        .iter()
        .filter(|k| has(k))
        .enumerate()
        .map(|(i, k)| format!("{}. {}", i + 1, fix_step(k, &card, &lite, paper, &tag_list)))
        .collect::<Vec<_>>()
        .join("\n");
    let listing = messages.iter().map(|m| format!("- {m}")).collect::<Vec<_>>().join("\n");
    let what = if messages.len() == 1 { "a problem" } else { "problems" };
    let body = format!(
        "`literarthur check` reports {what} with the paper `{paper}` that can be fixed from the base itself:\n\n{listing}\n\n{steps}\n\n\
         Write only the allowed paths. Run `{done}` when done: it must print OK.\n"
    );
    Ok((name, allowed, vec![done], body))
}

/// The title and body of the issue filed for a check failure that needs the user's judgement.
pub fn check_issue(paper: Option<&str>, kind: &str, messages: &[String], note: &str) -> (String, String) {
    let mut parts = vec![kind];
    parts.extend(messages.iter().map(String::as_str));
    let title = format!("Check failure: {kind}{} ({})", paper.map(|p| format!(" in {p}")).unwrap_or_default(), short_hash(&parts));
    let listing = messages.iter().map(|m| format!("- {m}")).collect::<Vec<_>>().join("\n");
    let note = if note.is_empty() { String::new() } else { format!("\n\n{note}") };
    let body = format!("`literarthur check` reports a failure ({kind}) that no agent can repair from the base alone:\n\n{listing}{note}\n\nThe user rules on it.");
    (title, body)
}

/// The title and body of the issue filed when no task can be made because a folder name is not
/// safe in a shell command.
pub fn unsafe_folder_issue(source: &str, reason: &str) -> (String, String) {
    let title = format!("Cannot generate a task for {source} ({})", short_hash(&[source, reason]));
    let body = format!(
        "`literarthur tasks generate` made no task for {source}: {reason}. A task's `done` command runs through the \
         shell, so it is built only for folder names of letters, digits, `_`, `.` and `-`. Rename the folder \
         (it needs a task or your own hands), then run `generate` again."
    );
    (title, body)
}

/// The note of the issues of a paper whose failures are not all mechanical.
pub const MIXED_NOTE: &str = "No fix task was made for this paper: it also has failures that need your judgement, and a \
                              fix task could not make its own check pass while they stand.";

/// A check message with the checkout's path (`root`, resolved) taken off and `\` made `/`, so it
/// reads the same on every machine.
pub fn relative_message(root: &str, sep: char, message: &str) -> String {
    let mut m = message.replace(&format!("{root}{sep}"), "");
    m = m.replace(&format!("{root}/"), "");
    m.replace('\\', "/")
}

/// The card keys a synthesis page cites, in order of first use. Fenced blocks and code spans are
/// not read.
pub fn cited_keys(text: &str) -> Vec<String> {
    static SPAN: OnceLock<Regex> = OnceLock::new();
    static KEY: OnceLock<Regex> = OnceLock::new();
    let body = without_fences(text);
    let body = SPAN.get_or_init(|| Regex::new(r"`[^`\n]*`").expect("span")).replace_all(&body, "");
    let mut keys: Vec<String> = Vec::new();
    for c in KEY.get_or_init(|| Regex::new(r"\[@([^\]\s,#]+)").expect("key")).captures_iter(&body) {
        if !keys.iter().any(|k| k == &c[1]) {
            keys.push(c[1].to_string());
        }
    }
    keys
}

/// `re.sub(r"^(```|~~~).*?^\1[ \t]*$", "", text, flags=re.S | re.M)`.
fn without_fences(text: &str) -> String {
    let line_start = |i: usize| i == 0 || text.as_bytes()[i - 1] == b'\n';
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if line_start(i) {
            if let Some(fence) = ["```", "~~~"].into_iter().find(|f| text[i..].starts_with(f)) {
                // the earliest later line that opens with the same fence and holds nothing else but blanks
                let mut q = i + 3;
                let mut found = None;
                while let Some(nl) = text[q..].find('\n') {
                    q += nl + 1;
                    if text[q..].starts_with(fence) {
                        let after = &text[q + 3..];
                        let blanks = after.len() - after.trim_start_matches([' ', '\t']).len();
                        let end = q + 3 + blanks;
                        if end == text.len() || text.as_bytes()[end] == b'\n' {
                            found = Some(end);
                            break;
                        }
                    }
                }
                if let Some(end) = found {
                    i = end;
                    continue;
                }
            }
        }
        let c = text[i..].chars().next().expect("char");
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// The name of the records task of a paper folder.
pub fn records_task_name(folder: &str) -> String {
    format!("records-{}-{}", pytext::head(&slugify(folder), 40), short_hash(&[folder]))
}

/// The `done` commands of a records task: the file exists and parses, and the paper checks. Err:
/// the folder name is not plain.
pub fn records_done(folder: &str) -> Result<Vec<String>, String> {
    Ok(vec![format!("literarthur records validate {PAPERS_DIR}/{folder}/records.yaml"), check_paper_done(folder)?])
}

/// The body of a records task: `page` is the synthesis page the question comes from ("" for none).
pub fn records_body(folder: &str, key: &str, question: &str, page: &str, done: &str) -> String {
    let where_ = if page.is_empty() { String::new() } else { format!("The question comes from the synthesis page `{page}`.\n\n") };
    format!(
        "Extract the records of one paper, `{PAPERS_DIR}/{folder}/` (key `{key}`), which has no `records.yaml` yet. \
         A synthesis question needs its numbers:\n\n> {question}\n\n{where_}\
         Follow `{INGEST_SKILL}` step 7 and AGENTS.md, section Records (the schema is in the docs of \
         `crates/core/src/records.rs`):\n\n\
         - Read `{PAPERS_DIR}/{folder}/card.md` and `{PAPERS_DIR}/{folder}/{folder}.lite.md`. Record the rate \
         constants, G-values, beam parameters and findings that bear on the question, each with the PDF page \
         whose `<!-- page N -->` marker holds it, in the paper's own units, with its conditions.\n\
         - Never set or change `verified`, nor edit a record that has it: an unattended task never does; it is set \
         only interactively, after a PDF check. When the OCR of a value looks garbled, leave that record out and file an issue \
         (`issues/README.md`).\n\
         - Write only `{PAPERS_DIR}/{folder}/records.yaml`. The launcher rebuilds `records.sql` and \
         `records.sqlite`; do not run `literarthur build db`.\n\
         - Run `literarthur records validate {PAPERS_DIR}/{folder}/records.yaml` and `{done}` until both are \
         clean. When the paper holds nothing for the question, write `schema_version: 2` and `records: []`.\n"
    )
}

/// The name of the figure-tagging task of a paper folder.
pub fn figures_tag_task_name(folder: &str) -> String {
    format!("figures-{}-{}", pytext::head(&slugify(folder), 40), short_hash(&["figures", folder]))
}

/// The files a figure-tagging task writes: `figures tag` rebuilds the records database itself.
pub fn figures_tag_allowed(folder: &str) -> Vec<String> {
    vec![format!("{PAPERS_DIR}/{folder}/figures.yaml"), DB_FILES[0].to_string(), DB_FILES[1].to_string()]
}

/// The body of a figure-tagging task.
pub fn figures_tag_body(folder: &str, key: &str) -> String {
    format!(
        "Tag the figures of one paper, `{PAPERS_DIR}/{folder}/` (key `{key}`), which has not been screened yet. \
         Follow the step \"Tag figures\" of `{INGEST_SKILL}`:\n\n\
         - Run `literarthur figures list {folder}`. For each image, Read `{PAPERS_DIR}/{folder}/assets/<id>` and its caption.\n\
         - Tag a figure with calibrated axes and data marks (line, scatter, bar); not a schematic, photo, map or diagram: \
         `literarthur figures tag {folder} <id> --name \"Fig. 3\" --kind line|scatter|bar|other --hint gvalue|rate|beam|amount|none \
         [--panels a,c] [--source si]`. The hint is the record type the y axis could feed, else `none`.\n\
         - Never extract data from a figure and never edit `figures.yaml` by hand; `figures tag` validates, writes and rebuilds \
         `records.sql` and `records.sqlite`.\n\
         - End with `literarthur figures tag {folder} --screened` (also when no figure was tagged), then run `literarthur check` \
         until it is clean.\n"
    )
}

/// The name of the digitising task of a paper folder.
pub fn figures_digitise_task_name(folder: &str) -> String {
    format!("digitise-{}-{}", pytext::head(&slugify(folder), 40), short_hash(&["digitise", folder]))
}

/// The files a digitising task writes: `figures import` rebuilds the records database itself.
pub fn figures_digitise_allowed(folder: &str) -> Vec<String> {
    let dir = format!("{PAPERS_DIR}/{folder}");
    vec![format!("{dir}/figures.yaml"), format!("{dir}/records.yaml"), format!("{dir}/{DIGITISED_GLOB}"), DB_FILES[0].to_string(), DB_FILES[1].to_string()]
}

/// The body of a digitising task: `figures` are the (image id, panel, figure name, page, kind, hint) to digitise.
pub fn figures_digitise_body(folder: &str, key: &str, task: &str, figures: &[(String, Option<String>, String, i64, String, String)]) -> String {
    let list: String = figures
        .iter()
        .map(|(id, panel, name, page, kind, hint)| {
            let panel = panel.as_ref().map_or(String::new(), |p| format!(" panel {p} (`--panel {p}`)"));
            format!("  - `{id}`{panel}: {name}, PDF page {page}, {kind}, record type hint {hint}\n")
        })
        .collect();
    let project = format!(".scratch/digiplot/{folder}.digiplot");
    format!(
        "Digitise the figures of one paper, `{PAPERS_DIR}/{folder}/` (key `{key}`), that have no Digitisation yet:\n\n{list}\n\
         Follow AGENTS.md, section Records, and digiplot's `docs/mcp.md` (Agent workflow):\n\n\
         - Run `literarthur figures prepare {folder}`: it builds the Working project `{project}`, one digiplot Figure per \
         tagged image (per panel) whose slug is the image id (`img-3`, `img-3-a`), its metadata pre-filled.\n\
         - Use the digiplot MCP tools (server `digiplot`, Headless mode) on that project: `open_project` (the absolute path of \
         `{project}` under the worktree root), `list_figures`, then for each figure above, passing `figure` (the slug) in every call: \
         `view`, `detect_axes`, `set_calibration` (tick values read from the axis labels only), `image_colours`, `add_dataset` \
         per curve, `auto_trace` or `add_points`, `view` again to check the points, `set_metadata`. Every change is saved at once; \
         do not call `export`.\n\
         - Name each dataset as its record text: the species (gvalue, amount), the reaction (rate) or the particle (beam). \
         Set `x_condition`, `x_unit` and `y_unit` in `set_metadata` from the axis labels and the caption (`record_type` is \
         pre-filled from the hint; correct it when the y axis is another quantity), and a `note` with the read-off uncertainty.\n\
         - Import each figure: `literarthur figures import {folder} <id> [--panel P] --method auto --by agent`.\n\
         - Never set `verified` (a human compares the Overlay with the page later) and never edit `figures.yaml` or `records.yaml` \
         by hand. For a figure you cannot calibrate (unreadable ticks, no axes, a figure that holds no data), do not import it: file an \
         Issue with `literarthur issue file --paper {folder} --task {task} --title \"...\" --body \"...\"`.\n\
         - Write only the files this task allows. End with `literarthur check` until it is clean.\n"
    )
}

/// One result of `generate` or `backfill`: the task (or issue title) and its outcome: `created`,
/// `exists`, `issue filed` or `skipped: <reason>`.
#[derive(Debug, Clone, PartialEq)]
pub struct Generated {
    pub name: String,
    pub outcome: String,
}

impl Generated {
    pub fn new(name: impl Into<String>, outcome: impl Into<String>) -> Generated {
        Generated { name: name.into(), outcome: outcome.into() }
    }

    pub fn skipped(name: impl Into<String>, reason: impl std::fmt::Display) -> Generated {
        Generated::new(name, format!("skipped: {reason}"))
    }
}

/// The lines `generate` and `backfill` print: one per result and a summary line.
pub fn generated_text(results: &[Generated]) -> String {
    let mut out = String::new();
    for r in results {
        if matches!(r.outcome.as_str(), "created" | "exists" | "issue filed") {
            out.push_str(&format!("{} {}\n", r.outcome, r.name));
        } else {
            out.push_str(&format!("skipped {}: {}\n", r.name, r.outcome.get(9..).unwrap_or("")));
        }
    }
    let made = results.iter().filter(|r| r.outcome == "created").count();
    let filed = results.iter().filter(|r| r.outcome == "issue filed").count();
    out.push_str(&format!(
        "generated {made} task(s), filed {filed} issue(s){}\n",
        if made > 0 { "; commit the new tasks before `run`" } else { "" }
    ));
    out
}

/// The title of an issue: its first `# ` heading line, white space collapsed.
pub fn issue_title(text: &str) -> Option<String> {
    text.split('\n').find_map(|line| line.strip_prefix("# ").filter(|t| !t.is_empty()).map(|t| pytext::split(t).collect::<Vec<_>>().join(" ")))
}

#[cfg(test)]
mod tests;
