#!/usr/bin/env python3
"""Ingest runs: the Dashboard's way to convert and index PDFs (glossary: Ingest run).

    python tools/base/ingest.py [--root ROOT] new PDF [PDF ...]          write a status file, print its path
    python tools/base/ingest.py [--root ROOT] run STATUS [--budget USD] [--claude EXE] [--timeout S]
    python tools/base/ingest.py [--root ROOT] mark STATUS INDEX --state S [--step T] [--folder F] [--error E]
    python tools/base/ingest.py [--root ROOT] store FOLDER [--si]         move the PDF to the PDF store
    python tools/base/ingest.py [--root ROOT] duplicate FOLDER            move a duplicate out of the base

A status file (`.scratch/dashboard/ingest-<stamp>.json`) is the run's selection and its
progress, one entry per PDF:

    {"started": ISO, "pid": N | null, "budget": USD, "log": REL,
     "entries": [{"pdf": REL, "kind": "paper" | "si", "target": FOLDER | null,
                  "state": "queued" | "processing" | "done" | "duplicate" | "failed",
                  "step": TEXT, "folder": FOLDER | null, "error": TEXT | null}],
     "final": null | {"ok": bool, "output": TEXT}}

`run` works through the entries in order, one headless `claude -p` agent per PDF running the
ingest-papers skill (section "Headless (Dashboard)") on that PDF alone, with a USD budget each.
The agent reports its steps with `mark`; when it ends, an entry still `processing` becomes `done`
if its folder has a card.md, else `failed` (with the agent's exit code and output tail). After
the last entry it runs `literarthur build index`, `bib`, `db` and `check.py` once and records the result
in `final`. Nothing is committed. One run at a time: `.scratch/dashboard/ingest.lock` holds the
launcher's PID; a lock whose process is gone is taken over.

`store` is step 5 of the skill (move the PDF to the PDF store, copy ocr.json, never overwrite)
and `duplicate` moves a duplicate's new folder to `.scratch/duplicates/`, so the headless agent
needs no general shell. Standard library only.
"""
import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
from datetime import datetime
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import settings as settings_mod  # noqa: E402
import tasks as tasks_mod  # noqa: E402
from check import PAPERS_DIR, REPO_ROOT  # noqa: E402

STATE_DIR = ".scratch/dashboard"
LOCK_NAME = "ingest.lock"
DUPLICATES_DIR = ".scratch/duplicates"
STATES = ("queued", "processing", "done", "duplicate", "failed")
DEFAULT_BUDGET = 3.0  # US dollars per PDF (claude --max-budget-usd)
DEFAULT_TIMEOUT = 3600  # seconds per PDF
# a tools/base script, or `literarthur <args>` (the records database: `literarthur build db`)
FINAL_STEPS = (["literarthur", "build", "index"], ["literarthur", "build", "bib"], ["literarthur", "build", "db"],
               ["check.py"])
IS_WINDOWS = os.name == "nt"

SKILL = ".claude/skills/ingest-papers/SKILL.md"
INGEST = "python tools/base/ingest.py"
BASH_RULES = (
    "Bash(python -I .claude/skills/ingest-papers/scan.py *)",
    "Bash(python tools/ocr/mistral-ocr.py *)",
    "Bash(literarthur settings)",
    "Bash(literarthur page *)",
    "Bash(python tools/base/check.py)", "Bash(python tools/base/check.py *)",
    f"Bash({INGEST} mark *)", f"Bash({INGEST} store *)", f"Bash({INGEST} duplicate *)",
) + tasks_mod.CROSSREF_RULES  # Crossref through the shared client (`literarthur crossref`), not WebFetch
EDIT_GLOBS = (f"{PAPERS_DIR}/**", "issues/*.md", "AGENTS.md")
WEB_DOMAINS = ("doi.org",)  # only for a DOI Crossref does not know (`literarthur crossref` exits 3)


# ---- status file -------------------------------------------------------------

def write_json(path, data):
    """Write atomically: the Dashboard may read the file at any moment."""
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp = tempfile.mkstemp(dir=path.parent, prefix=path.name, suffix=".tmp")
    with os.fdopen(fd, "w", encoding="utf-8") as f:
        json.dump(data, f, ensure_ascii=False, indent=1)
    os.replace(tmp, path)


def read_json(path):
    return json.loads(Path(path).read_text(encoding="utf-8"))


def entry_for(root, pdf):
    """A queued entry for one PDF: a loose papers/x.pdf is a paper, papers/<folder>/x.pdf a supplement."""
    p = Path(pdf)
    p = (p if p.is_absolute() else Path(root) / p).resolve()
    rel = p.relative_to(Path(root).resolve())
    parts = rel.parts
    if p.suffix.lower() != ".pdf" or parts[0] != PAPERS_DIR or len(parts) not in (2, 3):
        raise ValueError(f"not a loose PDF or supplement under {PAPERS_DIR}/: {rel.as_posix()}")
    if not p.is_file():
        raise ValueError(f"no such file: {rel.as_posix()}")
    si = len(parts) == 3
    return {"pdf": rel.as_posix(), "kind": "si" if si else "paper", "target": parts[1] if si else None,
            "state": "queued", "step": "", "folder": parts[1] if si else None, "error": None}


def new_status(root, pdfs, budget=DEFAULT_BUDGET, stamp=None):
    """Write a status file for these PDFs and return its path."""
    if not pdfs:
        raise ValueError("no PDF given")
    entries = [entry_for(root, p) for p in pdfs]
    stamp = stamp or datetime.now().strftime("%Y%m%d-%H%M%S")
    path = Path(root) / STATE_DIR / f"ingest-{stamp}.json"
    write_json(path, {"started": datetime.now().isoformat(timespec="seconds"), "pid": None,
                      "budget": budget, "log": f"{STATE_DIR}/ingest-{stamp}.log",
                      "entries": entries, "final": None})
    return path


def mark(path, index, state=None, step=None, folder=None, error=None):
    data = read_json(path)
    entries = data["entries"]
    if not 0 <= index < len(entries):
        raise ValueError(f"no entry {index} (the file has {len(entries)})")
    if state is not None and state not in STATES:
        raise ValueError(f"state must be one of {', '.join(STATES)}")
    e = entries[index]
    for k, v in (("state", state), ("step", step), ("folder", folder), ("error", error)):
        if v is not None:
            e[k] = v
    write_json(path, data)
    return e


# ---- lock ----------------------------------------------------------------------

def pid_alive(pid):
    """True when a process with this PID runs. Never signals it (os.kill would end it on Windows)."""
    if not pid or pid <= 0:
        return False
    if IS_WINDOWS:
        import ctypes
        k32 = ctypes.windll.kernel32
        h = k32.OpenProcess(0x1000, False, int(pid))  # PROCESS_QUERY_LIMITED_INFORMATION
        if not h:
            return False
        code = ctypes.c_ulong()
        ok = k32.GetExitCodeProcess(h, ctypes.byref(code))
        k32.CloseHandle(h)
        return bool(ok) and code.value == 259  # STILL_ACTIVE
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    return True


def take_lock(root, pid=None):
    """Write the lock with our PID; return the PID of a live holder instead when there is one."""
    lock = Path(root) / STATE_DIR / LOCK_NAME
    if lock.is_file():
        try:
            held = int(lock.read_text().strip())
        except ValueError:
            held = 0
        if held != (pid or os.getpid()) and pid_alive(held):
            return held
    lock.parent.mkdir(parents=True, exist_ok=True)
    lock.write_text(str(pid or os.getpid()))
    return None


def release_lock(root):
    lock = Path(root) / STATE_DIR / LOCK_NAME
    try:
        if lock.read_text().strip() == str(os.getpid()):
            lock.unlink()
    except OSError:
        pass


# ---- the agent -------------------------------------------------------------------

class Job:
    """What tasks.run_agent needs of a task: name, body (the prompt) and the permissions."""

    def __init__(self, root, status, index, entry):
        self.name = f"ingest-{Path(status).stem.removeprefix('ingest-')}-{index + 1}"
        self.paper = entry.get("target") or ""
        rel = Path(status).resolve().relative_to(Path(root).resolve()).as_posix()
        what = (f"the supplement {entry['pdf']} of the paper folder {entry['target']}" if entry["kind"] == "si"
                else f"the loose PDF {entry['pdf']}")
        self.body = (f"Ingest {what}, and nothing else, following {SKILL}, section \"Headless (Dashboard)\". "
                     f"The status file is {rel} and your entry is index {index}: report each step with "
                     f"`{INGEST} mark {rel} {index} --state ... --step ...`.")


def agent_command(job, claude="claude", budget=DEFAULT_BUDGET):
    rules = list(tasks_mod.READ_TOOLS) + list(BASH_RULES) + [f"Edit({g})" for g in EDIT_GLOBS]
    rules += [f"WebFetch(domain:{d})" for d in WEB_DOMAINS]
    commands = [r[len("Bash("):-1] for r in rules if r.startswith("Bash(")]
    notes = (f"You run unattended, started by the Dashboard, in the main checkout. Follow AGENTS.md and {SKILL}. "
             "Nobody can answer a question: never ask, decide as the Headless section says. "
             f"Write only files matching: {', '.join(EDIT_GLOBS)}. Do not run git. "
             f"The only shell commands allowed are these patterns, run as written from the repository root: "
             f"{'; '.join(commands)}. Any other shell command is denied.")
    notes = notes.replace('"', "'").replace("%", " ").replace("\r", " ").replace("\n", " ")
    return [claude, "-p", "--restricted", "--permission-mode", "dontAsk",
            "--tools", "Read,Glob,Grep,Edit,Write,Bash,WebFetch",
            "--allowedTools", ",".join(rules),
            "--disallowedTools", "Bash(git *)",
            "--max-budget-usd", f"{budget:g}",
            "--strict-mcp-config", "--no-session-persistence",
            "--append-system-prompt", notes]


def run_agent(job, root, log, claude, budget, timeout):
    """(exit code, output tail) of one agent, its output appended to `log`."""
    exe = shutil.which(claude) or (claude if Path(claude).is_file() else None)
    if not exe:
        return 127, f"{claude} not found on PATH"
    flags = subprocess.CREATE_NEW_PROCESS_GROUP if IS_WINDOWS else 0
    start = Path(log).stat().st_size if Path(log).is_file() else 0
    try:
        with open(log, "ab") as out:
            proc = subprocess.Popen(agent_command(job, exe, budget), stdin=subprocess.PIPE, stdout=out,
                                    stderr=subprocess.STDOUT, cwd=str(root), creationflags=flags,
                                    start_new_session=not IS_WINDOWS)
            try:
                proc.communicate(input=job.body.encode("utf-8"), timeout=timeout)
                rc = proc.returncode
            except subprocess.TimeoutExpired:
                tasks_mod.kill_tree(proc.pid)
                rc = 124
                out.write(f"\ntimed out after {timeout} s\n".encode())
            except BaseException:
                tasks_mod.kill_tree(proc.pid)
                raise
    except OSError as e:
        return 126, f"could not start {claude}: {e}"
    with open(log, "rb") as f:
        f.seek(start)
        return rc, f.read().decode("utf-8", "replace")[-2000:]


def settle(root, entry, rc, tail):
    """The entry's state once its agent ended."""
    if entry["state"] in ("done", "duplicate", "failed"):
        return
    folder = entry.get("folder")
    if rc == 0 and folder and (Path(root) / PAPERS_DIR / folder / "card.md").is_file():
        entry["state"] = "done"
    else:
        entry["state"] = "failed"
        entry["error"] = entry.get("error") or (f"agent exit {rc}" + (f": {tail.strip()[-300:]}" if tail.strip() else ""))


def final_steps(root):
    out, ok = [], True
    for step in FINAL_STEPS:
        if step[0] == "literarthur":
            try:
                cmd = [tasks_mod.literarthur_bin(), "--root", str(root), *step[1:]]
            except RuntimeError as e:  # the command is not installed
                out.append(f"$ {' '.join(step)}\n{e}")
                ok = False
                break
        else:
            cmd = [sys.executable, str(Path(root) / "tools" / "base" / step[0]), *step[1:]]
        r = subprocess.run(cmd, cwd=str(root), capture_output=True, text=True, encoding="utf-8", errors="replace")
        out.append(f"$ {' '.join(step)} (exit {r.returncode})\n{(r.stdout + r.stderr).strip()[-1500:]}")
        if r.returncode != 0:
            ok = False
            break
    return {"ok": ok, "output": "\n".join(out)}


def run(root, status, budget=DEFAULT_BUDGET, claude="claude", timeout=DEFAULT_TIMEOUT):
    root = Path(root)
    held = take_lock(root)
    if held:
        print(f"error: an ingest run is live (process {held})")
        return 1
    try:
        data = read_json(status)
        data["pid"] = os.getpid()
        data["budget"] = budget
        log = root / (data.get("log") or f"{STATE_DIR}/{Path(status).stem}.log")
        data["log"] = log.relative_to(root).as_posix()
        write_json(status, data)
        for i in range(len(data["entries"])):
            entry = read_json(status)["entries"][i]
            if entry["state"] != "queued":
                continue
            mark(status, i, state="processing", step="starting")
            with open(log, "a", encoding="utf-8") as f:
                f.write(f"\n== {datetime.now().isoformat(timespec='seconds')} {entry['pdf']}\n")
            rc, tail = run_agent(Job(root, status, i, entry), root, log, claude, budget, timeout)
            data = read_json(status)
            settle(root, data["entries"][i], rc, tail)
            write_json(status, data)
        data = read_json(status)
        if any(e["state"] == "done" for e in data["entries"]):
            data["final"] = final_steps(root)
        else:
            data["final"] = {"ok": False, "output": "no paper was ingested: index, bib, db and check not run"}
        write_json(status, data)
        return 0
    finally:
        release_lock(root)


# ---- helpers the headless agent calls --------------------------------------------

def store(root, folder, si=False):
    """Skill step 5: move the PDF to the PDF store and copy ocr.json; never overwrite."""
    root = Path(root)
    d = root / PAPERS_DIR / folder
    if not d.is_dir():
        raise ValueError(f"no paper folder {folder}")
    dest_root = settings_mod.pdf_store_or_none(root)
    if not dest_root:
        raise ValueError("no pdf_store in this machine's settings")
    dest = Path(dest_root) / PAPERS_DIR / folder
    pdfs = [p for p in (d / "not_to_use").glob("*.pdf") if p.name.endswith(".si.pdf") == si]
    jsons = [d / "assets" / ("ocr.si.json" if si else "ocr.json")]
    lines = []
    for pdf in pdfs:
        target = dest / "not_to_use" / pdf.name
        if target.exists():
            lines.append(f"conflict: {target} exists; {pdf.relative_to(root).as_posix()} left in place")
            continue
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.move(str(pdf), str(target))
        lines.append(f"moved {pdf.name} to the PDF store")
    for js in jsons:
        if not js.is_file():
            continue
        target = dest / "assets" / js.name
        if target.exists():
            same = target.read_bytes() == js.read_bytes()
            lines.append(f"{js.name}: store copy {'identical' if same else 'differs (conflict)'}")
            continue
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(js, target)
        lines.append(f"copied {js.name} to the PDF store")
    return lines or ["nothing to store"]


def duplicate(root, folder):
    root = Path(root)
    src = root / PAPERS_DIR / folder
    if not src.is_dir():
        raise ValueError(f"no paper folder {folder}")
    dest = root / DUPLICATES_DIR / folder
    if dest.exists():
        raise ValueError(f"{dest.relative_to(root).as_posix()} exists")
    dest.parent.mkdir(parents=True, exist_ok=True)
    shutil.move(str(src), str(dest))
    return dest


def main(argv=None):
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="backslashreplace")
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--root", type=Path, default=REPO_ROOT)
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("new")
    p.add_argument("pdfs", nargs="+")
    p.add_argument("--budget", type=float, default=DEFAULT_BUDGET)
    p = sub.add_parser("run")
    p.add_argument("status", type=Path)
    p.add_argument("--budget", type=float, default=DEFAULT_BUDGET)
    p.add_argument("--claude", default="claude")
    p.add_argument("--timeout", type=int, default=DEFAULT_TIMEOUT)
    p = sub.add_parser("mark")
    p.add_argument("status", type=Path)
    p.add_argument("index", type=int)
    p.add_argument("--state", choices=STATES)
    p.add_argument("--step")
    p.add_argument("--folder")
    p.add_argument("--error")
    p = sub.add_parser("store")
    p.add_argument("folder")
    p.add_argument("--si", action="store_true")
    p = sub.add_parser("duplicate")
    p.add_argument("folder")
    a = ap.parse_args(argv)
    root = a.root.resolve()
    resolve = lambda s: s if s.is_absolute() else root / s  # noqa: E731
    try:
        if a.cmd == "new":
            print(new_status(root, a.pdfs, a.budget).relative_to(root).as_posix())
        elif a.cmd == "run":
            if a.budget <= 0:
                raise ValueError("--budget must be > 0")
            return run(root, resolve(a.status), a.budget, a.claude, a.timeout)
        elif a.cmd == "mark":
            print(json.dumps(mark(resolve(a.status), a.index, a.state, a.step, a.folder, a.error), ensure_ascii=False))
        elif a.cmd == "store":
            print("\n".join(store(root, a.folder, a.si)))
        elif a.cmd == "duplicate":
            print(f"moved to {duplicate(root, a.folder).relative_to(root).as_posix()}")
    except (ValueError, OSError, KeyError, json.JSONDecodeError) as e:
        print(f"error: {e}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
