#!/usr/bin/env python3
"""List and run the tasks in ROOT/tasks/ (format: tasks/README.md).

Usage:
    python tools/base/tasks.py [--root ROOT] list
    python tools/base/tasks.py [--root ROOT] run [--ocr-cap N] [--date YYYY-MM-DD]
                                                 [--timeout S] [--max-budget-usd D]
    python tools/base/tasks.py [--root ROOT] accept DATE [TASK ...]
    python tools/base/tasks.py [--root ROOT] reject DATE [TASK ...]
    python tools/base/tasks.py [--root ROOT] generate
    python tools/base/tasks.py [--root ROOT] backfill PAGE_OR_QUESTION [--paper KEY ...]

`list` prints every task: name, status, OCR pages, paper.

`run` makes a batch. It reads the tasks committed at HEAD (none queued: it stops
there), creates branch `batch/<date>` (date defaults to today)
in its own git worktree, ROOT/.scratch/worktrees/batch-<date> (`.scratch/` is
gitignored), so the user's checkout is untouched. It reads the tasks committed
at HEAD and runs the `queued` ones in file-name order, each as a separate
`claude -p` process whose prompt is the task body (command line:
tasks/README.md). Per task: status `running` then `done` (written in the
worktree's task file), INDEX.md and library.bib regenerated, and one commit
that carries a `Task: tasks/<name>.md` trailer. A task whose `ocr_pages` would
take the running total past `--ocr-cap` (default 0: no OCR credits) is skipped
and stays `queued`. An agent that exits non-zero, times out or cannot start
leaves its edits out and the task `failed`.

Guardrail, after each task's commit: every changed path must match the task's
`allowed` globs (or be the task file, INDEX.md, library.bib or a new issues/*.md);
then each `done` command must exit 0 in the worktree and leave it clean, and `literarthur check` must pass.
Any failure resets the commit, marks the task `failed` with the reason in the
report, and files an issue (`literarthur issue file`, through file_issue). An agent that files an issue and
changes no content is recorded `failed` (stopped by agent), its issue kept.

The batch ends with
tasks/reports/<date>.md, committed on the branch. The worktree is left in
place for review; `run` refuses a date whose branch already exists.

`accept DATE` merges branch batch/<date> into the current branch; `accept DATE TASK...`
cherry-picks only those tasks' commits (found by their `Task:` trailer). A conflict limited to
INDEX.md and library.bib is resolved by regenerating both from the cards; any other conflict
aborts and leaves the checkout as it was. The accepted tasks are then marked `accepted` in a
commit of their own. `reject DATE [TASK ...]` marks the named tasks (default: every task of the
batch that finished `done` and is not yet accepted or rejected) `rejected`, in a commit. Both
refuse to run when the index has staged changes or a file they would touch has uncommitted ones.

`generate` fills tasks/ (and issues/) from the base itself, in ROOT's checkout, without running
anything: a queued task for each `decided` issue (a `primary:` or `rename:` ruling line, else the free text
of its `## Decision` section; `--issues` stops there, `--issue FILE` does that one issue only), one ingestion
task for each loose papers/*.pdf (`ocr_pages` = its page count), one fix task for each mechanical
single-paper `literarthur check` failure (missing card field, stale tag, correction to re-apply); every other
failure becomes an `open` issue (a check that cannot run is a warning, and files nothing). Task names are deterministic and a source whose task already
exists (any status), or whose issue was already filed, is skipped, so a rerun creates nothing new.
Commit the new tasks before `run`. Details: tasks/README.md.

`backfill` makes one task per paper that a synthesis page cites (or that `--paper` names) and that has no
records.yaml: the agent extracts the paper's records, unverified, for that question. Details: tasks/README.md.

The agent call (run_agent) and the git calls (git) are small functions so tests
can replace them.
"""
import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib
from collections import namedtuple
from datetime import date as _date
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
PAPERS_DIR = "papers"
TASKS_DIR = "tasks"
ISSUES_DIR = "issues"
SYNTHESIS_DIR = "synthesis"
TAGS_FILE = "tags.toml"
TAG_NAME = re.compile(r"[a-z0-9]+(?:-[a-z0-9]+)*")
TASK_STATUSES = ("queued", "running", "done", "failed", "accepted", "rejected")
TASK_LISTS = ("allowed", "done")  # required, non-empty lists; `web` is an optional list
ISSUE_DECISION_HEADING = "## Decision"
# What a `literarthur check` failure is about (its `kind`). These three are the mechanical ones: an
# agent can repair them from the base itself.
KIND_CARD_FIELD = "card-field"  # a required card field is missing
KIND_STALE_TAG = "stale-tag"  # a card tag is not in tags.toml
KIND_CORRECTION_STALE = "correction-stale"  # corrections.yaml is valid but not applied to the .lite.md

INSTALL_HINT = "run dashboard/install.ps1 (it runs `cargo install --path crates/cli`), or set LITERARTHUR_BIN"


def literarthur_bin():
    """The `literarthur` command: $LITERARTHUR_BIN, else `literarthur` on PATH (after
    `cargo install --path crates/cli`), else this repository's cargo build. RuntimeError naming
    the install step when there is none."""
    found = os.environ.get("LITERARTHUR_BIN") or shutil.which("literarthur")
    if not found:
        exe = "literarthur.exe" if os.name == "nt" else "literarthur"
        for profile in ("release", "debug"):
            built = REPO_ROOT / "target" / profile / exe
            if built.is_file():
                found = str(built)
                break
    if not found:
        raise RuntimeError(f"the `literarthur` command is not installed: {INSTALL_HINT}")
    return found


# ---- the base's files, read as `literarthur check` reads them -------------------

def unquote(item):
    """Drop one pair of quotes that wraps a whole list item; leave inner quotes alone, so
    `python -c "x"` keeps its closing quote."""
    if len(item) >= 2 and item[0] == item[-1] and item[0] in "\"'":
        return item[1:-1]
    return item


def parse_frontmatter(text):
    """Parse the flat `key: value` frontmatter block; None if absent (the reader of `literarthur check`,
    crates/core/src/frontmatter.rs `parse_check`)."""
    m = re.match(r"\A---\r?\n(.*?)\r?\n---\s*(?:\r?\n|\Z)", text, re.S)
    if not m:
        return None
    data = {}
    for line in m.group(1).splitlines():
        km = re.match(r"^([A-Za-z_][\w-]*):\s*(.*)$", line)
        if not km:
            continue
        name, val = km.group(1), km.group(2).strip()
        if val.startswith("["):
            end = val.rfind("]")
            inner = val[1:end] if end != -1 else val[1:]
            data[name] = [unquote(x.strip()) for x in inner.split(",") if x.strip()]
        elif val[:1] in ("\"", "'"):
            q = val[0]
            end = val.find(q, 1)
            data[name] = val[1:end] if end != -1 else val[1:]
        else:
            data[name] = re.sub(r"\s+#.*$", "", val).strip()
    return data


def load_tag_table(root):
    """The tag list of `<root>/tags.toml` as {name: description}, in file order. Raises ValueError (with the
    reason) when the file is missing or malformed, or a name is not kebab-case or a description not a string."""
    f = Path(root) / TAGS_FILE
    if not f.is_file():
        raise ValueError(f"{f}: no tag list found")
    try:
        data = tomllib.loads(f.read_text(encoding="utf-8"))
    except (tomllib.TOMLDecodeError, UnicodeDecodeError) as e:
        raise ValueError(f"{f}: not valid TOML ({e})") from None
    table = data.get("tags")
    if not isinstance(table, dict) or not table:
        raise ValueError(f"{f}: needs a non-empty [tags] table")
    for name, desc in table.items():
        if not TAG_NAME.fullmatch(name):
            raise ValueError(f"{f}: tag '{name}' is not kebab-case (lowercase letters, digits, hyphens)")
        if not isinstance(desc, str):
            raise ValueError(f"{f}: the description of tag '{name}' must be a string")
    return table


def task_errors(root):
    """The errors of tasks/*.md (README.md excluded), each `<path>: <problem>` with the path as `root` spells
    it; a missing tasks/ folder is valid. The task-file rules of `literarthur check`
    (crates/core/src/check/files.rs), which `run` applies to skip an invalid task before it starts."""
    tasks = Path(root) / TASKS_DIR
    if not tasks.is_dir():
        return []
    errors = []
    for f in sorted(tasks.glob("*.md")):
        if f.name.lower() == "readme.md":
            continue
        text = f.read_text(encoding="utf-8")
        fm = parse_frontmatter(text)
        if fm is None:
            errors.append(f"{f}: no frontmatter")
            continue
        status = fm.get("status")
        if not status:
            errors.append(f"{f}: missing field 'status'")
        elif status not in TASK_STATUSES:
            errors.append(f"{f}: bad status '{status}' (want one of {', '.join(TASK_STATUSES)})")
        if not fm.get("paper") or isinstance(fm.get("paper"), list):
            errors.append(f"{f}: missing field 'paper'" if not fm.get("paper") else f"{f}: 'paper' must be a single value")
        for name in TASK_LISTS:
            v = fm.get(name)
            if v is None or v == "" or v == []:
                errors.append(f"{f}: missing field '{name}'")
            elif not isinstance(v, list):
                errors.append(f"{f}: '{name}' must be a list like [a, b]")
        if "web" in fm and not isinstance(fm["web"], list):
            errors.append(f"{f}: 'web' must be a list like [a, b]")
        pages = fm.get("ocr_pages")
        if pages is None or pages == "":
            errors.append(f"{f}: missing field 'ocr_pages'")
        elif not isinstance(pages, str) or not re.fullmatch(r"\d+", pages):
            errors.append(f"{f}: bad ocr_pages '{pages}' (want an integer >= 0)")
        body = re.sub(r"\A---\r?\n.*?\r?\n---\s*(?:\r?\n|\Z)", "", text, count=1, flags=re.S)
        if not body.strip():
            errors.append(f"{f}: empty body (the body is the agent's prompt)")
    return errors


def load_cards(root):
    """[(frontmatter dict, folder name)] of the cards of papers/ that have a key, sorted by year then key
    (the order of INDEX.md)."""
    cards = []
    for card in sorted((Path(root) / PAPERS_DIR).glob("*/card.md")):
        fm = parse_frontmatter(card.read_text(encoding="utf-8"))
        if fm and fm.get("key"):
            cards.append((fm, card.parent.name))
    cards.sort(key=lambda c: (str(c[0].get("year", "")), str(c[0]["key"])))
    return cards


def slugify(title):
    """The slug `literarthur issue file` gives a title (it is also the base of task names)."""
    slug = re.sub(r"[^a-z0-9]+", "-", title.lower()).strip("-")[:60].strip("-")
    return slug or "issue"


def file_issue(root, paper, task, title, body, today=None, severity="error"):
    """File an open issue through `literarthur issue file` (format: issues/README.md); returns its
    path. ValueError when the command refuses the input."""
    cmd = [literarthur_bin(), "--root", str(root), "issue", "file", "--paper", paper, "--title", title,
           "--body-file", "-", "--severity", severity]
    if task:
        cmd += ["--task", task]
    if today:
        cmd += ["--today", today]
    r = subprocess.run(cmd, input=(body or "").encode("utf-8"), capture_output=True)
    if r.returncode != 0:
        raise ValueError(r.stderr.decode("utf-8", "replace").strip().removeprefix("literarthur: "))
    return Path(r.stdout.decode("utf-8").strip())

REPORTS_DIR = "reports"
WORKTREES_DIR = ".scratch/worktrees"
BATCH_PREFIX = "batch/"
DATE_RE = re.compile(r"^\d{4}-\d{2}-\d{2}$")
DEFAULT_TIMEOUT = 3600  # seconds per task
DONE_TIMEOUT = 600  # seconds per `done` command
DEFAULT_BUDGET = 2.0  # US dollars of API spend per task (claude --max-budget-usd)
IS_WINDOWS = os.name == "nt"
# Tools every task gets; edit rights come from the task's `allowed` globs, plus
# the issues folder, where an agent files what it must not settle itself.
ISSUE_GLOB = "issues/*.md"
READ_TOOLS = ("Read", "Glob", "Grep")
# Explicit Bash rules, never a wildcard over tools/base/: `literarthur flatten` writes to the PDF store,
# `literarthur install-hooks` rewrites the shared git hook, tasks.py would launch a batch, `literarthur build
# lite` rewrites papers, and a bare `*` would let `..` leave the folder. `literarthur build index|bib` get no
# argument: `--root` could write INDEX.md elsewhere.
BASH_RULES = (
    "Bash(literarthur check)", "Bash(literarthur check *)",
    "Bash(literarthur build index)", "Bash(literarthur build bib)",
    "Bash(literarthur page *)",
)
OCR_RULE = "Bash(python tools/ocr/mistral-ocr.py *)"  # only for tasks with ocr_pages > 0
# Crossref is reached through `literarthur crossref` (the shared client: Contact e-mail, Metadata Plus key,
# backoff, cache), never by WebFetch: a `web` entry naming one of these domains grants these rules instead.
CROSSREF_DOMAINS = ("api.crossref.org", "crossref.org")
CROSSREF_CLI = "literarthur crossref"
CROSSREF_RULES = tuple(f"Bash({CROSSREF_CLI} {cmd} *)" for cmd in ("work", "search", "bibtex"))
FOLDER_RE = re.compile(r"[A-Za-z0-9_.\-]+")
DB_FILES = ("records.sql", "records.sqlite")  # generated from the records.yaml files (literarthur build db)


class Task:
    """A parsed tasks/<name>.md."""

    def __init__(self, root, path):
        text = Path(path).read_text(encoding="utf-8")
        self.root = Path(root)
        self.path = Path(path)
        self.name = self.path.stem
        self.rel = f"{TASKS_DIR}/{self.path.name}"
        self.fm = parse_frontmatter(text) or {}
        self.body = re.sub(r"\A---\r?\n.*?\r?\n---\s*(?:\r?\n|\Z)", "", text, count=1, flags=re.S).strip()
        self.status = self.fm.get("status", "")
        self.paper = self.fm.get("paper", "")
        self.allowed = self.fm.get("allowed", [])
        self.done = self.fm.get("done", [])
        self.web = self.fm.get("web", [])
        pages = self.fm.get("ocr_pages", "")
        self.ocr_pages = int(pages) if isinstance(pages, str) and pages.isdigit() else 0


def load_tasks(root):
    """Every tasks/*.md of ROOT (README.md excluded) in file-name order."""
    folder = Path(root) / TASKS_DIR
    if not folder.is_dir():
        return []
    return [Task(root, f) for f in sorted(folder.glob("*.md")) if f.name.lower() != "readme.md"]


def set_status(path, status):
    """Rewrite the `status:` line of a task file in place (LF kept, rest untouched)."""
    path = Path(path)
    with open(path, encoding="utf-8", newline="") as fh:
        text = fh.read()
    m = re.match(r"\A---\r?\n(.*?)\r?\n---", text, re.S)
    if not m:
        raise ValueError(f"{path}: no frontmatter")
    head, n = re.subn(r"(?m)^status:.*$", f"status: {status}", m.group(1), count=1)
    if n != 1:
        raise ValueError(f"{path}: no status field")
    with open(path, "w", encoding="utf-8", newline="") as fh:
        fh.write(text[:m.start(1)] + head + text[m.end(1):])


# ---- git (small and replaceable) ---------------------------------------------

def git(cwd, *args, check=True):
    """Run `git <args>` in `cwd`; return the CompletedProcess (text output)."""
    r = subprocess.run(["git", "-C", str(cwd), *args], capture_output=True, text=True,
                       encoding="utf-8", errors="replace")
    if check and r.returncode != 0:
        raise RuntimeError(f"git {' '.join(args)} failed in {cwd}: {(r.stderr or r.stdout).strip()}")
    return r


Committed = namedtuple("Committed", "name status")


def committed_tasks(root):
    """The tasks as committed at HEAD (name, status), read through git, not the working tree."""
    out = git(root, "ls-tree", "-r", "--name-only", "HEAD", "--", f"{TASKS_DIR}/", check=False).stdout
    found = []
    for rel in sorted(out.splitlines()):
        name = rel.split("/")[-1]
        if rel.count("/") != 1 or not name.endswith(".md") or name.lower() == "readme.md":
            continue
        fm = parse_frontmatter(git(root, "show", f"HEAD:{rel}").stdout) or {}
        found.append(Committed(name[:-3], fm.get("status", "")))
    return found


def branch_exists(root, branch):
    return git(root, "rev-parse", "--verify", "--quiet", f"refs/heads/{branch}", check=False).returncode == 0


def is_ignored(root, rel):
    return git(root, "check-ignore", "-q", rel, check=False).returncode == 0


def add_worktree(root, path, branch):
    """New worktree at `path` on new branch `branch`, started from HEAD."""
    Path(path).parent.mkdir(parents=True, exist_ok=True)
    git(root, "worktree", "add", "-q", "-b", branch, str(path), "HEAD")


def commit_all(wt, message, verify=True):
    """Stage everything in the worktree, commit it, return the short hash. `verify=False` skips the
    pre-commit hook (the launcher's guardrail runs `literarthur check` itself, so a rejection is handled there)."""
    git(wt, "add", "-A")
    git(wt, "commit", "-q", *([] if verify else ["--no-verify"]), "-m", message)
    return git(wt, "rev-parse", "--short", "HEAD").stdout.strip()


def discard_changes(wt):
    """Drop every uncommitted change in the worktree (tracked and untracked)."""
    git(wt, "reset", "-q", "--hard", "HEAD")
    git(wt, "clean", "-q", "-fd")


def restore_generated(wt):
    """Put INDEX.md, library.bib, records.sql and records.sqlite back as HEAD has them (a file HEAD lacks is
    removed), so each is either regenerated from the base or HEAD's copy, never what the agent wrote."""
    for name in ("INDEX.md", "library.bib", *DB_FILES):
        if git(wt, "cat-file", "-e", f"HEAD:{name}", check=False).returncode == 0:
            git(wt, "checkout", "HEAD", "--", name)
        elif (Path(wt) / name).is_file():
            (Path(wt) / name).unlink()


def regenerate(wt):
    """Rewrite INDEX.md and library.bib of the worktree from its cards (`literarthur build index`, `bib`), and
    records.sql and records.sqlite from its records.yaml files (`literarthur build db`) once the base has any; a
    records.yaml that does not validate leaves the database alone (the command writes nothing, exit 1),
    `literarthur check` reports it. RuntimeError when index or bib fails."""
    wt = Path(wt)
    for kind in ("index", "bib"):
        r = subprocess.run([literarthur_bin(), "--root", str(wt), "build", kind], capture_output=True)
        if r.returncode != 0:
            out = (r.stdout + r.stderr).decode("utf-8", "replace").strip()
            raise RuntimeError(f"literarthur build {kind} failed (exit {r.returncode}): {out}")
    if any(wt.glob(f"{PAPERS_DIR}/*/records.yaml")) or any((wt / n).is_file() for n in DB_FILES):
        r = subprocess.run([literarthur_bin(), "--root", str(wt), "build", "db"], capture_output=True)
        if r.returncode not in (0, 1):
            out = (r.stdout + r.stderr).decode("utf-8", "replace").strip()
            raise RuntimeError(f"literarthur build db failed (exit {r.returncode}): {out}")


# ---- agent (small and replaceable) -------------------------------------------

def _is_crossref(domain):
    return str(domain).strip().lower() in CROSSREF_DOMAINS


def webfetch_domains(task):
    """The task's `web` domains reached with WebFetch: every one but Crossref's (see CROSSREF_RULES)."""
    return [d for d in task.web if not _is_crossref(d)]


def allowed_tools(task):
    """Permission rules for one task: reads, scoped edits, scoped web, repo scripts."""
    rules = list(READ_TOOLS) + list(BASH_RULES) + ([OCR_RULE] if task.ocr_pages > 0 else [])
    if any(_is_crossref(d) for d in task.web):
        rules += list(CROSSREF_RULES)
    if FOLDER_RE.fullmatch(task.paper) and f"{PAPERS_DIR}/{task.paper}/{task.paper}.lite.md" in task.allowed:
        rules.append(f"Bash(literarthur build lite {task.paper})")  # that one paper's text: no `--all`, `--force`, `--root`
    if FOLDER_RE.fullmatch(task.paper) and f"{PAPERS_DIR}/{task.paper}/records.yaml" in task.allowed:
        rules.append(f"Bash(literarthur records validate {PAPERS_DIR}/{task.paper}/records.yaml)")  # read-only
    # Edit(glob) covers every file-writing tool (Write included); a Write(glob) rule is ignored by claude.
    rules += [f"Edit({glob})" for glob in list(task.allowed) + [ISSUE_GLOB]]
    rules += [f"WebFetch(domain:{d})" for d in webfetch_domains(task)]
    return rules


def agent_command(task, claude="claude", budget=DEFAULT_BUDGET):
    """The `claude -p` command line for a task; the prompt goes in on stdin."""
    tools = ["Read", "Glob", "Grep", "Edit", "Write", "Bash"] + (["WebFetch"] if webfetch_domains(task) else [])
    commands = [r[len("Bash("):-1] for r in allowed_tools(task) if r.startswith("Bash(")]
    issue_day = getattr(task, "batch_date", None) or _date.today().isoformat()
    notes = (f"You run unattended as the batch task {task.name} in this git worktree. Follow AGENTS.md. "
             f"Write only files matching: {', '.join(list(task.allowed) + [ISSUE_GLOB])}. "
             "Do not run git; the launcher commits. "
             f"The only shell commands allowed are these patterns, run as written from the worktree root: "
             f"{'; '.join(commands)}. Any other shell command is denied. A denial refuses that one "
             "command only: the shell is still available, so run the allowed ones, and always run "
             "literarthur check before you finish. "
             "If you cannot finish, stop and file an issue instead of guessing: write it by hand with the "
             f"Write tool as issues/{issue_day}_SLUG.md (SLUG: lowercase words joined by hyphens; add -2 "
             "if the name exists), with the frontmatter status: open, paper: {task.paper}, "
             f"task: {task.name}, then a # title line and the body (format: issues/README.md). "
             "Do not try to call file_issue: python -c is not allowed.")
    notes = re.sub(r'["%\r\n]+', " ", notes)  # one plain line: safe through a Windows .cmd shim
    return [claude, "-p",
            "--restricted",  # ignores user/project/local settings files; file tools stay in the cwd
            "--permission-mode", "dontAsk",
            "--tools", ",".join(tools),
            "--allowedTools", ",".join(allowed_tools(task)),
            "--disallowedTools", "Bash(git *)",
            "--max-budget-usd", f"{budget:g}",
            "--strict-mcp-config",
            "--no-session-persistence",
            "--append-system-prompt", notes]


def kill_tree(pid):
    """Kill a process and its children. On Windows `claude` is a .cmd shim, so killing the
    shim alone would leave node (and whatever it started) running."""
    if IS_WINDOWS:
        subprocess.run(["taskkill", "/T", "/F", "/PID", str(pid)], capture_output=True)
    else:
        import signal
        try:
            os.killpg(pid, signal.SIGKILL)
        except OSError:
            pass


def worktree_env():
    """The environment of an agent or `done` command in a task worktree: no .pyc written there, and the
    main checkout's `literarthur` (a worktree has no target/ of its own) as LITERARTHUR_BIN and first
    on PATH, so `literarthur ...` finds it. Unchanged when no binary is found."""
    env = dict(os.environ, PYTHONDONTWRITEBYTECODE="1")
    try:
        exe = Path(literarthur_bin()).resolve()
    except (RuntimeError, OSError):
        return env
    env["LITERARTHUR_BIN"] = str(exe)
    env["PATH"] = str(exe.parent) + os.pathsep + env.get("PATH", "")
    return env


def run_agent(task, cwd, timeout=DEFAULT_TIMEOUT, log=None, budget=DEFAULT_BUDGET):
    """Run one task's agent in `cwd`; return (exit code, tail of its output).

    stdout and stderr go straight to the file `log` (a pipe could block on a surviving
    grandchild after a kill); the process tree is killed when `timeout` seconds pass, and
    on KeyboardInterrupt or any other exception from the wait (which is then re-raised).
    A missing claude or a start failure is returned as an exit code, not raised."""
    claude = shutil.which("claude")
    if not claude:
        return 127, "claude CLI not found on PATH"
    log = Path(log) if log else Path(cwd).parent / f"{task.name}.agent.log"
    log.parent.mkdir(parents=True, exist_ok=True)
    flags = subprocess.CREATE_NEW_PROCESS_GROUP if IS_WINDOWS else 0
    try:
        with open(log, "wb") as out:
            proc = subprocess.Popen(agent_command(task, claude, budget), stdin=subprocess.PIPE, stdout=out,
                                    stderr=subprocess.STDOUT, cwd=str(cwd), creationflags=flags,
                                    start_new_session=not IS_WINDOWS,
                                    env=worktree_env())
            try:
                proc.communicate(input=task.body.encode("utf-8"), timeout=timeout)
                rc = proc.returncode
            except subprocess.TimeoutExpired:
                kill_tree(proc.pid)
                try:
                    proc.wait(timeout=30)
                except subprocess.TimeoutExpired:
                    pass
                rc = 124
                out.write(f"\ntimed out after {timeout} s\n".encode())
            except BaseException:  # Ctrl-C or any other error: the agent runs detached, do not leave it behind
                kill_tree(proc.pid)
                raise
    except OSError as e:
        return 126, f"could not start claude: {e}"
    return rc, log.read_text(encoding="utf-8", errors="replace")[-4000:]


# ---- commands ----------------------------------------------------------------

def list_tasks(root):
    tasks = load_tasks(root)
    if not tasks:
        print("no tasks")
        return 0
    rows = [(t.name, t.status or "?", str(t.ocr_pages), t.paper or "?") for t in tasks]
    head = ("task", "status", "ocr_pages", "paper")
    widths = [max(len(r[i]) for r in rows + [head]) for i in range(3)]
    for r in [head] + rows:
        print("  ".join(r[i].ljust(widths[i]) for i in range(3)) + "  " + r[3])
    return 0


def commit_message(task, summary):
    return f"task: {task.name} ({summary})\n\nTask: {task.rel}\n"


def glob_match(pattern, path):
    """Does the POSIX-style `path` match the glob `pattern`? `*` and `?` stay inside one
    folder, `**` crosses folders (the rules of the `Edit(<glob>)` permissions)."""
    pattern = pattern[2:] if pattern.startswith("./") else pattern
    rx, i = "", 0
    while i < len(pattern):
        if pattern.startswith("**/", i):
            rx, i = rx + "(?:.*/)?", i + 3
        elif pattern.startswith("**", i):
            rx, i = rx + ".*", i + 2
        elif pattern[i] == "*":
            rx, i = rx + "[^/]*", i + 1
        elif pattern[i] == "?":
            rx, i = rx + "[^/]", i + 1
        else:
            rx, i = rx + re.escape(pattern[i]), i + 1
    return re.fullmatch(rx, path) is not None


def changed_status(wt, *rev):
    """(status, path) of what `git diff <rev>` changes: status A, M or D, POSIX-style path,
    renames counted as a delete plus an add."""
    out = git(wt, "diff", "-z", "--no-renames", "--name-status", *rev).stdout.split("\0")
    return [(out[i], out[i + 1]) for i in range(0, len(out) - 1, 2)]


def launcher_paths(task):
    """Paths the launcher itself rewrites for a task."""
    return [task.rel, "INDEX.md", "library.bib", *DB_FILES]


def stray_paths(task, entries):
    """The paths of `entries` (status, path) that match neither the task's `allowed` globs nor a
    launcher path. issues/*.md is open to new files only: an edit or a deletion there is a stray."""
    ok = list(task.allowed) + launcher_paths(task)
    return [p for s, p in entries
            if not any(glob_match(g, p) for g in ok) and not (s == "A" and glob_match(ISSUE_GLOB, p))]


def stopped_by_agent(task, entries):
    """The new issues the agent filed, when that is all it did: only new issues/*.md files besides the
    task file, INDEX.md and library.bib. Empty when it changed any other path, touched an existing
    issue (README included), or filed nothing."""
    issues = [(s, p) for s, p in entries if glob_match(ISSUE_GLOB, p)]
    others = [p for s, p in entries if p not in launcher_paths(task) and (s, p) not in issues]
    return [] if others or any(s != "A" for s, p in issues) else [p for s, p in issues]


def run_shell(command, cwd, timeout=DONE_TIMEOUT):
    """Run a shell command in `cwd`; return (exit code, tail of its output). Kills the tree on timeout."""
    flags = subprocess.CREATE_NEW_PROCESS_GROUP if IS_WINDOWS else 0
    with tempfile.TemporaryFile() as out:
        try:
            proc = subprocess.Popen(command, shell=True, cwd=str(cwd), stdin=subprocess.DEVNULL, stdout=out,
                                    stderr=subprocess.STDOUT, creationflags=flags, start_new_session=not IS_WINDOWS,
                                    env=worktree_env())
        except OSError as e:
            return 126, f"could not start: {e}"
        try:
            proc.wait(timeout=timeout)
            rc, note = proc.returncode, ""
        except subprocess.TimeoutExpired:
            kill_tree(proc.pid)
            rc, note = 124, f"timed out after {timeout} s\n"
        except BaseException:
            kill_tree(proc.pid)
            raise
        out.seek(0)
        return rc, out.read().decode("utf-8", errors="replace")[-2000:] + note


class Failure(str):
    """A `literarthur check` error message that also says which paper it concerns (None: not one paper) and
    what kind of failure it is."""

    def __new__(cls, message, paper=None, kind="other"):
        obj = super().__new__(cls, message)
        obj.paper, obj.kind = paper, kind
        return obj


def literarthur_preflight():
    """None when the `literarthur` command has the subcommands a batch runs (`check`, `records parse`);
    else what is wrong (not installed, not a program, or an older build without them)."""
    try:
        exe = literarthur_bin()
    except RuntimeError as e:
        return str(e)
    for sub in (["check"], ["records", "parse"]):
        try:
            r = subprocess.run([exe, *sub, "--help"], capture_output=True)
        except OSError as e:
            return f"cannot run {exe}: {e}"
        if r.returncode != 0:
            return f"{exe} has no `{' '.join(sub)}` (an older build?)"
    return None


def check_errors(wt):
    """The errors `literarthur check` finds in the worktree (the check the pre-commit hook runs), as Failures.
    RuntimeError, naming the install step, when the command cannot run: that is not the base's fault."""
    try:
        cmd = [literarthur_bin(), "--root", str(wt), "check", "--json"]
    except RuntimeError as e:
        raise RuntimeError(f"cannot run `literarthur check`: {e}") from None
    try:
        r = subprocess.run(cmd, capture_output=True)
    except OSError as e:  # e.g. a LITERARTHUR_BIN that is not a program
        raise RuntimeError(f"cannot run `literarthur check`: {cmd[0]}: {e} ({INSTALL_HINT})") from None
    try:
        if r.returncode not in (0, 1):
            raise ValueError(f"exit {r.returncode}")
        found = json.loads(r.stdout.decode("utf-8"))
        return [Failure(e["message"], e.get("paper"), e.get("kind", "other")) for e in found["errors"]]
    except (ValueError, KeyError, TypeError) as e:  # an older build without `check`, or a crash
        out = one_line((r.stdout + r.stderr).decode("utf-8", "replace"), 300)
        raise RuntimeError(f"`literarthur check` failed ({e}): {out} ({INSTALL_HINT})") from None


def one_line(text, limit=200):
    return " ".join(str(text).split())[:limit]


def check_failure(wt, baseline=None):
    """A reason when `literarthur check` finds errors in the worktree, else "". With a `baseline` (the messages
    it reported before the agent ran), only the errors that are not in it count: a failure that was already there
    is not the task's doing."""
    known = set(baseline or ())
    errors = [e for e in check_errors(wt) if str(e) not in known]
    if not errors:
        return ""
    first = "; ".join(one_line(e.replace(str(wt), "."), 120) for e in errors[:3])
    return f"literarthur check failed ({len(errors)} new errors): {first}" if baseline is not None         else f"literarthur check failed ({len(errors)} errors): {first}"


def untracked_or_modified(wt):
    """Paths git sees as changed in the worktree (ignored files and __pycache__ left aside)."""
    out = git(wt, "status", "--porcelain", "-uall").stdout.splitlines()
    return [line[3:] for line in out if "__pycache__" not in line]


def verified_records(text):
    """{id: record} of the records of a records.yaml text that carry a `verified` key (empty for text that does
    not parse), as `literarthur records parse` reads it. Two copies of a record compare by their content."""
    r = subprocess.run([literarthur_bin(), "records", "parse", "-"], input=text.encode("utf-8"), capture_output=True)
    if r.returncode != 0:
        raise RuntimeError(f"literarthur records parse failed (exit {r.returncode}): "
                           f"{one_line(r.stderr.decode('utf-8', 'replace'))} ({INSTALL_HINT})")
    doc = json.loads(r.stdout.decode("utf-8"))
    if doc["errors"]:
        return {}
    found = {}
    for rec in doc["records"]:
        fields = dict(rec["fields"])
        if "verified" in fields:
            found[str(fields.get("id"))] = fields
    return found


def verified_ids(text):
    """The ids of the records of a records.yaml text that carry a `verified` key (none for text that does not parse)."""
    return set(verified_records(text))


def newly_verified(wt):
    """The verified records a candidate commit (HEAD of the worktree) adds or changes compared with its parent: a
    record marked `verified` that was not, or a verified record whose content (values, conditions, note or the
    `verified` block itself) differs. An unattended task never sets or changes `verified`: it is set only
    interactively, after the value was checked against the PDF (AGENTS.md, Records)."""
    found = []
    for status, path in changed_status(wt, "HEAD~1", "HEAD"):
        if status == "D" or not re.fullmatch(rf"{PAPERS_DIR}/[^/]+/records\.yaml", path):
            continue
        before = git(wt, "show", f"HEAD~1:{path}", check=False)
        known = verified_records(before.stdout) if before.returncode == 0 else {}
        after = verified_records(git(wt, "show", f"HEAD:{path}").stdout)
        found += sorted(rid for rid, rec in after.items() if known.get(rid) != rec)
    return found


def guardrail_failure(task, wt, timeout=DONE_TIMEOUT, baseline=None):
    """Run the guardrail on the commit just made at HEAD of the worktree. Returns a reason, or "" if it holds.
    `baseline`: the `literarthur check` errors found before the agent ran; the check step then fails only on new
    ones."""
    strays = stray_paths(task, changed_status(wt, "HEAD~1", "HEAD"))
    if strays:
        return f"paths outside allowed: {', '.join(strays[:5])}" + (f" (+{len(strays) - 5} more)" if len(strays) > 5 else "")
    verified = newly_verified(wt)
    if verified:
        return (f"verified records added or changed by the task (only an interactive PDF check sets verified): "
                f"{', '.join(verified[:5])}" + (f" (+{len(verified) - 5} more)" if len(verified) > 5 else ""))
    for command in task.done:
        rc, output = run_shell(command, wt, timeout)
        if rc != 0:
            return f"done command failed (exit {rc}): {command}: {one_line(output[-300:])}"
    left = untracked_or_modified(wt)  # a `done` command must not write files: they would leak into the next commit
    if left:
        return f"done commands left uncommitted changes: {', '.join(left[:5])}" + (f" (+{len(left) - 5} more)" if len(left) > 5 else "")
    return check_failure(wt, baseline)


def fail_task(task, wt, note, date=None, issue_title=None):
    """Mark the task failed in a commit of its own, on a worktree already clean of its edits. With
    `issue_title`, first file an issue that carries `note`. Returns (status, commit, note)."""
    if issue_title:
        try:
            body = f"The launcher rejected the work of task `{task.name}`: {note}.\n\nThe commit was reset."
            file_issue(wt, task.paper, task.name, issue_title, body, today=date)
        except Exception as e:  # e.g. a paper value file_issue refuses: the report still has the reason
            note = f"{note}; issue not filed: {one_line(e, 80)}"
    set_status(task.path, "failed")
    try:
        return "failed", commit_all(wt, commit_message(task, "failed")), note
    except Exception as e:
        discard_changes(wt)
        return "failed", "-", f"{note}; failure not committed: {str(e)[:120]}"


def run_task(task, wt, logs, timeout, budget=DEFAULT_BUDGET, date=None):
    """Run one task in the worktree and commit it. Returns (status, commit, note)."""
    original = task.path.read_bytes()
    try:  # what is wrong before the agent starts is not its doing
        baseline = [str(e) for e in check_errors(wt)]
    except Exception:  # the guardrail meets the same error and fails the task cleanly
        baseline = None
    set_status(task.path, "running")
    task.batch_date = date  # issues the agent files carry the batch date (agent_command)
    rc, output = run_agent(task, wt, timeout, logs / f"{task.name}.log", budget)
    if rc != 0:
        last = output.strip().splitlines()[-1][:120] if output.strip() else "no output"
        discard_changes(wt)
        return fail_task(task, wt, f"agent exited {rc}: {last}")
    # The candidate commits skip the pre-commit hook (it would run `literarthur check` too, but a rejection
    # there would raise before the guardrail could reset, mark and file): the guardrail's check is the gate.
    committed = False
    reason = note = ""
    try:
        task.path.write_bytes(original)  # the agent may not edit its own task: only the status changes
        restore_generated(wt)  # regenerate keeps hand-added bib fields; and leaves the database alone when a records.yaml is invalid
        regenerate(wt)
        git(wt, "add", "-A")
        issues = stopped_by_agent(task, changed_status(wt, "--cached"))
        if issues:  # it filed issues and did nothing else: keep them, record the stop
            set_status(task.path, "failed")
            reason = check_failure(wt, baseline)
            if not reason:
                return "failed", commit_all(wt, commit_message(task, "failed"), verify=False), \
                    f"stopped by agent: {', '.join(issues)}"
        else:
            set_status(task.path, "done")
            commit = commit_all(wt, commit_message(task, "done"), verify=False)
            committed = True
            reason = guardrail_failure(task, wt, baseline=baseline)
            if not reason:
                return "done", commit, ""
    except Exception as e:  # regenerate, git or the guardrail itself failed
        note = f"{type(e).__name__}: {str(e)[:200]}"
    except BaseException:  # Ctrl-C: never leave a candidate commit nobody checked
        if committed:
            git(wt, "reset", "-q", "--hard", "HEAD~1", check=False)
        raise
    if committed:
        git(wt, "reset", "-q", "--hard", "HEAD~1")
    discard_changes(wt)
    return fail_task(task, wt, reason or note, date, f"Task {task.name} rejected by the guardrail" if reason or committed else None)


def report_text(date, ocr_cap, spent, rows):
    lines = [f"# Batch {date}", "", f"- Branch: `{BATCH_PREFIX}{date}`",
             f"- OCR pages: {spent} spent, cap {ocr_cap} (declared `ocr_pages`, not measured)", "",
             "| Task | Paper | Status | OCR pages (declared) | Commit | Note |", "|---|---|---|---|---|---|"]
    for r in rows:
        note = r["note"].replace("|", "/").replace("\n", " ")
        lines.append(f"| {r['name']} | {r['paper']} | {r['status']} | {r['ocr_pages']} | "
                     f"{r['commit'] or '-'} | {note} |")
    return "\n".join(lines) + "\n"


def progress(line):
    """One progress line of `run`, flushed so a redirected or piped log shows it at once."""
    print(line, flush=True)


def clock():
    return time.strftime("%H:%M:%S")


def duration(seconds):
    m, s = divmod(int(seconds), 60)
    h, m = divmod(m, 60)
    return f"{h}h{m:02d}m{s:02d}s" if h else f"{m}m{s:02d}s"


def run(root, ocr_cap=0, date=None, timeout=DEFAULT_TIMEOUT, budget=DEFAULT_BUDGET):
    root = Path(root)
    date = date or _date.today().isoformat()
    if not DATE_RE.match(date):
        print(f"error: --date must be YYYY-MM-DD, got {date!r}")
        return 2
    if ocr_cap < 0:
        print("error: --ocr-cap must be >= 0")
        return 2
    if budget <= 0:
        print("error: --max-budget-usd must be > 0")
        return 2
    if not any(t.status == "queued" for t in committed_tasks(root)):
        print("no queued tasks (committed at HEAD)")
        return 0
    branch = f"{BATCH_PREFIX}{date}"
    rel = f"{WORKTREES_DIR}/batch-{date}"
    wt = root / rel
    if branch_exists(root, branch) or wt.exists():
        print(f"error: {branch} or {rel} already exists; pick another --date or remove them")
        return 1
    if not is_ignored(root, rel):
        print(f"error: {rel} is not gitignored; add `.scratch/` to .gitignore first")
        return 1
    missing = literarthur_preflight()  # an absent or older command would fail every task after its agent ran
    if missing:
        print(f"error: the `literarthur` command cannot run the checks a batch needs: {missing} ({INSTALL_HINT})")
        return 1
    add_worktree(root, wt, branch)
    logs = wt.parent / f"batch-{date}-logs"
    logs.mkdir(parents=True, exist_ok=True)
    errors = task_errors(wt)

    queued = [t for t in load_tasks(wt) if t.status == "queued"]
    started = time.monotonic()
    progress(f"batch {branch}: {len(queued)} queued task(s), OCR cap {ocr_cap}; worktree {wt}; logs {logs}")
    rows, spent = [], 0
    for i, task in enumerate(queued, 1):
        row = {"name": task.name, "paper": task.paper, "ocr_pages": task.ocr_pages, "commit": "", "note": ""}
        rows.append(row)
        bad = [e for e in errors if e.startswith(str(task.path) + ":")]
        if bad:
            row.update(status="queued", note="skipped: invalid task file (run literarthur check)")
        elif spent + task.ocr_pages > ocr_cap:
            row.update(status="queued", note=f"skipped: {spent} + {task.ocr_pages} OCR pages would pass the cap of {ocr_cap}")
        else:
            spent += task.ocr_pages
            progress(f"[{i}/{len(queued)}] {clock()} start {task.name} ({task.paper}); log {logs / (task.name + '.log')}")
            t0 = time.monotonic()
            status, commit, note = run_task(task, wt, logs, timeout, budget, date)
            row.update(status=status, commit=commit, note=note, elapsed=time.monotonic() - t0)
        took = f" ({duration(row['elapsed'])})" if "elapsed" in row else ""
        progress(f"[{i}/{len(queued)}] {row['status']:7} {task.name}{took} {row['commit']} {row['note']}".rstrip())

    report = wt / TASKS_DIR / REPORTS_DIR / f"{date}.md"
    report.parent.mkdir(parents=True, exist_ok=True)
    report.write_text(report_text(date, ocr_cap, spent, rows), encoding="utf-8", newline="\n")
    commit_all(wt, f"report: batch {date}\n")
    counts = {}
    for r in rows:
        counts[r["status"]] = counts.get(r["status"], 0) + 1
    summary = ", ".join(f"{n} {s}" for s, n in sorted(counts.items()))
    progress(f"{clock()} batch finished in {duration(time.monotonic() - started)}: {summary}")
    print(f"batch {branch} in {wt}; report {TASKS_DIR}/{REPORTS_DIR}/{date}.md")
    return 0


# ---- accept / reject -----------------------------------------------------------

GENERATED = ["INDEX.md", "library.bib"]


def generated_files(root):
    """The generated files of ROOT: INDEX.md, library.bib and, once they exist, the records database."""
    return GENERATED + [n for n in DB_FILES if (Path(root) / n).is_file()]
TRAILER_RE = re.compile(r"^Task: " + re.escape(TASKS_DIR) + r"/([^/\s]+)\.md\s*$", re.M)
SUBJECT_RE = re.compile(r"^task: .+ \((done|failed)\)$")
SETTLED = ("accepted", "rejected")
BatchTask = namedtuple("BatchTask", "name status commit")


class UserError(Exception):
    """A refusal to report to the user (exit code 1), not a bug."""


def report_rows(root, sha, date):
    """The task names listed in the report committed at `sha`, or None when it cannot be read."""
    r = git(root, "show", f"{sha}:{TASKS_DIR}/{REPORTS_DIR}/{date}.md", check=False)
    return set(re.findall(r"^\| ([\w.\-]+) \|", r.stdout, re.M)) if r.returncode == 0 else None


def load_batch(root, date):
    """(branch, [sha of each commit of the batch, oldest first], {task name: BatchTask}) of batch/<date>.

    The batch is anchored on its report: the newest first-parent commit of the branch whose subject is
    `report: batch <date>`. The task commits are the contiguous run of `Task:`-trailer commits just below
    it (a run stops at a commit without a trailer, or whose task the report does not list, so the commits
    the branch was forked from are never taken, whatever branch is checked out). Commits above the report
    (a fix-up of the user's) are part of the batch, merged by `accept <date>`, but are not tasks. A branch
    without a report (a batch cut short) is read from its tip. Raises UserError when the date or the branch
    is wrong, or when no task commit is found."""
    if not DATE_RE.match(date):
        raise UserError(f"date must be YYYY-MM-DD, got {date!r}")
    branch = f"{BATCH_PREFIX}{date}"
    if not branch_exists(root, branch):
        raise UserError(f"branch {branch} does not exist")
    log = [line.split("\x1f", 1) for line in git(root, "log", "--first-parent", "--format=%H%x1f%s", branch).stdout.splitlines()]
    top = next((i for i, (sha, subject) in enumerate(log) if subject == f"report: batch {date}"), None)
    listed = report_rows(root, log[top][0], date) if top is not None else None
    start = 0 if top is None else top + 1
    run = []  # newest first
    for sha, subject in log[start:]:
        body = git(root, "show", "-s", "--format=%B", sha).stdout
        trailer = TRAILER_RE.search(body)
        if not trailer or (listed is not None and trailer.group(1) not in listed):
            break
        run.append((sha, subject, trailer.group(1)))
    found = {}
    for sha, subject, name in reversed(run):  # oldest first, so a later commit of a task wins
        kind = SUBJECT_RE.match(subject)
        if kind:
            found[name] = BatchTask(name, kind.group(1), sha)
    if not found:
        raise UserError(f"no task commit found on {branch} (a `Task:` trailer is what marks one)")
    shas = [sha for sha, subject in reversed(log[:start + len(run)])]
    return branch, shas, found


def commit_paths(root, sha):
    """The paths one commit changes."""
    out = git(root, "diff-tree", "--no-commit-id", "--name-only", "-r", "-z", "--root", sha).stdout
    return [p for p in out.split("\0") if p]


def dirty_paths(root):
    """Every path `git status` lists as changed or untracked."""
    entries, paths, i = git(root, "status", "--porcelain", "-z", "-uall").stdout.split("\0"), [], 0
    while i < len(entries):
        entry, i = entries[i], i + 1
        if len(entry) > 3:
            paths.append(entry[3:])
            if entry[0] in "RC":  # a rename lists the old path as a second field
                i += 1
    return paths


def require_clean(root, affected):
    """UserError when the index holds staged changes or a file of `affected` has uncommitted changes."""
    if git(root, "diff", "--cached", "--quiet", check=False).returncode != 0:
        raise UserError("the index has staged changes; commit or unstage them first")
    clash = sorted(set(dirty_paths(root)) & set(affected))
    if clash:
        raise UserError(f"uncommitted changes in files this would touch: {', '.join(clash[:5])}"
                        + (f" (+{len(clash) - 5} more)" if len(clash) > 5 else ""))


def current_status(root, name):
    """The status of tasks/<name>.md in the checkout, or None when the file is missing."""
    path = Path(root) / TASKS_DIR / f"{name}.md"
    return (parse_frontmatter(path.read_text(encoding="utf-8")) or {}).get("status", "") if path.is_file() else None


def git_operation(root, args, cont, abort):
    """Run a git command that may stop on conflicts. A conflict limited to the generated files (INDEX.md,
    library.bib, the records database) is resolved by taking our side and regenerating them; then `cont`
    carries on. Any other conflict or failure, the regeneration's included, runs `abort` (which restores
    the checkout) and raises UserError."""
    r = git(root, *args, check=False)
    while r.returncode != 0:
        conflicted = git(root, "diff", "--name-only", "-z", "--diff-filter=U", check=False).stdout.split("\0")
        conflicted = [p for p in conflicted if p]
        other = [p for p in conflicted if p not in generated_files(root) + list(DB_FILES)]
        if not conflicted or other:
            git(root, *abort, check=False)
            raise UserError(f"git {args[0]} aborted, the checkout is as it was: "
                            + (f"conflicts in {', '.join(other[:5])}" if other else one_line(r.stderr or r.stdout)))
        git(root, "checkout", "--ours", "--", *conflicted)
        try:
            regenerate(root)
        except (RuntimeError, OSError) as e:  # no literarthur command, or `build db` crashed
            git(root, *abort, check=False)
            raise UserError(f"git {args[0]} aborted, the checkout is as it was: "
                            f"could not regenerate {', '.join(conflicted[:5])}: {one_line(e, 200)}") from None
        git(root, "add", "--", *generated_files(root))
        r = git(root, "-c", "core.editor=true", *cont, check=False)


def commit_status(root, names, status, message, regen=False):
    """Set `status` in the task files of `names` (with `regen`, also regenerate the generated files, in
    case the merge left them stale) and commit. When the regeneration or the commit fails (the pre-commit
    hook), the files go back to HEAD and UserError is raised."""
    for name in names:
        set_status(Path(root) / TASKS_DIR / f"{name}.md", status)
    paths = [f"{TASKS_DIR}/{n}.md" for n in names]
    try:
        if regen:
            paths += generated_files(root)
            regenerate(root)
            paths += [n for n in generated_files(root) if n not in paths]  # a database it created
        git(root, "add", "--", *paths)
        git(root, "commit", "-q", "-m", message)
    except (RuntimeError, OSError) as e:
        git(root, "reset", "-q", "HEAD", "--", *paths, check=False)
        git(root, "checkout", "--", *paths, check=False)
        raise UserError(f"could not commit the {status} status, files restored: {one_line(e, 200)}") from None


def accept(root, date, names=()):
    """Merge batch/<date> (no names) or cherry-pick the named tasks' commits, then mark them `accepted`."""
    root, names = Path(root), list(dict.fromkeys(names))
    branch, shas, batch = load_batch(root, date)
    for n in names:
        if n not in batch:
            raise UserError(f"{n} is not a task of {branch}")
        if batch[n].status != "done":
            raise UserError(f"task {n} is {batch[n].status} in {branch}: only a done task can be accepted")
        if current_status(root, n) != "queued":
            raise UserError(f"task {n} is {current_status(root, n) or 'missing'} in this checkout: "
                            "only a queued task can be cherry-picked")
    picked = sorted((batch[n].commit for n in names), key=shas.index)
    touched = {p for sha in (picked or shas) for p in commit_paths(root, sha)}
    require_clean(root, touched | set(generated_files(root)))
    cards = [p for p in dirty_paths(root) if p.startswith("papers/")]
    if cards:  # INDEX.md and library.bib are rebuilt from the working tree: a card in progress would leak in
        raise UserError(f"uncommitted changes under papers/ would leak into INDEX.md and library.bib: {', '.join(cards[:5])}"
                        + (f" (+{len(cards) - 5} more)" if len(cards) > 5 else ""))
    if names:
        git_operation(root, ["cherry-pick", *picked], ["cherry-pick", "--continue"], ["cherry-pick", "--abort"])
        marked, how = names, "cherry-picked"
    else:
        git_operation(root, ["merge", "--no-ff", "-m", f"accept: merge {branch}", branch],
                      ["commit", "--no-edit"], ["merge", "--abort"])
        marked = [n for n, t in batch.items() if t.status == "done" and current_status(root, n) == "done"]
        how = "merged"
    if marked:
        commit_status(root, marked, "accepted", f"accept: {', '.join(marked)} (batch {date})\n", regen=True)
    print(f"{how} {branch}; accepted: {', '.join(marked) or 'none'}")
    return 0


def reject(root, date, names=()):
    """Mark the named tasks of batch/<date> (default: every `done` one not yet accepted or rejected) `rejected`."""
    root, names = Path(root), list(dict.fromkeys(names))
    branch, shas, batch = load_batch(root, date)
    for n in names:
        if n not in batch:
            raise UserError(f"{n} is not a task of {branch}")
        if batch[n].status not in ("done", "failed"):
            raise UserError(f"task {n} is {batch[n].status} in {branch}")
        if current_status(root, n) in SETTLED:
            raise UserError(f"task {n} is already {current_status(root, n)}")
    todo = names or [n for n, t in batch.items() if t.status == "done"]
    todo = [n for n in todo if current_status(root, n) not in SETTLED]
    missing = [n for n in todo if current_status(root, n) is None]
    if missing:
        raise UserError(f"no task file in this checkout for: {', '.join(missing)}")
    if not todo:
        print(f"nothing to reject in {branch}")
        return 0
    require_clean(root, {f"{TASKS_DIR}/{n}.md" for n in todo})
    commit_status(root, todo, "rejected", f"reject: {', '.join(todo)} (batch {date})\n")
    print(f"rejected: {', '.join(todo)}")
    return 0


# ---- generate ------------------------------------------------------------------

NEW_DONE = "literarthur check --new=HEAD~1"  # run on the candidate commit: the papers absent from its parent


def check_paper_done(folder):
    """The `done` command of a task about one paper: `literarthur check` limited to that folder, so an unrelated
    failure elsewhere in the base does not hide the fix. The command goes through the shell, so a folder
    name is accepted only when it is plain (FOLDER_RE); ValueError otherwise."""
    if not FOLDER_RE.fullmatch(folder):
        raise ValueError(f"the folder name {folder!r} is not plain (only letters, digits, `_`, `.`, `-`)")
    return f"literarthur check --paper {folder}"

INGEST_SKILL = ".claude/skills/ingest-papers/SKILL.md"
MECHANICAL = (KIND_CARD_FIELD, KIND_STALE_TAG, KIND_CORRECTION_STALE)  # fixable by an agent from the base itself
SKIPPED_KINDS = ("generated",)  # INDEX.md / library.bib out of date: every task and `accept` regenerates them
RULING_RE = re.compile(r"^[ \t]*(?:[-*][ \t]+)?(primary|rename)[ \t]*:[ \t]*([\w.\-]+)[ \t]*$", re.I | re.M)
PDF_PAGE_RE = re.compile(rb"/Type\s*/Page(?!s)\b")
# A value of a task's frontmatter: the flat parser splits lists on commas and reads nothing else.
FRONTMATTER_VALUE_RE = re.compile(r"[^,\[\]\r\n#]+")
Generated = namedtuple("Generated", "name outcome")  # outcome: "created", "exists" or "skipped: <reason>"


def short_hash(*parts):
    return hashlib.sha1("\0".join(parts).encode("utf-8")).hexdigest()[:6]


def pdf_page_count(pdf):
    """The number of pages of a PDF: pypdfium2 when it is installed, else a count of `/Type /Page`
    objects in the file. 0 when neither tells (compressed object streams hide the page objects)."""
    try:
        import pypdfium2
        doc = pypdfium2.PdfDocument(str(pdf))
        try:
            pages = len(doc)
        finally:
            doc.close()
        if pages:
            return pages
    except Exception:  # not installed, or a PDF it cannot read
        pass
    return len(PDF_PAGE_RE.findall(Path(pdf).read_bytes()))


def write_task(root, name, paper, allowed, done, ocr_pages, body, web=()):
    """Create tasks/<name>.md with status `queued`. False when a file of that name exists already."""
    for value in [paper, *allowed, *done, *web]:
        if not FRONTMATTER_VALUE_RE.fullmatch(value):
            raise ValueError(f"not a plain frontmatter value: {value!r}")
    lines = ["---", "status: queued", f"paper: {paper}", f"allowed: [{', '.join(allowed)}]",
             f"done: [{', '.join(done)}]", f"ocr_pages: {ocr_pages}"]
    if web:
        lines.append(f"web: [{', '.join(web)}]")
    folder = Path(root) / TASKS_DIR
    folder.mkdir(parents=True, exist_ok=True)
    try:
        with open(folder / f"{name}.md", "x", encoding="utf-8", newline="\n") as fh:  # never overwrite
            fh.write("\n".join(lines + ["---", body.strip(), ""]))
    except FileExistsError:
        return False
    return True


def make_task(root, existing, name, *fields, **options):
    """write_task unless a task of that name exists (any status); a Generated outcome either way."""
    if name in existing:
        return Generated(name, "exists")
    try:
        created = write_task(root, name, *fields, **options)
    except ValueError as e:
        return Generated(name, f"skipped: {e}")
    existing.add(name)
    return Generated(name, "created" if created else "exists")


def paper_folder(root, paper):
    """The folder name of papers/ that a `paper:` value (folder or key) designates, or None."""
    if (Path(root) / PAPERS_DIR / paper).is_dir():
        return paper
    return next((folder for fm, folder in load_cards(root) if fm["key"] == paper), None)


def issue_files(root):
    folder = Path(root) / ISSUES_DIR
    return [f for f in sorted(folder.glob("*.md")) if f.name.lower() != "readme.md"] if folder.is_dir() else []


def decision_text(text):
    """The text of an issue's `## Decision` section (after its heading, outside code fences), or None."""
    lines = text.splitlines()
    fenced, head = False, None
    for n, line in enumerate(lines):
        if re.match(r"\s*(```|~~~)", line):
            fenced = not fenced
        elif not fenced and line.rstrip() == ISSUE_DECISION_HEADING:
            head = n
    return None if head is None else "\n".join(lines[head + 1:]).strip()


def issue_task_name(path):
    """The task name of an issue file: its stem as a slug plus a short hash of its file name."""
    return f"issue-{slugify(path.stem)}-{short_hash(path.name)}"  # the hash keeps long or look-alike stems apart


def issue_task(root, existing, titles, path):
    """The task for one `decided` issue, or None when the issue is not decided."""
    text = path.read_text(encoding="utf-8")
    fm = parse_frontmatter(text) or {}
    if fm.get("status") != "decided":
        return None
    name = issue_task_name(path)
    if name in existing:
        return Generated(name, "exists")
    ruling = RULING_RE.search(text)
    if ruling:
        verb, target = ruling.group(1).lower(), ruling.group(2)
    elif decision_text(text):
        verb, target = "ruling", None  # a free-text ruling: the agent reads the Decision section
    else:
        return Generated(name, f"skipped: no `primary: <tag>` or `rename: <folder>` line and no `## Decision` "
                               f"text in {ISSUES_DIR}/{path.name}")
    paper = fm.get("paper")
    folder = paper_folder(root, paper) if isinstance(paper, str) and paper else None
    if not folder:
        return Generated(name, f"skipped: no paper {paper!r} in {PAPERS_DIR}/")
    base = f"{PAPERS_DIR}/{folder}"
    done_folder = target if verb == "rename" else folder
    try:
        check_paper_done(folder)
        done = check_paper_done(done_folder)
    except ValueError as e:
        return unsafe_folder_issue(root, titles, f"{ISSUES_DIR}/{path.name}", str(e))
    if verb == "primary":
        try:
            known = load_tag_table(root)
        except ValueError as e:
            return Generated(name, f"skipped: {e}")
        if target not in known:
            return Generated(name, f"skipped: `primary: {target}` is not a tag of tags.toml")
        allowed = [f"{base}/card.md"]
        todo = (f"Make `{target}` the Primary tag of `{base}/card.md`: the first entry of its `tags:` list. Move it "
                "to the front if the card has it, add it there if not, and keep the other tags in their order. "
                "The paper keeps its folder; the card has no `topic:` field.")
    elif verb == "ruling":
        # the two texts only so that `literarthur build lite` may rewrite them after a corrections.yaml change
        allowed = [f"{base}/card.md", f"{base}/corrections.yaml", f"{base}/records.yaml",
                   f"{base}/{folder}.lite.md", f"{base}/{folder}.si.lite.md"]
        todo = ("The ruling is the text of the issue's `## Decision` section, in the user's own words. Carry it out "
                f"by editing only the paper's `card.md`, `corrections.yaml` and `records.yaml`. Never edit a `.lite.md` "
                f"by hand: after a `corrections.yaml` change run `literarthur build lite {folder}`, which "
                "rewrites it. If the ruling needs anything else (another file, a tag added to tags.toml, a "
                "synthesis page, a folder rename), or you cannot tell what it asks, change nothing and file an issue "
                "that says why.")
    else:
        if (Path(root) / PAPERS_DIR / target).exists():
            return Generated(name, f"skipped: {PAPERS_DIR}/{target} exists already")
        allowed = [f"{base}/**", f"{PAPERS_DIR}/{target}/**"]
        todo = (f"Rename the folder `{base}` to `{PAPERS_DIR}/{target}`: the paper's files keep their relative "
                f"paths, and `{folder}.lite.md` becomes `{target}.lite.md`, and a supplement's `{folder}.si.lite.md` "
                f"becomes `{target}.si.lite.md` (`literarthur check` wants both named after their folder). Leave the card's `key:` as it is. You have no tool to delete or move a file: "
                "if you cannot finish the rename, stop and file an issue instead of leaving two folders.")
    body = (f"Carry out the ruling the user wrote in `{ISSUES_DIR}/{path.name}` for the paper `{paper}`.\n\n"
            f"{todo}\n\nWrite only the allowed paths; do not edit the issue (the user marks it `done` after "
            f"reviewing your work). Run `{done}` when done: it must "
            f"print OK.\n\n"
            f"The issue, as the user left it:\n\n{text.strip()}\n")
    return make_task(root, existing, name, folder, allowed, [done], 0, body)


def generate_from_issues(root, existing, titles, only=None):
    """The tasks of the decided issues; with ONLY (a list of issue files), of those files alone."""
    files = issue_files(root) if only is None else only
    return [r for r in (issue_task(root, existing, titles, f) for f in files) if r]


def issue_file(root, value):
    """The issue file a `--issue` value names: a path, or a file name (with or without .md) under issues/."""
    folder = (Path(root) / ISSUES_DIR).resolve()
    for candidate in (Path(value), Path(root) / value, folder / value, folder / f"{value}.md"):
        if candidate.is_file() and candidate.suffix == ".md" and candidate.resolve().parent == folder \
                and candidate.name.lower() != "readme.md":
            return candidate.resolve()
    raise UserError(f"no issue {value!r} in {ISSUES_DIR}/")


def ingestion_body(pdf_name, relpath):
    return f"""Ingest one new paper into this knowledge base: the PDF `{pdf_name}`, dropped loose in the user's `papers/`.
Follow `{INGEST_SKILL}` (and AGENTS.md), with these changes because you run unattended in a batch worktree:

- The PDF is not in this worktree (PDFs are gitignored). It is in the user's checkout, three folders up from
  here: `{relpath}`. Step 1 (the scan) and step 2 (go / no-go) are done: the user queued this task and set the
  OCR page budget. Convert only this PDF.
- Step 3: run `python tools/ocr/mistral-ocr.py "{relpath}" -o papers --dry-run` first, then the same command
  without `--dry-run`. `-o papers` writes `papers/<Year>_<Author>_<keywords>/` here, in the worktree; the script
  also moves the PDF into that folder's `not_to_use/`. Never pass `--force`. Never read or print the API key.
- Step 4 (DOI, duplicates): look the DOI up with `{CROSSREF_CLI} work <DOI>` (which also gives volume, issue,
  pages, publisher and URL), find a missing DOI with `{CROSSREF_CLI} search "<title>"` and get its BibTeX with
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
"""


def pdf_task(root, existing, pdf):
    name = f"ingest-{slugify(pdf.stem)[:40]}-{short_hash(pdf.name)}"
    if name in existing:
        return Generated(name, "exists")
    if re.search(r'["%\r\n]', pdf.name):
        return Generated(name, f"skipped: {pdf.name} has a quote, % or line break in its name; rename it")
    pages = pdf_page_count(pdf)
    if pages < 1:
        return Generated(name, f"skipped: cannot count the pages of {pdf.name}")
    relpath = "/".join([".."] * (len(WORKTREES_DIR.split("/")) + 1) + [PAPERS_DIR, pdf.name])
    paper = re.sub(r"[^\w.\-]+", "_", pdf.stem).strip("_")[:80] or "new_paper"
    allowed = [f"{PAPERS_DIR}/**"]  # the new folder's name is known only after the OCR
    return make_task(root, existing, name, paper, allowed, [NEW_DONE], pages, ingestion_body(pdf.name, relpath),
                     web=["api.crossref.org", "doi.org"])


def generate_from_pdfs(root, existing):
    folder = Path(root) / PAPERS_DIR
    pdfs = sorted(f for f in folder.iterdir() if f.is_file() and f.suffix.lower() == ".pdf") if folder.is_dir() else []
    return [pdf_task(root, existing, pdf) for pdf in pdfs]


def relative_message(root, message):
    """A `literarthur check` message with the checkout's path taken off, so it reads the same on every machine."""
    root = str(Path(root).resolve())
    for prefix in (root + os.sep, root + "/"):
        message = message.replace(prefix, "")
    return message.replace("\\", "/")


FIX_STEPS = {
    KIND_CARD_FIELD: (
        "Fill every missing field in `{card}`. Take each value from the paper itself (the first "
        f"page of its `.lite.md`, `assets/references.md`) or, for a DOI, from `{CROSSREF_CLI} work <DOI>` or "
        f"`{CROSSREF_CLI} search \"<title>\"` when the task has Crossref access; never guess. `doi: none` when the paper prints no DOI. The card format is step 6 of "
        f"`{INGEST_SKILL}`. When a value cannot be found, stop and file an issue."),
    KIND_STALE_TAG: (
        "Fix the tags of `{card}`. A tag the list lacks is replaced by the list tag that means the "
        "same, or dropped when another tag already says it; the list is `tags.toml`, which "
        "you must not edit. The tags in the list: {tags}. When the paper truly needs a tag that is not in the "
        "list, stop and file an issue."),
    KIND_CORRECTION_STALE: (
        "The paper's `corrections.yaml` is valid but its `.lite.md` does not carry the corrections. Run "
        "`literarthur build lite {folder}` (from this worktree's root); it rewrites "
        "`{lite}` (and the supplement's `.si.lite.md`, when the paper has one). When it reports a difference and writes nothing, the text was edited by hand or the correction "
        "no longer matches: stop and file an issue; never edit the `.lite.md` or `corrections.yaml` yourself."),
}
FIX_ORDER = (KIND_CARD_FIELD, KIND_STALE_TAG, KIND_CORRECTION_STALE)


def fix_task(root, existing, paper, kinds):
    """One task for all the mechanical failures of one paper (`kinds`: kind -> messages). Its `done` command
    checks that paper alone, so two tasks about one paper could not both pass: hence one task per paper."""
    messages = sorted(m for found in kinds.values() for m in found)
    name = f"fix-{slugify(paper)[:40]}-{short_hash(paper, *messages)}"
    done = check_paper_done(paper)
    folder = f"{PAPERS_DIR}/{paper}"
    lite = f"{folder}/{paper}.lite.md"
    card = f"{folder}/card.md"
    allowed = ([card] if KIND_CARD_FIELD in kinds or KIND_STALE_TAG in kinds else []) \
        + ([lite, f"{folder}/{paper}.si.lite.md"] if KIND_CORRECTION_STALE in kinds else [])  # build lite rewrites both
    try:
        table = load_tag_table(Path(root))
    except ValueError:
        table = {}
    tags = ", ".join(f"{n} ({d})" if d else n for n, d in sorted(table.items()))
    steps = "\n".join(f"{i}. " + FIX_STEPS[k].format(card=card, lite=lite, folder=paper, tags=tags)
                      for i, k in enumerate((k for k in FIX_ORDER if k in kinds), 1))
    listing = "\n".join(f"- {m}" for m in messages)
    body = (f"`literarthur check` reports {'a problem' if len(messages) == 1 else 'problems'} with the paper "
            f"`{paper}` that can be fixed from the base itself:\n\n{listing}\n\n{steps}\n\n"
            f"Write only the allowed paths. Run `{done}` when done: it must print OK.\n")
    return make_task(root, existing, name, paper, allowed, [done], 0, body)


def file_generate_issue(root, titles, paper, title, body):
    """File an open issue unless one with this title is still open or decided. A `Generated` either way."""
    key = " ".join(title.split())
    if key in titles:
        return Generated(title, "exists")
    try:
        file_issue(root, paper, None, title, body)
    except ValueError as e:
        return Generated(title, f"skipped: {e}")
    titles.add(key)
    return Generated(title, "issue filed")


def check_issue(root, titles, paper, kind, messages, note=""):
    """File an open issue for a failure that needs the user's judgement, unless one with this title exists."""
    title = f"Check failure: {kind}" + (f" in {paper}" if paper else "") + f" ({short_hash(kind, *messages)})"
    body = (f"`literarthur check` reports a failure ({kind}) that no agent can repair from the base "
            "alone:\n\n" + "\n".join(f"- {m}" for m in messages) + (f"\n\n{note}" if note else "")
            + "\n\nThe user rules on it.")
    return file_generate_issue(root, titles, paper or "base", title, body)


def unsafe_folder_issue(root, titles, source, reason):
    """No task can be made because a folder name is not safe in a shell command: say so in an issue."""
    title = f"Cannot generate a task for {source} ({short_hash(source, reason)})"
    body = (f"`tasks.py generate` made no task for {source}: {reason}. A task's `done` command runs through the "
            "shell, so it is built only for folder names of letters, digits, `_`, `.` and `-`. Rename the folder "
            "(it needs a task or your own hands), then run `generate` again.")
    return file_generate_issue(root, titles, "base", title, body)


def issue_titles(root):
    """The titles (first heading) of the issues still being handled (`open` or `decided`). A `done` issue
    does not block: when its failure comes back, it is filed again."""
    titles = set()
    for f in issue_files(root):
        text = f.read_text(encoding="utf-8")
        m = re.search(r"^# (.+)$", text, re.M)
        if m and (parse_frontmatter(text) or {}).get("status") in ("open", "decided"):
            titles.add(" ".join(m.group(1).split()))
    return titles


def generate_from_check(root, existing, titles):
    """A paper whose failures are all mechanical gets one fix task. A paper with any other failure gets
    issues instead, for all its failures: a fix task could not make its own `done` check pass."""
    papers = {}
    try:
        errors = check_errors(root)
    except RuntimeError as e:  # the command could not run: not the base's fault, so nothing is filed
        print(f"warning: no task or issue from the check: {e}", file=sys.stderr)
        errors = []
    for e in errors:
        kind = getattr(e, "kind", "other")
        if kind not in SKIPPED_KINDS:
            papers.setdefault(getattr(e, "paper", None), {}).setdefault(kind, []).append(relative_message(root, str(e)))
    results = []
    for paper, kinds in sorted(papers.items(), key=lambda kv: kv[0] or ""):
        note = ""
        if paper and all(k in MECHANICAL for k in kinds):
            try:
                check_paper_done(paper)
            except ValueError as e:
                note = f"No fix task was made: {e}."
            else:
                results.append(fix_task(root, existing, paper, kinds))
                continue
        elif paper and any(k in MECHANICAL for k in kinds):
            note = ("No fix task was made for this paper: it also has failures that need your judgement, and a "
                    "fix task could not make its own check pass while they stand.")
        for kind, messages in sorted(kinds.items()):
            results.append(check_issue(root, titles, paper, kind, messages, note))
    return results


def generate(root, issues_only=False, issue=None):
    """Create the queued tasks (and open issues) that the base calls for, in ROOT's checkout. Skips what
    exists, so it can be run again and again. ISSUES_ONLY: from the decided issues alone. ISSUE: from that
    one issue file (a path, or a file name under issues/)."""
    root = Path(root)
    existing = {t.name for t in load_tasks(root)}
    titles = issue_titles(root)
    if issue is not None:
        path = issue_file(root, issue)
        results = generate_from_issues(root, existing, titles, [path]) \
            or [Generated(issue_task_name(path), f"skipped: {ISSUES_DIR}/{path.name} is not decided")]
        return print_generated(results)
    results = generate_from_issues(root, existing, titles)
    if not issues_only:
        results += generate_from_pdfs(root, existing) + generate_from_check(root, existing, titles)
    return print_generated(results)


def print_generated(results):
    """One line per result and a summary line (the output of `generate` and `backfill`)."""
    for r in results:
        print(f"{r.outcome} {r.name}" if r.outcome in ("created", "exists", "issue filed") else f"skipped {r.name}: {r.outcome[9:]}")
    made = sum(r.outcome == "created" for r in results)
    filed = sum(r.outcome == "issue filed" for r in results)
    print(f"generated {made} task(s), filed {filed} issue(s)" + ("; commit the new tasks before `run`" if made else ""))
    return 0


# ---- backfill: records for the papers a synthesis question needs ------------------

CITED_KEY_RE = re.compile(r"\[@([^\]\s,#]+)")


def cited_keys(text):
    """The card keys a synthesis page cites, in order of first use. Code spans and fenced blocks are not
    read, as in `literarthur check`."""
    body = re.sub(r"^(```|~~~).*?^\1[ \t]*$", "", text, flags=re.S | re.M)
    body = re.sub(r"`[^`\n]*`", "", body)
    return list(dict.fromkeys(CITED_KEY_RE.findall(body)))


def synthesis_page(root, source):
    """The synthesis page `source` designates (a path, or a name with or without `.md` under synthesis/),
    or None when it designates none."""
    for candidate in (Path(source), Path(root) / source, Path(root) / SYNTHESIS_DIR / source,
                      Path(root) / SYNTHESIS_DIR / f"{source}.md"):
        try:
            if candidate.suffix == ".md" and candidate.is_file() and candidate.name.lower() != "readme.md":
                return candidate
        except OSError:  # a question is not a path
            continue
    return None


def records_done(folder):
    """The `done` commands of a records task: the file exists and parses, and the paper checks."""
    return [f"literarthur records validate {PAPERS_DIR}/{folder}/records.yaml", check_paper_done(folder)]


def records_body(folder, key, question, page):
    done = records_done(folder)[1]
    where = f"The question comes from the synthesis page `{page}`.\n\n" if page else ""
    return (f"Extract the records of one paper, `{PAPERS_DIR}/{folder}/` (key `{key}`), which has no `records.yaml` yet. "
            f"A synthesis question needs its numbers:\n\n> {question}\n\n{where}"
            f"Follow `{INGEST_SKILL}` step 7 and AGENTS.md, section Records (the schema is in the docs of "
            "`crates/core/src/records.rs`):\n\n"
            f"- Read `{PAPERS_DIR}/{folder}/card.md` and `{PAPERS_DIR}/{folder}/{folder}.lite.md`. Record the rate "
            "constants, G-values, beam parameters and findings that bear on the question, each with the PDF page "
            "whose `<!-- page N -->` marker holds it, in the paper's own units, with its conditions.\n"
            "- Never set or change `verified`, nor edit a record that has it: an unattended task never does; it is set "
            "only interactively, after a PDF check. When the OCR of a value looks garbled, leave that record out and file an issue "
            "(`issues/README.md`).\n"
            f"- Write only `{PAPERS_DIR}/{folder}/records.yaml`. The launcher rebuilds `records.sql` and "
            "`records.sqlite`; do not run `literarthur build db`.\n"
            f"- Run `literarthur records validate {PAPERS_DIR}/{folder}/records.yaml` and `{done}` until both are "
            "clean. When the paper holds nothing for the question, write `schema_version: 2` and `records: []`.\n")


def records_task(root, existing, titles, folder, key, question, page):
    name = f"records-{slugify(folder)[:40]}-{short_hash(folder)}"
    if name in existing:
        return Generated(name, "exists")
    if (Path(root) / PAPERS_DIR / folder / "records.yaml").is_file():
        return Generated(name, f"skipped: {PAPERS_DIR}/{folder}/records.yaml exists already")
    try:
        done = records_done(folder)
    except ValueError as e:
        return unsafe_folder_issue(root, titles, f"{PAPERS_DIR}/{folder}", str(e))
    body = records_body(folder, key, question, page)
    return make_task(root, existing, name, folder, [f"{PAPERS_DIR}/{folder}/records.yaml"], done, 0, body)


def backfill(root, source, papers=()):
    """Create one queued task per paper that has no records.yaml, for a synthesis question.

    `source` is a synthesis page (path, or name under synthesis/): its question is the one in its
    frontmatter, and the papers are the ones it cites, plus `papers` (card keys or folder names). Any other
    `source` is the question itself, and `papers` must name the papers. A paper that already has a
    records.yaml, or whose task exists (any status), is skipped. Returns the exit code (2 on a bad call)."""
    root = Path(root)
    page = synthesis_page(root, source)
    if page:
        text = page.read_text(encoding="utf-8")
        question = " ".join(str((parse_frontmatter(text) or {}).get("question") or source).split())
        wanted = cited_keys(text) + list(papers)
        label = f"{SYNTHESIS_DIR}/{page.name}"
    else:
        question, wanted, label = " ".join(source.split()), list(papers), ""
        if not question or not wanted:
            print("error: give a synthesis page, or a question together with --paper KEY")
            return 2
    keys = {}  # folder -> card key
    cards = {}  # card key -> folder
    for fm, folder in load_cards(root):
        cards[fm["key"]] = folder
        keys[folder] = fm["key"]
    existing = {t.name for t in load_tasks(root)}
    titles = issue_titles(root)
    results, seen = [], set()
    for ref in dict.fromkeys(wanted):
        folder = cards.get(ref) or (ref if ref in keys else None)
        if not folder:
            results.append(Generated(ref, f"skipped: no paper {ref!r} in {PAPERS_DIR}/"))
        elif folder not in seen:
            seen.add(folder)
            results.append(records_task(root, existing, titles, folder, keys[folder], question, label))
    if not results:
        print("the page cites no paper")
    return print_generated(results)


def main(argv):
    p = argparse.ArgumentParser(prog="tasks.py", description=__doc__.split("\n")[0])
    p.add_argument("--root", default=str(REPO_ROOT), help="repository root (default: this repository)")
    sub = p.add_subparsers(dest="cmd", required=True)
    sub.add_parser("list", help="list tasks")
    gen = sub.add_parser("generate", help="create queued tasks (and open issues) from decided issues, loose PDFs and `literarthur check` failures")
    which = gen.add_mutually_exclusive_group()
    which.add_argument("--issues", action="store_true", help="from the decided issues only")
    which.add_argument("--issue", metavar="FILE", help="from this one issue (a path, or a file name under issues/)")
    b = sub.add_parser("backfill", help="create queued tasks that extract records for the papers a synthesis question needs")
    b.add_argument("source", help="a synthesis page (path or name under synthesis/), or a question")
    b.add_argument("--paper", action="append", default=[], metavar="KEY",
                   help="a paper (card key or folder) to include; repeatable; required with a bare question")
    for verb, text in (("accept", "merge batch/<date>, or cherry-pick the named tasks, and mark them accepted"),
                       ("reject", "mark the named tasks (default: every done one) of batch/<date> rejected")):
        a = sub.add_parser(verb, help=text)
        a.add_argument("date", help="batch date, YYYY-MM-DD")
        a.add_argument("tasks", nargs="*", help="task names (default: the whole batch)")
    r = sub.add_parser("run", help="run the queued tasks in a batch worktree")
    r.add_argument("--ocr-cap", type=int, default=0, help="most OCR pages this batch may spend (default 0)")
    r.add_argument("--date", help="batch date, YYYY-MM-DD (default today)")
    r.add_argument("--timeout", type=int, default=DEFAULT_TIMEOUT, help="seconds allowed per task")
    r.add_argument("--max-budget-usd", type=float, default=DEFAULT_BUDGET, dest="budget",
                   help=f"most API dollars one task may spend (default {DEFAULT_BUDGET:g})")
    args = p.parse_args(argv[1:])
    root = Path(args.root)
    if args.cmd == "list":
        return list_tasks(root)
    if args.cmd == "generate":
        try:
            return generate(root, issues_only=args.issues, issue=args.issue)
        except UserError as e:
            print(f"error: {e}")
            return 1
    if args.cmd == "backfill":
        return backfill(root, args.source, args.paper)
    if args.cmd in ("accept", "reject"):
        try:
            return (accept if args.cmd == "accept" else reject)(root, args.date, args.tasks)
        except UserError as e:
            print(f"error: {e}")
            return 1
    return run(root, args.ocr_cap, args.date, args.timeout, args.budget)


if __name__ == "__main__":
    sys.exit(main(sys.argv))
