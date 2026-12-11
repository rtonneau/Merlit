//! `literarthur ingest`: Ingest runs, the Dashboard's way to convert and index PDFs (glossary:
//! Ingest run), and the scan of the PDFs to ingest (the port of tools/base/ingest.py and of the
//! ingest-papers skill's scan.py).
//!
//! ```text
//! literarthur ingest scan [TARGET ...] [--rate USD] [--json]   list the PDFs to ingest, with costs
//! literarthur ingest new PDF [PDF ...] [--budget USD]           write a status file, print its path
//! literarthur ingest run STATUS [--budget USD] [--claude EXE] [--timeout S]
//! literarthur ingest mark STATUS INDEX [--state S] [--step T] [--folder F] [--error E]
//! literarthur ingest store FOLDER [--si]                        move the PDF to the PDF store
//! literarthur ingest duplicate FOLDER                           move a duplicate out of the base
//! ```
//!
//! A status file (`dashboard/ingest-<stamp>.json` in the state folder of the Data root, `dataroot::state_path`) is the run's selection and its
//! progress, one entry per PDF:
//!
//! ```text
//! {"started": ISO, "pid": N | null, "budget": USD, "log": REL,
//!  "entries": [{"pdf": REL, "kind": "paper" | "si", "target": FOLDER | null,
//!               "state": "queued" | "processing" | "done" | "duplicate" | "failed",
//!               "step": TEXT, "folder": FOLDER | null, "error": TEXT | null}],
//!  "final": null | {"ok": bool, "output": TEXT}}
//! ```
//!
//! `run` works through the entries in order, one headless `claude -p` agent per PDF running the
//! ingest-papers skill (section "Headless (Dashboard)") on that PDF alone, with a USD budget each.
//! The agent reports its steps with `mark`; when it ends, an entry still `processing` becomes `done`
//! if its folder has a card.md, else `failed` (with the agent's exit code and output tail). After
//! the last entry it runs `literarthur build index`, `bib`, `db` and `check` once and records the
//! result in `final`. Nothing is committed. One run at a time: `dashboard/ingest.lock` there
//! holds the launcher's PID; a lock whose process is gone is taken over.
//!
//! `store` is step 5 of the skill (move the PDF to the PDF store, copy ocr.json, never overwrite)
//! and `duplicate` moves a duplicate's new folder to `duplicates/` there, so the headless agent
//! needs no general shell.
//!
//! The scan lists the loose PDFs (every *.pdf directly in papers/, or the TARGETs) with their page
//! count (the PDF's page tree, read by hayro, else a byte scan of it), size and OCR cost, the
//! supplements (a PDF directly in a paper folder) in a table of their own, and the paper folders
//! that need backfill (a .md but no card.md). Each loose paper is checked against the base before
//! any OCR is paid for: a byte-identical PDF in the PDF store, its first DOI or a card title on its
//! first pages (the text layer, read by `crate::pdftext`), and the other loose PDFs. With `--json`,
//! one object (the Dashboard's scan): `{rate, unchecked: [TEXT], papers: [ROW], supplements: [ROW],
//! backfill: [folder]}`, ROW = `{pdf, folder, name, pages, mib, usd, note, duplicates (papers only)}`.
//!
//! Errors print `error: <message>` on standard output, exit 1, as the script did.

use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use literarthur_core::dedup as core_dedup;

use crate::pyjson::Value;

pub const PAPERS_DIR: &str = "papers";
/// The Ingest run files (status, log, lock) and the Dashboard's own files, under the state folder of the Data root.
pub const STATE_DIR: &str = "dashboard";
pub const LOCK_NAME: &str = "ingest.lock";
pub const DUPLICATES_DIR: &str = "duplicates";
pub const STATES: [&str; 5] = ["queued", "processing", "done", "duplicate", "failed"];
/// US dollars per PDF (claude --max-budget-usd).
pub const DEFAULT_BUDGET: f64 = 3.0;
/// Seconds per PDF.
pub const DEFAULT_TIMEOUT: u64 = 3600;
/// `literarthur <args>`, in this order, after the last entry.
pub const FINAL_STEPS: [&[&str]; 4] = [&["build", "index"], &["build", "bib"], &["build", "db"], &["check"]];

pub const SKILL: &str = ".claude/skills/ingest-papers/SKILL.md";
pub const INGEST: &str = "literarthur ingest";
pub const READ_TOOLS: [&str; 3] = ["Read", "Glob", "Grep"];
/// The shell commands of the headless agent; Crossref through the shared client, never WebFetch.
pub const BASH_RULES: [&str; 15] = [
    "Bash(literarthur ingest scan)",
    "Bash(literarthur ingest scan *)",
    "Bash(literarthur ocr *)",
    "Bash(literarthur settings)",
    "Bash(literarthur page *)",
    "Bash(literarthur check)",
    "Bash(literarthur check *)",
    "Bash(literarthur ingest mark *)",
    "Bash(literarthur ingest store *)",
    "Bash(literarthur ingest duplicate *)",
    "Bash(literarthur crossref work *)",
    "Bash(literarthur crossref search *)",
    "Bash(literarthur crossref bibtex *)",
    "Bash(literarthur figures list *)",
    "Bash(literarthur figures tag *)",
];
pub const EDIT_GLOBS: [&str; 3] = ["papers/**", "issues/*.md", "AGENTS.md"];
/// Only for a DOI Crossref does not know (`literarthur crossref` exits 3).
pub const WEB_DOMAINS: [&str; 1] = ["doi.org"];

/// USD per 1000 pages, Mistral pricing page, 2026-11.
pub const DEFAULT_RATE: f64 = 4.0;
/// Mistral OCR upload limit.
pub const MAX_BYTES: u64 = 50 * 1024 * 1024;

// ---- small helpers ----------------------------------------------------------------

fn io_text(e: &std::io::Error) -> String {
    let s = e.to_string();
    s.split(" (os error").next().unwrap_or(&s).to_string()
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn posix(p: &Path) -> String {
    p.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/")
}

fn is_pdf(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case("pdf"))
}

fn sort_key(p: &Path) -> String {
    crate::ocr::sort_key(p)
}

/// Python's `format(x, "g")`: 6 significant digits, trailing zeros dropped.
pub fn fmt_g(x: f64) -> String {
    if x == 0.0 {
        return "0".into();
    }
    if !x.is_finite() {
        return if x.is_nan() { "nan".into() } else if x > 0.0 { "inf".into() } else { "-inf".into() };
    }
    let sci = format!("{x:.5e}");
    let (mantissa, exp) = sci.split_once('e').expect("e");
    let exp: i32 = exp.parse().expect("exponent");
    let trim = |s: String| if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    if (-4..6).contains(&exp) {
        trim(format!("{:.*}", (5 - exp).max(0) as usize, x))
    } else {
        format!("{}e{}{:02}", trim(mantissa.to_string()), if exp < 0 { '-' } else { '+' }, exp.abs())
    }
}

/// Python's `round(x, n)` (the float nearest the decimal rounding of x's exact value).
fn round_to(x: f64, n: usize) -> f64 {
    format!("{x:.n$}").parse().unwrap_or(x)
}

/// Write a status file through a temporary file and a rename: the Dashboard may read it at any moment.
pub fn write_json(path: &Path, data: &Value) -> Result<(), String> {
    let parent = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent).map_err(|e| io_text(&e))?;
    let tmp = parent.join(format!("{}.{}.{}.tmp", name_of(path), std::process::id(), crate::ocr::stamp()));
    std::fs::write(&tmp, data.dumps_indent_n(1)).map_err(|e| io_text(&e))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        io_text(&e)
    })
}

pub fn read_json(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| io_text(&e))?;
    Value::parse(&text)
}

fn entries(data: &Value) -> Result<&Vec<Value>, String> {
    data.get("entries").and_then(Value::as_arr).ok_or_else(|| "'entries'".to_string())
}

fn entries_mut(data: &mut Value) -> Result<&mut Vec<Value>, String> {
    data.get_mut("entries").and_then(Value::as_arr_mut).ok_or_else(|| "'entries'".to_string())
}

fn text_of(entry: &Value, key: &str) -> String {
    entry.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

// ---- status file ---------------------------------------------------------------------

/// A queued entry for one PDF: a loose papers/x.pdf is a paper, papers/<folder>/x.pdf a supplement.
pub fn entry_for(root: &Path, pdf: &str) -> Result<Value, String> {
    let root = crate::ocr::resolve(root);
    let p = Path::new(pdf);
    let p = crate::ocr::resolve(&if p.is_absolute() { p.to_path_buf() } else { root.join(p) });
    let rel = p.strip_prefix(&root).map_err(|_| format!("{} is not in the subpath of {}", p.display(), root.display()))?;
    let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    if !is_pdf(&p) || parts.first().map(String::as_str) != Some(PAPERS_DIR) || !(2..=3).contains(&parts.len()) {
        return Err(format!("not a loose PDF or supplement under {PAPERS_DIR}/: {}", posix(rel)));
    }
    if !p.is_file() {
        return Err(format!("no such file: {}", posix(rel)));
    }
    let si = parts.len() == 3;
    let folder = if si { Value::str(parts[1].clone()) } else { Value::Null };
    Ok(Value::obj([
        ("pdf", Value::str(posix(rel))),
        ("kind", Value::str(if si { "si" } else { "paper" })),
        ("target", folder.clone()),
        ("state", Value::str("queued")),
        ("step", Value::str("")),
        ("folder", folder),
        ("error", Value::Null),
    ]))
}

/// Write a status file for these PDFs; its path. `stamp` defaults to the local time.
pub fn new_status(root: &Path, pdfs: &[String], budget: f64, stamp: Option<&str>) -> Result<PathBuf, String> {
    if pdfs.is_empty() {
        return Err("no PDF given".into());
    }
    let entries = pdfs.iter().map(|p| entry_for(root, p)).collect::<Result<Vec<_>, _>>()?;
    let now = chrono::Local::now();
    let stamp = stamp.map(str::to_string).unwrap_or_else(|| now.format("%Y%m%d-%H%M%S").to_string());
    let path = state_file(root, &format!("ingest-{stamp}.json"));
    let data = Value::obj([
        ("started", Value::str(now.format("%Y-%m-%dT%H:%M:%S").to_string())),
        ("pid", Value::Null),
        ("budget", Value::Float(budget)),
        ("log", Value::str(state_file(root, &format!("ingest-{stamp}.log")).to_string_lossy().into_owned())),
        ("entries", Value::Arr(entries)),
        ("final", Value::Null),
    ]);
    write_json(&path, &data)?;
    Ok(path)
}

/// Set the given fields of entry `index`; the entry.
pub fn mark(path: &Path, index: i64, state: Option<&str>, step: Option<&str>, folder: Option<&str>, error: Option<&str>) -> Result<Value, String> {
    let mut data = read_json(path)?;
    let n = entries(&data)?.len();
    if index < 0 || index as usize >= n {
        return Err(format!("no entry {index} (the file has {n})"));
    }
    if let Some(s) = state {
        if !STATES.contains(&s) {
            return Err(format!("state must be one of {}", STATES.join(", ")));
        }
    }
    let entry = &mut entries_mut(&mut data)?[index as usize];
    for (k, v) in [("state", state), ("step", step), ("folder", folder), ("error", error)] {
        if let Some(v) = v {
            entry.set(k, Value::str(v));
        }
    }
    let entry = entry.clone();
    write_json(path, &data)?;
    Ok(entry)
}

// ---- lock ----------------------------------------------------------------------------------

/// True when a process with this PID runs. Never signals it.
pub fn pid_alive(pid: i64) -> bool {
    if pid <= 0 || pid > u32::MAX as i64 {
        return false;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
        // SAFETY: plain Win32 calls on a handle this function opens and closes.
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid as u32);
            if h.is_null() {
                return false;
            }
            let mut code: u32 = 0;
            let ok = GetExitCodeProcess(h, &mut code);
            CloseHandle(h);
            ok != 0 && code == 259 // STILL_ACTIVE
        }
    }
    #[cfg(unix)]
    {
        // SAFETY: signal 0 only checks that the process exists.
        let r = unsafe { libc::kill(pid as libc::pid_t, 0) };
        r == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(not(any(windows, unix)))]
    {
        false
    }
}

/// Kill a process and its children (on Windows `claude` is a .cmd shim: killing it alone would
/// leave node running).
pub fn kill_tree(pid: u32) {
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill").args(["/T", "/F", "/PID", &pid.to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    #[cfg(unix)]
    {
        // SAFETY: SIGKILL to the process group the agent was started in.
        unsafe {
            libc::killpg(pid as libc::pid_t, libc::SIGKILL);
        }
    }
}

/// Kills a started agent's process tree when dropped while armed: every early return (an error) or
/// panic after the spawn ends the agent, as Python's `except` did.
struct KillOnDrop<'a> {
    child: &'a mut Child,
    armed: bool,
}

impl KillOnDrop<'_> {
    /// Kill the tree now and wait for the agent; nothing is left to do on drop.
    fn kill(&mut self) {
        kill_tree(self.child.id());
        let _ = self.child.wait();
        self.armed = false;
    }
}

impl Drop for KillOnDrop<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.kill();
        }
    }
}

/// The Dashboard's folder in the state folder of the Data root: Ingest run files, the lock, the
/// Selection, batch logs, the Upload record.
pub fn state_dir(root: &Path) -> PathBuf {
    crate::dataroot::state_path(root, STATE_DIR)
}

pub fn state_file(root: &Path, name: &str) -> PathBuf {
    state_dir(root).join(name)
}

fn lock_path(root: &Path) -> PathBuf {
    state_file(root, LOCK_NAME)
}

/// Write the lock with our PID; the PID of a live holder instead when there is one.
pub fn take_lock(root: &Path, alive: &dyn Fn(i64) -> bool) -> Result<Option<i64>, String> {
    let lock = lock_path(root);
    let me = std::process::id() as i64;
    if lock.is_file() {
        let held = std::fs::read_to_string(&lock).ok().and_then(|t| t.trim().parse::<i64>().ok()).unwrap_or(0);
        if held != me && alive(held) {
            return Ok(Some(held));
        }
    }
    std::fs::create_dir_all(lock.parent().expect("parent")).map_err(|e| io_text(&e))?;
    std::fs::write(&lock, me.to_string()).map_err(|e| io_text(&e))?;
    Ok(None)
}

pub fn release_lock(root: &Path) {
    let lock = lock_path(root);
    if std::fs::read_to_string(&lock).is_ok_and(|t| t.trim() == std::process::id().to_string()) {
        let _ = std::fs::remove_file(lock);
    }
}

// ---- the agent --------------------------------------------------------------------------------

/// One agent's task: its name and prompt.
#[derive(Debug, Clone)]
pub struct Job {
    pub name: String,
    pub paper: String,
    pub body: String,
}

impl Job {
    pub fn new(root: &Path, status: &Path, index: usize, entry: &Value) -> Job {
        let stem = status.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let name = format!("ingest-{}-{}", stem.strip_prefix("ingest-").unwrap_or(&stem), index + 1);
        let root = crate::ocr::resolve(root);
        let status = crate::ocr::resolve(status);
        let rel = status.strip_prefix(&root).map(posix).unwrap_or_else(|_| posix(&status));
        let (pdf, target) = (text_of(entry, "pdf"), text_of(entry, "target"));
        let what = if text_of(entry, "kind") == "si" {
            format!("the supplement {pdf} of the paper folder {target}")
        } else {
            format!("the loose PDF {pdf}")
        };
        let body = format!(
            "Ingest {what}, and nothing else, following {SKILL}, section \"Headless (Dashboard)\". \
             The status file is {rel} and your entry is index {index}: report each step with \
             `{INGEST} mark {rel} {index} --state ... --step ...`."
        );
        Job { name, paper: target, body }
    }
}

/// The `claude -p` command of an agent: its tools and the rules that scope them.
pub fn agent_command(claude: &str, budget: f64) -> Vec<String> {
    let mut rules: Vec<String> = READ_TOOLS.iter().chain(BASH_RULES.iter()).map(|s| s.to_string()).collect();
    rules.extend(EDIT_GLOBS.iter().map(|g| format!("Edit({g})")));
    rules.extend(WEB_DOMAINS.iter().map(|d| format!("WebFetch(domain:{d})")));
    let commands: Vec<&str> = rules.iter().filter_map(|r| r.strip_prefix("Bash(").and_then(|r| r.strip_suffix(')'))).collect();
    let notes = format!(
        "You run unattended, started by the Dashboard, in the main checkout. Follow AGENTS.md and {SKILL}. \
         Nobody can answer a question: never ask, decide as the Headless section says. \
         Write only files matching: {}. Do not run git. \
         The only shell commands allowed are these patterns, run as written from the repository root: {}. \
         Any other shell command is denied.",
        EDIT_GLOBS.join(", "),
        commands.join("; ")
    );
    let notes = notes.replace('"', "'").replace('%', " ").replace(['\r', '\n'], " ");
    [
        claude, "-p", "--restricted", "--permission-mode", "dontAsk",
        "--tools", "Read,Glob,Grep,Edit,Write,Bash,WebFetch",
        "--allowedTools", &rules.join(","),
        "--disallowedTools", "Bash(git *)",
        "--max-budget-usd", &fmt_g(budget),
        "--strict-mcp-config", "--no-session-persistence",
        "--append-system-prompt", &notes,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// `shutil.which`: a name on PATH (with PATHEXT on Windows), or a path with a separator.
pub fn which(name: &str) -> Option<PathBuf> {
    let exts: Vec<String> = if cfg!(windows) {
        let pathext = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        let mut v: Vec<String> = pathext.split(';').filter(|e| !e.is_empty()).map(str::to_string).collect();
        if v.iter().any(|e| name.to_lowercase().ends_with(&e.to_lowercase())) {
            v.insert(0, String::new());
        }
        v
    } else {
        vec![String::new()]
    };
    let candidates = |base: PathBuf| exts.iter().map(move |e| PathBuf::from(format!("{}{e}", base.display())));
    if name.contains('/') || (cfg!(windows) && name.contains('\\')) {
        return candidates(PathBuf::from(name)).find(|p| p.is_file());
    }
    let path = std::env::var_os("PATH")?;
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    if cfg!(windows) {
        dirs.insert(0, PathBuf::from("."));
    }
    dirs.into_iter().flat_map(|d| candidates(d.join(name))).find(|p| p.is_file())
}

/// Runs the agents and the final steps (fakes in tests).
pub trait Agents {
    /// (exit code, output tail) of one agent, its output appended to `log`.
    fn run_agent(&mut self, job: &Job, root: &Path, log: &Path, claude: &str, budget: f64, timeout: u64) -> (i32, String);
    /// `literarthur build index|bib|db` and `check`: `{ok, output}`.
    fn final_steps(&mut self, root: &Path) -> Value;
    /// Whether the process holding the lock runs.
    fn alive(&self, pid: i64) -> bool {
        pid_alive(pid)
    }
}

/// The real agents: `claude -p`, and this binary for the final steps.
pub struct Claude;

impl Agents for Claude {
    fn run_agent(&mut self, job: &Job, root: &Path, log: &Path, claude: &str, budget: f64, timeout: u64) -> (i32, String) {
        let exe = which(claude).or_else(|| Path::new(claude).is_file().then(|| PathBuf::from(claude)));
        let Some(exe) = exe else {
            return (127, format!("{claude} not found on PATH"));
        };
        let start = std::fs::metadata(log).map(|m| m.len()).unwrap_or(0);
        let started = (|| -> std::io::Result<i32> {
            let out = OpenOptions::new().create(true).append(true).open(log)?;
            let err = out.try_clone()?;
            let args = agent_command(&exe.to_string_lossy(), budget);
            let mut cmd = Command::new(&args[0]);
            cmd.args(&args[1..]).stdin(Stdio::piped()).stdout(out).stderr(err).current_dir(root);
            crate::dataroot::pin_data_and_state(&mut cmd, root);
            // the agent's `literarthur` is this binary
            if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
                let path = std::env::var_os("PATH").unwrap_or_default();
                let joined = std::env::join_paths(std::iter::once(dir).chain(std::env::split_paths(&path))).unwrap_or(path);
                cmd.env("PATH", joined);
            }
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0000_0200); // CREATE_NEW_PROCESS_GROUP
            }
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt;
                cmd.process_group(0);
            }
            let mut child = cmd.spawn()?;
            let mut agent = KillOnDrop { child: &mut child, armed: true };
            if let Some(mut stdin) = agent.child.stdin.take() {
                let _ = stdin.write_all(job.body.as_bytes());
            }
            let deadline = Instant::now() + Duration::from_secs(timeout);
            loop {
                if let Some(status) = agent.child.try_wait()? {
                    agent.armed = false;
                    return Ok(status.code().unwrap_or(1));
                }
                if Instant::now() >= deadline {
                    agent.kill();
                    let mut f = OpenOptions::new().append(true).open(log)?;
                    let _ = write!(f, "\ntimed out after {timeout} s\n");
                    return Ok(124);
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        })();
        let rc = match started {
            Ok(rc) => rc,
            Err(e) => return (126, format!("could not start {claude}: {}", io_text(&e))),
        };
        let mut tail = Vec::new();
        if let Ok(mut f) = std::fs::File::open(log) {
            let _ = f.seek(SeekFrom::Start(start)).and_then(|_| f.read_to_end(&mut tail));
        }
        let text = String::from_utf8_lossy(&tail).into_owned();
        let chars: Vec<char> = text.chars().collect();
        (rc, chars[chars.len().saturating_sub(2000)..].iter().collect())
    }

    fn final_steps(&mut self, root: &Path) -> Value {
        let exe = match std::env::current_exe() {
            Ok(e) => e,
            Err(e) => {
                return Value::obj([("ok", Value::Bool(false)), ("output", Value::str(format!("$ literarthur build index\n{}", io_text(&e))))]);
            }
        };
        let (mut out, mut ok) = (Vec::new(), true);
        for step in FINAL_STEPS {
            let shown = format!("literarthur {}", step.join(" "));
            match Command::new(&exe).arg("--root").arg(root).args(step).current_dir(root).output() {
                Ok(r) => {
                    let text = String::from_utf8_lossy(&r.stdout).into_owned() + &String::from_utf8_lossy(&r.stderr);
                    let text = literarthur_core::pytext::strip(&text);
                    let chars: Vec<char> = text.chars().collect();
                    let tail: String = chars[chars.len().saturating_sub(1500)..].iter().collect();
                    let code = r.status.code().unwrap_or(1);
                    out.push(format!("$ {shown} (exit {code})\n{tail}"));
                    if code != 0 {
                        ok = false;
                        break;
                    }
                }
                Err(e) => {
                    out.push(format!("$ {shown}\n{}", io_text(&e)));
                    ok = false;
                    break;
                }
            }
        }
        Value::obj([("ok", Value::Bool(ok)), ("output", Value::str(out.join("\n")))])
    }
}

/// The entry's state once its agent ended.
fn settle(root: &Path, entry: &mut Value, rc: i32, tail: &str) {
    if matches!(text_of(entry, "state").as_str(), "done" | "duplicate" | "failed") {
        return;
    }
    let folder = text_of(entry, "folder");
    if rc == 0 && !folder.is_empty() && root.join(PAPERS_DIR).join(&folder).join("card.md").is_file() {
        entry.set("state", Value::str("done"));
    } else {
        entry.set("state", Value::str("failed"));
        if !entry.get("error").is_some_and(Value::truthy) {
            let tail = literarthur_core::pytext::strip(tail);
            let chars: Vec<char> = tail.chars().collect();
            let last: String = chars[chars.len().saturating_sub(300)..].iter().collect();
            let error = if tail.is_empty() { format!("agent exit {rc}") } else { format!("agent exit {rc}: {last}") };
            entry.set("error", Value::str(error));
        }
    }
}

/// Run the queued entries of a status file; the exit code (1 when another run is live).
pub fn run(root: &Path, status: &Path, budget: f64, claude: &str, timeout: u64, agents: &mut dyn Agents, out: &mut dyn Write) -> Result<u8, String> {
    if let Some(held) = take_lock(root, &|pid| agents.alive(pid))? {
        let _ = writeln!(out, "error: an ingest run is live (process {held})");
        return Ok(1);
    }
    let result = (|| -> Result<u8, String> {
        let mut data = read_json(status)?;
        data.set("pid", Value::Int(std::process::id() as i128));
        data.set("budget", Value::Float(budget));
        let stem = status.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let log = data.get("log").filter(|l| l.truthy()).map(|l| PathBuf::from(l.to_string())).unwrap_or_else(|| state_file(root, &format!("{stem}.log")));
        data.set("log", Value::str(log.to_string_lossy().into_owned()));
        write_json(status, &data)?;
        for i in 0..entries(&data)?.len() {
            let entry = entries(&read_json(status)?)?[i].clone();
            if text_of(&entry, "state") != "queued" {
                continue;
            }
            mark(status, i as i64, Some("processing"), Some("starting"), None, None)?;
            if let Some(parent) = log.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let mut f = OpenOptions::new().create(true).append(true).open(&log).map_err(|e| io_text(&e))?;
            let _ = write!(f, "\n== {} {}\n", chrono::Local::now().format("%Y-%m-%dT%H:%M:%S"), text_of(&entry, "pdf"));
            drop(f);
            let (rc, tail) = agents.run_agent(&Job::new(root, status, i, &entry), root, &log, claude, budget, timeout);
            let mut data = read_json(status)?;
            settle(root, &mut entries_mut(&mut data)?[i], rc, &tail);
            write_json(status, &data)?;
        }
        let mut data = read_json(status)?;
        let any_done = entries(&data)?.iter().any(|e| text_of(e, "state") == "done");
        let final_ = if any_done {
            agents.final_steps(root)
        } else {
            Value::obj([("ok", Value::Bool(false)), ("output", Value::str("no paper was ingested: index, bib, db and check not run"))])
        };
        data.set("final", final_);
        write_json(status, &data)?;
        Ok(0)
    })();
    release_lock(root);
    result
}

// ---- helpers the headless agent calls ------------------------------------------------------------

/// True for a folder name that is exactly one plain path component: not empty, not `.` or `..`,
/// no separator, not absolute, no drive. `store` and `duplicate` take only such a name, so neither
/// can reach outside papers/ (and the store's papers/).
pub fn plain_folder(folder: &str) -> bool {
    use std::path::Component;
    let mut parts = Path::new(folder).components();
    !folder.contains(['/', '\\']) && matches!((parts.next(), parts.next()), (Some(Component::Normal(_)), None))
}

/// The error for a folder argument that is not [`plain_folder`].
pub fn not_plain(folder: &str) -> String {
    format!("not a paper folder name (one plain path component): {folder}")
}

/// Skill step 5: move the PDF to the PDF store and copy ocr.json; never overwrite. The lines to print.
pub fn store(root: &Path, folder: &str, si: bool, pdf_store: Option<&Path>) -> Result<Vec<String>, String> {
    if !plain_folder(folder) {
        return Err(not_plain(folder));
    }
    let d = root.join(PAPERS_DIR).join(folder);
    if !d.is_dir() {
        return Err(format!("no paper folder {folder}"));
    }
    let dest_root = pdf_store.ok_or("no pdf_store in this machine's settings")?;
    let dest = dest_root.join(PAPERS_DIR).join(folder);
    let mut pdfs: Vec<PathBuf> = std::fs::read_dir(d.join("not_to_use"))
        .map(|it| it.flatten().map(|e| e.path()).filter(|p| is_pdf(p) && name_of(p).ends_with(".si.pdf") == si).collect())
        .unwrap_or_default();
    pdfs.sort_by_key(|p| sort_key(p));
    let json = d.join("assets").join(if si { "ocr.si.json" } else { "ocr.json" });
    let mut lines = Vec::new();
    for pdf in &pdfs {
        let target = dest.join("not_to_use").join(name_of(pdf));
        if target.exists() {
            let rel = pdf.strip_prefix(root).map(posix).unwrap_or_else(|_| pdf.display().to_string());
            lines.push(format!("conflict: {} exists; {rel} left in place", target.display()));
            continue;
        }
        std::fs::create_dir_all(target.parent().expect("parent")).map_err(|e| io_text(&e))?;
        crate::ocr::move_file(pdf, &target).map_err(|e| io_text(&e))?;
        lines.push(format!("moved {} to the PDF store", name_of(pdf)));
    }
    if json.is_file() {
        let target = dest.join("assets").join(name_of(&json));
        if target.exists() {
            let same = std::fs::read(&target).ok() == std::fs::read(&json).ok();
            lines.push(format!("{}: store copy {}", name_of(&json), if same { "identical" } else { "differs (conflict)" }));
        } else {
            std::fs::create_dir_all(target.parent().expect("parent")).map_err(|e| io_text(&e))?;
            std::fs::copy(&json, &target).map_err(|e| io_text(&e))?;
            if let Ok(modified) = std::fs::metadata(&json).and_then(|m| m.modified()) {
                let _ = std::fs::File::options().write(true).open(&target).and_then(|f| f.set_modified(modified));
            }
            lines.push(format!("copied {} to the PDF store", name_of(&json)));
        }
    }
    if lines.is_empty() {
        lines.push("nothing to store".into());
    }
    Ok(lines)
}

/// Move a duplicate's new folder to `duplicates/` of the state folder; its new path.
pub fn duplicate(root: &Path, folder: &str) -> Result<PathBuf, String> {
    if !plain_folder(folder) {
        return Err(not_plain(folder));
    }
    let src = root.join(PAPERS_DIR).join(folder);
    if !src.is_dir() {
        return Err(format!("no paper folder {folder}"));
    }
    let dest = crate::dataroot::state_path(root, DUPLICATES_DIR).join(folder);
    if dest.exists() {
        return Err(format!("{} exists", posix(dest.strip_prefix(root).unwrap_or(&dest))));
    }
    std::fs::create_dir_all(dest.parent().expect("parent")).map_err(|e| io_text(&e))?;
    crate::ocr::rename(&src, &dest).map_err(|e| io_text(&e))?;
    Ok(dest)
}

// ---- the scan ------------------------------------------------------------------------------------

/// True for a PDF directly inside an existing paper folder: papers/<folder>/x.pdf.
fn is_si_target(root: &Path, pdf: &Path) -> bool {
    let papers = crate::ocr::resolve(root).join(PAPERS_DIR);
    pdf.parent().is_some_and(|parent| parent.parent() == Some(papers.as_path()) && parent.is_dir())
}

fn pdfs_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|it| it.flatten().map(|e| e.path()).filter(|p| is_pdf(p) && p.is_file()).collect())
        .unwrap_or_default();
    v.sort_by_key(|p| sort_key(p));
    v
}

/// The given targets (else papers/) as PDFs, each once; `warn` gets the targets that are not PDFs.
fn target_pdfs(root: &Path, targets: &[String], warn: &mut dyn Write) -> Vec<PathBuf> {
    let default = [PAPERS_DIR.to_string()];
    let targets = if targets.is_empty() { &default[..] } else { targets };
    let mut found = Vec::new();
    for t in targets {
        let p = crate::ocr::resolve(&root.join(t));
        if p.is_file() && is_pdf(&p) {
            found.push(p);
        } else if p.is_dir() && name_of(&p) == PAPERS_DIR {
            found.extend(pdfs_in(&p));
        } else {
            let _ = writeln!(warn, "warning: not a PDF: {t}");
        }
    }
    let mut seen = std::collections::HashSet::new();
    found.into_iter().filter(|p| seen.insert(p.clone())).collect()
}

/// The PDFs to ingest: the given paths, else every *.pdf directly in papers/ (not the supplements).
pub fn loose_pdfs(root: &Path, targets: &[String], warn: &mut dyn Write) -> Vec<PathBuf> {
    target_pdfs(root, targets, warn).into_iter().filter(|p| !is_si_target(root, p)).collect()
}

/// The supplement PDFs: the given paths inside a paper folder, else every *.pdf directly in a
/// papers/<folder>/ (never not_to_use/ or assets/).
pub fn si_pdfs(root: &Path, targets: &[String], warn: &mut dyn Write) -> Vec<PathBuf> {
    if !targets.is_empty() {
        return target_pdfs(root, targets, warn).into_iter().filter(|p| is_si_target(root, p)).collect();
    }
    let papers = crate::ocr::resolve(root).join(PAPERS_DIR);
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&papers).map(|it| it.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()).unwrap_or_default();
    dirs.sort_by_key(|p| sort_key(p));
    dirs.iter().flat_map(|d| pdfs_in(d)).collect()
}

/// Paper folders with a .md (a .lite.md included) but no card.md.
pub fn needs_backfill(root: &Path) -> Vec<PathBuf> {
    let papers = crate::ocr::resolve(root).join(PAPERS_DIR);
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&papers)
        .map(|it| {
            it.flatten()
                .map(|e| e.path())
                .filter(|d| {
                    d.is_dir()
                        && !d.join("card.md").is_file()
                        && std::fs::read_dir(d).is_ok_and(|mut f| f.any(|e| e.is_ok_and(|e| name_of(&e.path()).ends_with(".md"))))
                })
                .collect()
        })
        .unwrap_or_default();
    dirs.sort_by_key(|p| sort_key(p));
    dirs
}

/// (reasons per PDF, the checks that could not run) for the loose papers.
pub fn find_duplicates(root: &Path, pdfs: &[PathBuf], pdf_store: Option<&Path>) -> (Vec<Vec<String>>, Vec<String>) {
    let mut found: Vec<Vec<String>> = vec![Vec::new(); pdfs.len()];
    let mut unchecked = Vec::new();
    if pdfs.is_empty() {
        return (found, unchecked);
    }
    let mut stored = serde_json::Map::new();
    match pdf_store.filter(|s| s.join(PAPERS_DIR).is_dir()) {
        Some(store) => match crate::dedup::stored_copies(pdfs, store) {
            Ok(serde_json::Value::Object(m)) => stored = m,
            Ok(_) => {}
            Err(e) => unchecked.push(format!("PDF store not compared: {e}")),
        },
        None => unchecked.push("PDF store not compared: no reachable pdf_store in this machine's settings".into()),
    }
    let records = crate::dedup::base_records(&root.join(PAPERS_DIR));
    let mut hashes: Vec<(Vec<u8>, String)> = Vec::new();
    let mut dois: Vec<(String, String)> = Vec::new();
    let mut no_text: Vec<(String, Vec<String>)> = Vec::new();
    for (i, pdf) in pdfs.iter().enumerate() {
        let name = name_of(pdf);
        if let Some(folder) = stored.get(&pdf.to_string_lossy().into_owned()).and_then(serde_json::Value::as_str) {
            found[i].push(format!("identical to the stored PDF of {folder}"));
        }
        let twin = match crate::dedup::digest(pdf) {
            Ok(h) => match hashes.iter().find(|(d, _)| *d == h) {
                Some((_, first)) => first.clone(),
                None => {
                    hashes.push((h, name.clone()));
                    name.clone()
                }
            },
            Err(_) => name.clone(),
        };
        if twin != name {
            found[i].push(format!("identical file to {twin}"));
        }
        let pages = match crate::pdftext::text(pdf, crate::pdftext::PROBE_PAGES) {
            Ok(pages) => pages,
            Err(reason) => {
                match no_text.iter_mut().find(|(r, _)| *r == reason) {
                    Some((_, names)) => names.push(name.clone()),
                    None => no_text.push((reason, vec![name.clone()])),
                }
                continue;
            }
        };
        found[i].extend(core_dedup::match_text(&pages, &records).iter().map(|(r, why)| core_dedup::describe(r, why)));
        if let Some(own) = core_dedup::first_doi(&pages) {
            let other = match dois.iter().find(|(d, _)| *d == own) {
                Some((_, first)) => first.clone(),
                None => {
                    dois.push((own, name.clone()));
                    name.clone()
                }
            };
            if other != name && twin == name {
                found[i].push(format!("same first DOI as {other}"));
            }
        }
    }
    unchecked.extend(no_text.into_iter().map(|(reason, names)| format!("DOI and title not compared ({reason}): {}", names.join(", "))));
    (found, unchecked)
}

/// (pages or None, size in bytes, note) of one PDF.
fn describe(pdf: &Path) -> (Option<usize>, u64, String) {
    let (pages, how) = crate::pdftext::scan_page_count(pdf);
    let size = std::fs::metadata(pdf).map(|m| m.len()).unwrap_or(0);
    let mut note = String::new();
    if pdf.to_string_lossy().chars().count() >= 260 {
        note = "path over 260 chars: shorten the file name before literarthur ocr".into();
    }
    if size > MAX_BYTES {
        note = "over 50 MiB: Mistral will refuse it".into();
    }
    if pages.is_none() && note.is_empty() {
        note = how;
    }
    (pages, size, note)
}

fn with_duplicates(note: &str, reasons: &[String]) -> String {
    std::iter::once(note.to_string()).chain(reasons.iter().map(|r| format!("DUPLICATE? {r}"))).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("; ")
}

/// One PDF as a JSON row.
fn row(root: &Path, pdf: &Path, rate: f64, duplicates: Option<&[String]>) -> Value {
    let (pages, size, note) = describe(pdf);
    let note = with_duplicates(&note, duplicates.unwrap_or_default());
    let resolved = crate::ocr::resolve(pdf);
    let rel = resolved.strip_prefix(root).map(posix).unwrap_or_else(|_| pdf.display().to_string());
    let folder = pdf.parent().map(name_of).unwrap_or_default();
    let mut r = Value::obj([
        ("pdf", Value::str(rel)),
        ("folder", Value::str(folder)),
        ("name", Value::str(name_of(pdf))),
        ("pages", pages.map_or(Value::Null, |p| Value::Int(p as i128))),
        ("mib", Value::Float(round_to(size as f64 / 1048576.0, 1))),
        ("usd", pages.map_or(Value::Null, |p| Value::Float(round_to(p as f64 * rate / 1000.0, 3)))),
        ("note", Value::str(note)),
    ]);
    if let Some(d) = duplicates {
        r.set("duplicates", Value::Arr(d.iter().map(|s| Value::str(s.as_str())).collect()));
    }
    r
}

/// The numbered table and the total of these PDFs.
fn table(pdfs: &[PathBuf], rate: f64, duplicates: Option<&[Vec<String>]>, out: &mut dyn Write) {
    let (mut rows, mut total_pages, mut unknown) = (Vec::new(), 0usize, 0usize);
    for (i, pdf) in pdfs.iter().enumerate() {
        let (pages, size, note) = describe(pdf);
        let note = with_duplicates(&note, duplicates.map(|d| d[i].as_slice()).unwrap_or_default());
        let cost = match pages {
            None => {
                unknown += 1;
                "?".to_string()
            }
            Some(p) => {
                total_pages += p;
                format!("{:.3}", p as f64 * rate / 1000.0)
            }
        };
        rows.push([
            (i + 1).to_string(),
            pdf.parent().map(name_of).unwrap_or_default(),
            name_of(pdf),
            pages.map_or("?".into(), |p| p.to_string()),
            format!("{:.1}", size as f64 / 1048576.0),
            cost,
            note,
        ]);
    }
    let head = ["#", "Folder", "PDF", "Pages", "MiB", "USD", "Note"];
    let _ = writeln!(out, "| {} |", head.join(" | "));
    let _ = writeln!(out, "|{}|", head.iter().map(|_| "---").collect::<Vec<_>>().join("|"));
    for r in &rows {
        let _ = writeln!(out, "| {} |", r.join(" | "));
    }
    let unknown_text = if unknown > 0 { format!("; {unknown} PDF(s) with unknown page count") } else { String::new() };
    let _ = writeln!(
        out,
        "\nTotal: {} PDFs, {total_pages} pages, about USD {:.2} at USD {} / 1000 pages{unknown_text}",
        rows.len(),
        total_pages as f64 * rate / 1000.0,
        fmt_g(rate)
    );
}

/// The scan as the Dashboard reads it (`--json`).
pub fn scan_json(root: &Path, targets: &[String], rate: f64, pdf_store: Option<&Path>, warn: &mut dyn Write) -> Value {
    let root = crate::ocr::resolve(root);
    let all = target_pdfs(&root, targets, warn);
    let pdfs: Vec<PathBuf> = all.iter().filter(|p| !is_si_target(&root, p)).cloned().collect();
    let sis: Vec<PathBuf> = if targets.is_empty() { si_pdfs(&root, &[], warn) } else { all.iter().filter(|p| is_si_target(&root, p)).cloned().collect() };
    let backfill = needs_backfill(&root);
    let (duplicates, unchecked) = find_duplicates(&root, &pdfs, pdf_store);
    Value::obj([
        ("rate", Value::Float(rate)),
        ("unchecked", Value::Arr(unchecked.into_iter().map(Value::Str).collect())),
        ("papers", Value::Arr(pdfs.iter().zip(&duplicates).map(|(p, d)| row(&root, p, rate, Some(d))).collect())),
        ("supplements", Value::Arr(sis.iter().map(|p| row(&root, p, rate, None)).collect())),
        ("backfill", Value::Arr(backfill.iter().map(|d| Value::str(name_of(d))).collect())),
    ])
}

/// `literarthur ingest scan`: the tables, or the JSON object with `json`.
pub fn scan(root: &Path, targets: &[String], rate: f64, json: bool, pdf_store: Option<&Path>, out: &mut dyn Write, warn: &mut dyn Write) {
    if json {
        let _ = writeln!(out, "{}", scan_json(root, targets, rate, pdf_store, warn).dumps());
        return;
    }
    let root = crate::ocr::resolve(root);
    let all = target_pdfs(&root, targets, warn);
    let pdfs: Vec<PathBuf> = all.iter().filter(|p| !is_si_target(&root, p)).cloned().collect();
    let sis: Vec<PathBuf> = if targets.is_empty() { si_pdfs(&root, &[], warn) } else { all.iter().filter(|p| is_si_target(&root, p)).cloned().collect() };
    let backfill = needs_backfill(&root);
    let (duplicates, unchecked) = find_duplicates(&root, &pdfs, pdf_store);
    if !backfill.is_empty() {
        let _ = writeln!(out, "Needs backfill (no card.md): {}\n", backfill.iter().map(|d| name_of(d)).collect::<Vec<_>>().join(", "));
    }
    if pdfs.is_empty() && sis.is_empty() {
        let _ = writeln!(out, "No loose PDFs found.");
        return;
    }
    if !pdfs.is_empty() {
        let _ = writeln!(out, "Loose papers\n");
        table(&pdfs, rate, Some(&duplicates), out);
        let flagged = duplicates.iter().filter(|r| !r.is_empty()).count();
        let _ = writeln!(out, "Duplicate check: {flagged} of {} flagged DUPLICATE?.", pdfs.len());
        for line in &unchecked {
            let _ = writeln!(out, "Not checked: {line}");
        }
    }
    if !sis.is_empty() {
        let _ = writeln!(out, "\nSupplements (SI target: the PDF sits in its paper's folder; converted into that folder)\n");
        table(&sis, rate, None, out);
    }
}

/// The PDF store of this machine's settings, None when unset or unreadable.
pub fn machine_pdf_store(root: &Path) -> Option<PathBuf> {
    crate::settings::load(root, &crate::settings::machine_name()).ok().and_then(|s| s.pdf_store())
}

#[cfg(test)]
mod tests;
