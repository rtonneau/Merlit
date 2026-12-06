import importlib.util
import re
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

TESTS = Path(__file__).resolve().parent
FIXTURE = TESTS / "fixture"
spec = importlib.util.spec_from_file_location("tasks", TESTS.parent / "tools" / "base" / "tasks.py")
tasks = importlib.util.module_from_spec(spec)
spec.loader.exec_module(tasks)
real_check_errors = tasks.check_errors  # `literarthur check --json`; the tests stub it (no_ocr_json_error)

PAPER = "2099_Testauthor_synthetic_paper"
DATE = "2026-03-04"


def task_text(ocr_pages=0, status="queued", body="Write a note.", done="python -c pass"):
    return (f"---\nstatus: {status}\npaper: {PAPER}\nallowed: [notes/*.md, papers/{PAPER}/card.md]\n"
            f"done: [{done}]\nocr_pages: {ocr_pages}\n---\n{body}\n")


def g(root, *args):
    return subprocess.run(["git", "-C", str(root), *args], capture_output=True, text=True, check=True).stdout.strip()


@pytest.fixture
def repo(tmp_path):
    """A throwaway git repo holding the fixture base and two queued tasks (a, b)."""
    root = tmp_path / "base"
    shutil.copytree(FIXTURE, root)
    # these tests are about tasks, not the supplement: the fixture paper without its SI and SI correction
    (root / "papers" / PAPER / f"{PAPER}.si.lite.md").unlink()
    (root / "papers" / PAPER / "assets" / "ocr.si.json").unlink()
    corrections = root / "papers" / PAPER / "corrections.yaml"
    corrections.write_bytes(corrections.read_bytes().split(b"\n\n- wrong")[0] + b"\n")
    (root / "tasks" / "example_task.md").unlink()
    (root / "tasks" / "a.md").write_text(task_text(), encoding="utf-8", newline="\n")
    (root / "tasks" / "b.md").write_text(task_text(), encoding="utf-8", newline="\n")
    (root / ".gitignore").write_text(".scratch/\n", encoding="utf-8", newline="\n")
    (root / ".gitattributes").write_text("* text=auto eol=lf\n", encoding="utf-8", newline="\n")
    g(root, "init", "-q", "-b", "main")
    for k, v in (("user.name", "t"), ("user.email", "t@example.com"), ("core.autocrlf", "false")):
        g(root, "config", k, v)
    g(root, "add", "-A")
    g(root, "commit", "-q", "-m", "init")
    return root


def worktree(root, date=DATE):
    return root / ".scratch" / "worktrees" / f"batch-{date}"


def base_errors(root):
    """`literarthur check` errors, minus the fixture's synthetic ocr.json, which is only exempt under tests/fixture/."""
    return [e for e in real_check_errors(root) if "ocr.json tracked" not in e]


def issue_errors(root):
    """The errors `literarthur check` finds in issues/*.md."""
    return [e for e in real_check_errors(root) if e.kind == "issue"]


def status_of(path):
    return tasks.parse_frontmatter(Path(path).read_text(encoding="utf-8"))["status"]


@pytest.fixture(autouse=True)
def no_ocr_json_error(monkeypatch):
    """The guardrail's check sees the fixture's synthetic ocr.json as tracked; ignore only that."""
    monkeypatch.setattr(tasks, "check_errors", base_errors)


@pytest.fixture
def agent(monkeypatch):
    """Stub the agent call: records (task name, cwd), writes notes/<name>.md, returns success."""
    calls = []

    def fake(task, cwd, *a, **k):
        calls.append((task.name, Path(cwd), task.body))
        (Path(cwd) / "notes").mkdir(exist_ok=True)
        (Path(cwd) / "notes" / f"{task.name}.md").write_text(f"note by {task.name}\n", encoding="utf-8", newline="\n")
        return 0, "ok"

    monkeypatch.setattr(tasks, "run_agent", fake)
    return calls


def test_list_prints_status_paper_and_ocr_pages(repo, capsys):
    (repo / "tasks" / "c.md").write_text(task_text(7, "done"), encoding="utf-8", newline="\n")
    assert tasks.main(["tasks.py", "--root", str(repo), "list"]) == 0
    lines = capsys.readouterr().out.splitlines()
    assert lines[0].split() == ["task", "status", "ocr_pages", "paper"]
    assert lines[1].split() == ["a", "queued", "0", PAPER]
    assert lines[3].split() == ["c", "done", "7", PAPER]


def test_run_one_commit_per_task_with_trailer_and_regenerated_files(repo, agent, monkeypatch):
    def fake(task, cwd, *a, **k):
        agent.append((task.name, Path(cwd), task.body))
        card = Path(cwd) / "papers" / PAPER / "card.md"
        text = card.read_text(encoding="utf-8")
        card.write_text(text.replace("title:", "title: Edited by " + task.name + " ", 1), encoding="utf-8", newline="\n")
        return 0, "ok"

    monkeypatch.setattr(tasks, "run_agent", fake)
    before = g(repo, "rev-parse", "HEAD")
    assert tasks.run(repo, ocr_cap=0, date=DATE) == 0
    wt = worktree(repo)
    assert [c[0] for c in agent] == ["a", "b"] and all(c[1] == wt for c in agent)
    assert agent[0][2] == "Write a note."
    log = g(repo, "log", "--format=%s%n%b%x00", f"main..batch/{DATE}").split("\x00")
    subjects = [e.strip().splitlines()[0] for e in log if e.strip()]
    assert subjects == [f"report: batch {DATE}", "task: b (done)", "task: a (done)"]
    assert "Task: tasks/a.md" in log[2] and "Task: tasks/b.md" in log[1]
    for name in ("a", "b"):  # status written and committed; INDEX and bib in the same commit
        assert status_of(wt / "tasks" / f"{name}.md") == "done"
    files = g(repo, "show", "--name-only", "--format=", f"batch/{DATE}~1").splitlines()
    assert {"tasks/b.md", "INDEX.md", "library.bib", f"papers/{PAPER}/card.md"} <= set(files)
    assert "Edited by b" in (wt / "INDEX.md").read_text(encoding="utf-8")
    assert base_errors(wt) == []  # every commit leaves a base the pre-commit hook accepts
    # the user's checkout is untouched
    assert g(repo, "rev-parse", "HEAD") == before and g(repo, "status", "--porcelain") == ""
    assert status_of(repo / "tasks" / "a.md") == "queued"


def test_running_is_written_before_the_agent_call(repo, monkeypatch):
    seen = []

    def fake(task, cwd, *a, **k):
        seen.append(status_of(task.path))
        return 0, ""

    monkeypatch.setattr(tasks, "run_agent", fake)
    tasks.run(repo, date=DATE)
    assert seen == ["running", "running"]


def test_ocr_cap_skips_tasks_that_would_pass_it(repo, agent):
    for name, pages in (("a", 5), ("b", 10), ("c", 3)):
        (repo / "tasks" / f"{name}.md").write_text(task_text(pages), encoding="utf-8", newline="\n")
    g(repo, "add", "-A")
    g(repo, "commit", "-q", "-m", "ocr tasks")
    assert tasks.run(repo, ocr_cap=8, date=DATE) == 0
    wt = worktree(repo)
    assert [c[0] for c in agent] == ["a", "c"]  # b (5 + 10 > 8) is skipped, c (5 + 3 <= 8) still fits
    assert [status_of(wt / "tasks" / f"{n}.md") for n in "abc"] == ["done", "queued", "done"]
    report = (wt / "tasks" / "reports" / f"{DATE}.md").read_text(encoding="utf-8")
    assert "OCR pages: 8 spent, cap 8" in report
    assert "| b | " in report and "skipped: 5 + 10 OCR pages would pass the cap of 8" in report


def test_default_cap_is_zero(repo, agent):
    (repo / "tasks" / "a.md").write_text(task_text(1), encoding="utf-8", newline="\n")
    g(repo, "commit", "-qam", "a needs ocr")
    tasks.run(repo, date=DATE)
    assert [c[0] for c in agent] == ["b"]


def test_report_lists_status_ocr_pages_and_commit(repo, agent):
    (repo / "tasks" / "b.md").write_text(task_text(4), encoding="utf-8", newline="\n")
    g(repo, "commit", "-qam", "b needs ocr")
    tasks.run(repo, ocr_cap=3, date=DATE)
    wt = worktree(repo)
    report = (wt / "tasks" / "reports" / f"{DATE}.md").read_text(encoding="utf-8")
    sha = g(repo, "log", "--format=%h", "--grep=^task: a", f"batch/{DATE}")
    assert report.startswith(f"# Batch {DATE}\n")
    assert f"| a | {PAPER} | done | 0 | {sha} |" in report
    assert f"| b | {PAPER} | queued | 4 | - | skipped:" in report
    assert "\r" not in report
    assert g(repo, "log", "-1", "--format=%s", f"batch/{DATE}") == f"report: batch {DATE}"


def test_failed_agent_leaves_no_edits_and_marks_failed(repo, monkeypatch):
    def fake(task, cwd, *a, **k):
        (Path(cwd) / "notes").mkdir(exist_ok=True)
        (Path(cwd) / "notes" / f"{task.name}.md").write_text("partial\n", encoding="utf-8", newline="\n")
        return (1, "boom\nit broke") if task.name == "a" else (0, "")

    monkeypatch.setattr(tasks, "run_agent", fake)
    assert tasks.run(repo, date=DATE) == 0
    wt = worktree(repo)
    assert status_of(wt / "tasks" / "a.md") == "failed" and status_of(wt / "tasks" / "b.md") == "done"
    assert not (wt / "notes" / "a.md").exists() and (wt / "notes" / "b.md").exists()
    assert "Task: tasks/a.md" in g(repo, "log", "--format=%B", "--grep=^task: a", f"batch/{DATE}")
    report = (wt / "tasks" / "reports" / f"{DATE}.md").read_text(encoding="utf-8")
    assert "| failed |" in report and "agent exited 1: it broke" in report
    assert base_errors(wt) == []


def test_commit_failure_discards_the_task(repo, agent, monkeypatch):
    real = tasks.commit_all

    def flaky(wt, message, **kw):
        if message.startswith("task: a (done)"):
            raise RuntimeError("hook said no")
        return real(wt, message, **kw)

    monkeypatch.setattr(tasks, "commit_all", flaky)
    tasks.run(repo, date=DATE)
    wt = worktree(repo)
    assert status_of(wt / "tasks" / "a.md") == "failed" and not (wt / "notes" / "a.md").exists()
    assert status_of(wt / "tasks" / "b.md") == "done"


def test_non_queued_tasks_are_left_alone(repo, agent):
    (repo / "tasks" / "a.md").write_text(task_text(0, "accepted"), encoding="utf-8", newline="\n")
    g(repo, "commit", "-qam", "a accepted")
    tasks.run(repo, date=DATE)
    assert [c[0] for c in agent] == ["b"]


def test_invalid_queued_task_is_skipped(repo, agent):
    (repo / "tasks" / "a.md").write_text(task_text().replace("allowed: [", "x: ["), encoding="utf-8", newline="\n")
    g(repo, "commit", "-qam", "a is broken")
    tasks.run(repo, date=DATE)
    assert [c[0] for c in agent] == ["b"]
    report = (worktree(repo) / "tasks" / "reports" / f"{DATE}.md").read_text(encoding="utf-8")
    assert "skipped: invalid task file" in report


def test_no_queued_tasks_makes_no_batch(repo, agent, capsys):
    for n in "ab":
        (repo / "tasks" / f"{n}.md").write_text(task_text(0, "done"), encoding="utf-8", newline="\n")
    g(repo, "commit", "-qam", "all done")
    assert tasks.run(repo, date=DATE) == 0
    assert "no queued tasks" in capsys.readouterr().out
    assert not worktree(repo).exists() and g(repo, "branch", "--list", f"batch/{DATE}") == ""


def test_existing_batch_branch_is_refused(repo, agent):
    assert tasks.run(repo, date=DATE) == 0
    agent.clear()
    assert tasks.run(repo, date=DATE) == 1 and agent == []


def test_worktree_must_be_gitignored(repo, agent):
    (repo / ".gitignore").write_text("", encoding="utf-8", newline="\n")
    assert tasks.run(repo, date=DATE) == 1 and agent == []
    assert g(repo, "branch", "--list", f"batch/{DATE}") == ""


@pytest.mark.parametrize("date,cap", [("tomorrow", 0), ("2026-1-1", 0), (DATE, -1)])
def test_bad_arguments(repo, agent, date, cap):
    assert tasks.run(repo, ocr_cap=cap, date=date) == 2 and agent == []


def test_set_status_changes_only_the_status_line(tmp_path):
    f = tmp_path / "t.md"
    text = task_text(2, body="status: not me\nbody")
    f.write_text(text, encoding="utf-8", newline="\n")
    tasks.set_status(f, "running")
    assert f.read_bytes().decode("utf-8") == text.replace("status: queued", "status: running", 1)


def allowed_rules(cmd):
    return cmd[cmd.index("--allowedTools") + 1].split(",")


def bash_patterns(task):
    return [r[len("Bash("):-1] for r in allowed_rules(tasks.agent_command(task)) if r.startswith("Bash(")]


def matches(command, patterns):
    import fnmatch
    return any(fnmatch.fnmatchcase(command, pat) for pat in patterns)


def test_agent_command_scopes_tools_and_web(repo):
    task = tasks.load_tasks(repo)[0]
    cmd = tasks.agent_command(task)
    assert cmd[:2] == ["claude", "-p"] and cmd[cmd.index("--permission-mode") + 1] == "dontAsk"
    assert cmd[cmd.index("--tools") + 1] == "Read,Glob,Grep,Edit,Write,Bash"  # no web tool: no web key
    rules = allowed_rules(cmd)
    assert "Edit(notes/*.md)" in rules and f"Edit(papers/{PAPER}/card.md)" in rules and "Edit(issues/*.md)" in rules
    assert not any(r.startswith("Write(") for r in rules)  # claude ignores Write(path) rules; Edit covers writes
    assert not any(r.startswith("WebFetch") for r in rules)
    assert all("\n" not in c and '"' not in c for c in cmd)
    web = tasks.load_tasks(FIXTURE)[0]  # example_task.md lists web: [doi.org]
    cmd = tasks.agent_command(web)
    assert cmd[cmd.index("--tools") + 1].endswith(",WebFetch")
    assert "WebFetch(domain:doi.org)" in allowed_rules(cmd)


def test_agent_command_isolation_flags(repo):
    task = tasks.load_tasks(repo)[0]
    cmd = tasks.agent_command(task, budget=1.5)
    assert "--restricted" in cmd  # ignores settings files, confines file tools to the worktree
    assert cmd[cmd.index("--disallowedTools") + 1] == "Bash(git *)"
    assert cmd[cmd.index("--max-budget-usd") + 1] == "1.5"
    assert "--strict-mcp-config" in cmd and "--no-session-persistence" in cmd
    default = tasks.agent_command(task)
    assert default[default.index("--max-budget-usd") + 1] == "2"


@pytest.mark.parametrize("command", [
    "literarthur flatten",
    "literarthur flatten --reverse m.json",
    "python tools/base/install-hooks.py --force",
    "python tools/base/tasks.py run --ocr-cap 5",
    "literarthur build lite --all",
    "literarthur build lite --force 2099_Testauthor_synthetic_paper",
    "literarthur --root /elsewhere build lite 2099_Testauthor_synthetic_paper",
    "literarthur --root /elsewhere build index",
    "literarthur build index --root /elsewhere",
    "python tools/base/../ocr/mistral-ocr.py x.pdf",
    "python tools/ocr/mistral-ocr.py x.pdf",  # not for a task without OCR pages
])
def test_bash_rules_exclude_dangerous_scripts(repo, command):
    task = tasks.load_tasks(repo)[0]
    assert task.ocr_pages == 0
    assert not matches(command, bash_patterns(task))


def test_bash_rules_include_the_checks_and_ocr_only_for_ocr_tasks(repo):
    task = tasks.load_tasks(repo)[0]
    for command in ("literarthur check", f"literarthur check --paper {PAPER}", "literarthur build index",
                    "literarthur build bib", "literarthur page Chappuis_2024 3 --png"):
        assert matches(command, bash_patterns(task)), command
    (repo / "tasks" / "a.md").write_text(task_text(9), encoding="utf-8", newline="\n")
    ocr = tasks.load_tasks(repo)[0]
    assert matches("python tools/ocr/mistral-ocr.py x.pdf", bash_patterns(ocr))
    assert not matches("python tools/ocr/mistral-ocr.py x.pdf", bash_patterns(task))


class FakeProc:
    def __init__(self, cmd, kw, behaviour):
        self.cmd, self.kw, self.pid, self.returncode, self.behaviour = cmd, kw, 4242, None, behaviour
        self.stdin_data = None

    def communicate(self, input=None, timeout=None):
        self.stdin_data = input
        if self.behaviour == "timeout":
            raise subprocess.TimeoutExpired(self.cmd, timeout)
        self.kw["stdout"].write(b"agent said hi\n")
        self.returncode = 3
        return None, None

    def wait(self, timeout=None):
        self.returncode = -9


@pytest.fixture
def popen(monkeypatch):
    made = []

    def make(behaviour):
        def fake_popen(cmd, **kw):
            made.append(FakeProc(cmd, kw, behaviour))
            return made[-1]
        monkeypatch.setattr(tasks.shutil, "which", lambda name: "/bin/claude")
        monkeypatch.setattr(tasks.subprocess, "Popen", fake_popen)
        return made
    return make


def test_run_agent_passes_body_on_stdin_and_logs_to_a_file(repo, popen, tmp_path):
    made = popen("ok")
    log = tmp_path / "logs" / "a.log"
    task = tasks.load_tasks(repo)[0]
    assert tasks.run_agent(task, tmp_path, log=log, budget=3) == (3, "agent said hi\n")
    p = made[0]
    assert p.stdin_data == b"Write a note." and p.kw["cwd"] == str(tmp_path) and p.cmd[0] == "/bin/claude"
    assert p.kw["stdin"] == subprocess.PIPE and p.kw["stderr"] == subprocess.STDOUT
    assert p.kw["stdout"] is not subprocess.PIPE and log.read_text(encoding="utf-8") == "agent said hi\n"
    assert p.cmd[p.cmd.index("--max-budget-usd") + 1] == "3"


def test_run_agent_timeout_kills_the_process_tree(repo, popen, monkeypatch, tmp_path):
    popen("timeout")
    killed = []
    monkeypatch.setattr(tasks, "kill_tree", killed.append)
    log = tmp_path / "a.log"
    rc, out = tasks.run_agent(tasks.load_tasks(repo)[0], tmp_path, timeout=5, log=log)
    assert rc == 124 and killed == [4242] and "timed out after 5 s" in out
    assert "timed out after 5 s" in log.read_text(encoding="utf-8")


@pytest.mark.parametrize("error", [KeyboardInterrupt, RuntimeError])
def test_run_agent_kills_the_tree_when_waiting_is_interrupted(repo, popen, monkeypatch, tmp_path, error):
    made = popen("ok")
    killed = []
    monkeypatch.setattr(tasks, "kill_tree", killed.append)

    def interrupted(self, input=None, timeout=None):
        raise error("stop")

    monkeypatch.setattr(FakeProc, "communicate", interrupted)
    with pytest.raises(error):
        tasks.run_agent(tasks.load_tasks(repo)[0], tmp_path, log=tmp_path / "a.log")
    assert killed == [made[0].pid]


def test_run_agent_new_process_group_on_windows(repo, popen, monkeypatch, tmp_path):
    monkeypatch.setattr(tasks, "IS_WINDOWS", True)
    monkeypatch.setattr(tasks.subprocess, "CREATE_NEW_PROCESS_GROUP", 512, raising=False)
    made = popen("ok")
    tasks.run_agent(tasks.load_tasks(repo)[0], tmp_path, log=tmp_path / "a.log")
    assert made[0].kw["creationflags"] == 512 and made[0].kw["start_new_session"] is False


def test_kill_tree_uses_taskkill_on_windows(monkeypatch):
    calls = []
    monkeypatch.setattr(tasks, "IS_WINDOWS", True)
    monkeypatch.setattr(tasks.subprocess, "run", lambda cmd, **kw: calls.append(cmd))
    tasks.kill_tree(77)
    assert calls == [["taskkill", "/T", "/F", "/PID", "77"]]


def test_run_agent_without_claude_reports_instead_of_raising(repo, monkeypatch, tmp_path):
    monkeypatch.setattr(tasks.shutil, "which", lambda name: None)
    rc, out = tasks.run_agent(tasks.load_tasks(repo)[0], tmp_path)
    assert rc == 127 and "not found" in out


def test_run_agent_start_failure_reports_instead_of_raising(repo, monkeypatch, tmp_path):
    def boom(cmd, **kw):
        raise OSError("nope")

    monkeypatch.setattr(tasks.shutil, "which", lambda name: "/bin/claude")
    monkeypatch.setattr(tasks.subprocess, "Popen", boom)
    rc, out = tasks.run_agent(tasks.load_tasks(repo)[0], tmp_path, log=tmp_path / "a.log")
    assert rc == 126 and "nope" in out


def test_queued_check_reads_committed_head(repo, agent, capsys):
    for n in "ab":
        text = (repo / "tasks" / f"{n}.md").read_text(encoding="utf-8")
        (repo / "tasks" / f"{n}.md").write_text(text.replace("status: queued", "status: done"), encoding="utf-8", newline="\n")
    g(repo, "commit", "-qam", "all done")
    for n in "ab":  # queued only in the working tree, never committed: no batch
        (repo / "tasks" / f"{n}.md").write_text(task_text(), encoding="utf-8", newline="\n")
    assert tasks.run(repo, date=DATE) == 0
    assert "no queued tasks" in capsys.readouterr().out and agent == []
    assert g(repo, "branch", "--list", f"batch/{DATE}") == ""


def test_queued_at_head_runs_even_if_working_tree_says_done(repo, agent):
    for n in "ab":  # uncommitted edit
        (repo / "tasks" / f"{n}.md").write_text(task_text(0, "done"), encoding="utf-8", newline="\n")
    assert tasks.run(repo, date=DATE) == 0
    assert [c[0] for c in agent] == ["a", "b"]


def test_budget_is_passed_to_the_agent(repo, monkeypatch):
    seen = []

    def fake(task, cwd, timeout=None, log=None, budget=None):
        seen.append(budget)
        return 0, ""

    monkeypatch.setattr(tasks, "run_agent", fake)
    tasks.run(repo, date=DATE, budget=0.5)
    assert seen == [0.5, 0.5]
    assert tasks.main(["tasks.py", "--root", str(repo), "run", "--date", "2026-03-05", "--max-budget-usd", "7"]) == 0
    assert seen[-1] == 7.0
    assert tasks.run(repo, date="2026-03-06", budget=0) == 2


# ---- guardrail ------------------------------------------------------------------

LITE = f"papers/{PAPER}/{PAPER}.lite.md"


def write(root, rel, text="x\n"):
    f = Path(root) / rel
    f.parent.mkdir(parents=True, exist_ok=True)
    f.write_text(text, encoding="utf-8", newline="\n")


def agent_doing(monkeypatch, per_task):
    """Stub the agent: every task writes notes/<name>.md, then `per_task[name](cwd)` does the rest."""
    def fake(task, cwd, *a, **k):
        write(cwd, f"notes/{task.name}.md", f"note by {task.name}\n")
        if task.name in per_task:
            per_task[task.name](Path(cwd))
        return 0, "ok"

    monkeypatch.setattr(tasks, "run_agent", fake)


def new_issues(wt):
    """Issue files of the worktree that the fixture does not have."""
    return sorted(f for f in (wt / "issues").glob("*.md") if f.name not in ("README.md", "example_issue.md"))


def commit_subjects(repo):
    return g(repo, "log", "--format=%s", f"main..batch/{DATE}").splitlines()


def report_of(wt):
    return (wt / "tasks" / "reports" / f"{DATE}.md").read_text(encoding="utf-8")


def assert_rejected(repo, name, note_part):
    """Task `name` is failed with its work reset, an issue filed, and the batch left valid."""
    wt = worktree(repo)
    assert status_of(wt / "tasks" / f"{name}.md") == "failed"
    assert not (wt / "notes" / f"{name}.md").exists()
    assert f"task: {name} (done)" not in commit_subjects(repo) and f"task: {name} (failed)" in commit_subjects(repo)
    issues = new_issues(wt)
    assert len(issues) == 1
    fm = tasks.parse_frontmatter(issues[0].read_text(encoding="utf-8"))
    assert fm["status"] == "open" and fm["paper"] == PAPER and fm["task"] == name
    assert note_part in issues[0].read_text(encoding="utf-8")
    assert note_part in report_of(wt)
    assert base_errors(wt) == []
    return wt


@pytest.mark.parametrize("stray", [
    lambda wt: write(wt, "tools/evil.py", "print(1)\n"),                  # new file outside allowed
    lambda wt: write(wt, "notes/sub/deep.md"),                            # `*` does not cross folders
    lambda wt: (wt / LITE).unlink(),                                      # a deletion counts
    lambda wt: write(wt, LITE, "changed\n"),                              # editing a paper's text
    lambda wt: write(wt, f"papers/{PAPER}/assets/img.txt"),               # only card.md of the paper is allowed
])
def test_stray_path_resets_the_commit_and_files_an_issue(repo, monkeypatch, stray):
    agent_doing(monkeypatch, {"a": stray})
    assert tasks.run(repo, date=DATE) == 0
    wt = assert_rejected(repo, "a", "paths outside allowed")
    assert status_of(wt / "tasks" / "b.md") == "done" and (wt / "notes" / "b.md").exists()
    assert (wt / LITE).read_text(encoding="utf-8") == (FIXTURE / LITE).read_text(encoding="utf-8")
    assert not (wt / "tools").exists() and not (wt / "notes" / "sub").exists()
    assert commit_subjects(repo) == [f"report: batch {DATE}", "task: b (done)", "task: a (failed)"]


def test_files_the_launcher_and_the_agent_may_write_are_not_strays(repo, monkeypatch):
    def card_and_issue(wt):
        card = wt / "papers" / PAPER / "card.md"
        card.write_text(card.read_text(encoding="utf-8").replace("title:", "title: New ", 1), encoding="utf-8", newline="\n")
        tasks.file_issue(wt, PAPER, "a", "A doubt", "Body.", today=DATE)

    agent_doing(monkeypatch, {"a": card_and_issue})
    tasks.run(repo, date=DATE)
    wt = worktree(repo)
    assert status_of(wt / "tasks" / "a.md") == "done" and len(new_issues(wt)) == 1
    changed = g(repo, "log", "-1", "--name-only", "--format=", "--grep=^task: a", f"batch/{DATE}").splitlines()
    assert {"tasks/a.md", "INDEX.md", "library.bib", "notes/a.md"} <= set(changed)


def test_failing_done_command_resets_the_commit_and_files_an_issue(repo, monkeypatch):
    (repo / "tasks" / "a.md").write_text(task_text(done="python -c pass, python -c 1/0"), encoding="utf-8", newline="\n")
    g(repo, "commit", "-qam", "a has a failing done command")
    agent_doing(monkeypatch, {})
    tasks.run(repo, date=DATE)
    wt = assert_rejected(repo, "a", "done command failed (exit 1): python -c 1/0")
    assert status_of(wt / "tasks" / "b.md") == "done"


def test_done_commands_run_in_the_worktree_after_the_commit(repo, monkeypatch):
    write(repo, "probe.py", "import pathlib, subprocess, sys\n"
                            "p = pathlib.Path('notes', 'a.md')\n"
                            "tree = subprocess.run(['git', 'status', '--porcelain'], capture_output=True, text=True).stdout\n"
                            "sys.exit(0 if p.exists() and not tree.strip() else 1)\n")
    (repo / "tasks" / "b.md").unlink()
    (repo / "tasks" / "a.md").write_text(task_text(done="python probe.py"), encoding="utf-8", newline="\n")
    g(repo, "add", "-A")
    g(repo, "commit", "-qm", "probe")
    agent_doing(monkeypatch, {})
    tasks.run(repo, date=DATE)
    assert status_of(worktree(repo) / "tasks" / "a.md") == "done"  # probe saw notes/a.md already committed


def test_failing_check_resets_the_commit_and_files_an_issue(repo, monkeypatch):
    def broken_issue(wt):  # an allowed path that the check rejects: an issue with no body
        write(wt, "issues/2026-03-04_broken.md", f"---\nstatus: open\npaper: {PAPER}\n---\n")

    agent_doing(monkeypatch, {"a": broken_issue})
    tasks.run(repo, date=DATE)
    wt = worktree(repo)
    assert status_of(wt / "tasks" / "a.md") == "failed" and not (wt / "notes" / "a.md").exists()
    assert not (wt / "issues" / "2026-03-04_broken.md").exists()  # reset with the commit
    issues = new_issues(wt)
    assert len(issues) == 1 and "literarthur check failed" in issues[0].read_text(encoding="utf-8")
    assert "literarthur check failed" in report_of(wt) and "empty body" in report_of(wt)
    assert base_errors(wt) == []
    assert status_of(wt / "tasks" / "b.md") == "done"


def test_check_runs_after_the_done_commands(repo, monkeypatch):
    order = []
    monkeypatch.setattr(tasks, "check_errors", lambda wt: order.append("check") or [])
    real = tasks.run_shell
    monkeypatch.setattr(tasks, "run_shell", lambda cmd, cwd, timeout=1: order.append(cmd) or real(cmd, cwd, timeout))
    (repo / "tasks" / "b.md").unlink()
    g(repo, "commit", "-qam", "only a")
    agent_doing(monkeypatch, {})
    tasks.run(repo, date=DATE)
    assert order == ["check", "python -c pass", "check"]  # the baseline, the `done` command, the delta


def test_agent_that_only_files_an_issue_is_recorded_as_stopped(repo, monkeypatch):
    def fake(task, cwd, *a, **k):
        if task.name == "a":
            tasks.file_issue(cwd, PAPER, "a", "Cannot tell which value is right", "Two tables disagree.", today=DATE)
        else:
            write(cwd, "notes/b.md")
        return 0, "ok"

    monkeypatch.setattr(tasks, "run_agent", fake)
    assert tasks.run(repo, date=DATE) == 0
    wt = worktree(repo)
    assert status_of(wt / "tasks" / "a.md") == "failed" and status_of(wt / "tasks" / "b.md") == "done"
    issues = new_issues(wt)
    assert [i.name for i in issues] == ["2026-03-04_cannot-tell-which-value-is-right.md"]  # kept, and no second one filed
    assert "stopped by agent: issues/2026-03-04_cannot-tell-which-value-is-right.md" in report_of(wt)
    assert "task: a (failed)" in commit_subjects(repo) and "task: a (done)" not in commit_subjects(repo)
    assert base_errors(wt) == []


def test_an_issue_next_to_real_work_does_not_stop_the_task(repo, monkeypatch):
    agent_doing(monkeypatch, {"a": lambda wt: tasks.file_issue(wt, PAPER, "a", "Side remark", "Noted.", today=DATE)})
    tasks.run(repo, date=DATE)
    assert status_of(worktree(repo) / "tasks" / "a.md") == "done"


def test_a_task_that_changes_nothing_is_not_stopped_by_agent(repo, monkeypatch):
    monkeypatch.setattr(tasks, "run_agent", lambda task, cwd, *a, **k: (0, "ok"))
    tasks.run(repo, date=DATE)
    assert status_of(worktree(repo) / "tasks" / "a.md") == "done" and new_issues(worktree(repo)) == []


def test_agent_cannot_rewrite_its_own_task_file(repo, monkeypatch):
    original = (repo / "tasks" / "a.md").read_text(encoding="utf-8")

    def widen(wt):
        f = wt / "tasks" / "a.md"
        f.write_text(f.read_text(encoding="utf-8").replace("notes/*.md", "**").replace("Write a note.", "Rewritten."),
                     encoding="utf-8", newline="\n")
        write(wt, "tools/evil.py")

    agent_doing(monkeypatch, {"a": widen})
    tasks.run(repo, date=DATE)
    wt = worktree(repo)
    assert status_of(wt / "tasks" / "a.md") == "failed" and not (wt / "tools").exists()  # strays judged by the original globs
    assert (wt / "tasks" / "a.md").read_text(encoding="utf-8") == original.replace("status: queued", "status: failed")


def test_guardrail_exception_is_a_failed_task_not_a_crash(repo, monkeypatch):
    def boom(wt):
        raise RuntimeError("check exploded")

    agent_doing(monkeypatch, {})
    monkeypatch.setattr(tasks, "check_errors", boom)
    assert tasks.run(repo, date=DATE) == 0
    wt = worktree(repo)
    assert status_of(wt / "tasks" / "a.md") == "failed" and not (wt / "notes" / "a.md").exists()
    assert "RuntimeError: check exploded" in report_of(wt)
    issues = new_issues(wt)  # the exception files an issue, like any other guardrail rejection
    assert len(issues) == 2 and all("RuntimeError: check exploded" in i.read_text(encoding="utf-8") for i in issues)


def test_done_command_that_hangs_is_killed(repo, monkeypatch):
    killed = []
    real = tasks.kill_tree
    monkeypatch.setattr(tasks, "kill_tree", lambda pid: killed.append(pid) or real(pid))
    rc, out = tasks.run_shell("python -c \"import time; time.sleep(60)\"", repo, timeout=1)
    assert rc == 124 and "timed out after 1 s" in out and len(killed) == 1


@pytest.mark.parametrize("pattern,path,expected", [
    ("notes/*.md", "notes/a.md", True),
    ("notes/*.md", "notes/sub/a.md", False),
    ("notes/*.md", "x/notes/a.md", False),
    ("notes/**", "notes/sub/a.md", True),
    ("notes/**/*.md", "notes/a.md", True),
    ("notes/**/*.md", "notes/a/b/c.md", True),
    ("papers/X/card.md", "papers/X/card.md", True),
    ("papers/X/card.md", "papers/X/card.md.bak", False),
    ("papers/*/card.md", "papers/X/Y/card.md", False),
    ("./notes/*.md", "notes/a.md", True),
    ("a?.md", "ab.md", True),
    ("a?.md", "a/.md", False),
    ("notes/a+b.md", "notes/aab.md", False),
])
def test_glob_match(pattern, path, expected):
    assert tasks.glob_match(pattern, path) is expected


def test_report_names_the_declared_ocr_pages(repo, agent):
    (repo / "tasks" / "b.md").write_text(task_text(4), encoding="utf-8", newline="\n")
    g(repo, "commit", "-qam", "b needs ocr")
    tasks.run(repo, ocr_cap=4, date=DATE)
    report = (worktree(repo) / "tasks" / "reports" / f"{DATE}.md").read_text(encoding="utf-8")
    assert "OCR pages (declared)" in report and "declared `ocr_pages`, not measured" in report
    assert f"| b | {PAPER} | done | 4 |" in report


# ---- guardrail, correction pass 1 -------------------------------------------------

def install_hook(repo, script):
    """A pre-commit hook in the repo's shared hooks folder (worktrees use it too)."""
    hook = repo / ".git" / "hooks" / "pre-commit"
    hook.write_text("#!/bin/sh\n" + script, encoding="utf-8", newline="\n")
    hook.chmod(0o755)


def test_rejecting_pre_commit_hook_does_not_pre_empt_the_guardrail(repo, monkeypatch):
    install_hook(repo, "if git diff --cached --name-only | grep -q broken; then echo rejected >&2; exit 1; fi\n")

    def broken_issue(wt):  # the check rejects it, and so does this hook
        write(wt, "issues/2026-03-04_broken.md", f"---\nstatus: open\npaper: {PAPER}\n---\n")

    agent_doing(monkeypatch, {"a": broken_issue})
    assert tasks.run(repo, date=DATE) == 0
    wt = assert_rejected(repo, "a", "literarthur check failed")  # reset, marked, issue filed: not a bare commit error
    assert "git commit" not in report_of(wt) and status_of(wt / "tasks" / "b.md") == "done"


def test_hook_still_runs_on_the_failed_commit(repo, monkeypatch):
    install_hook(repo, "git diff --cached --name-only | grep -q 'tasks/a.md' && exit 1\nexit 0\n")
    agent_doing(monkeypatch, {"a": lambda wt: write(wt, "tools/evil.py")})  # a stray: the candidate commit is reset
    tasks.run(repo, date=DATE)
    wt = worktree(repo)
    # the candidate commit skipped the hook (so the guardrail could judge it); the `failed` commit did not
    assert "paths outside allowed: tools/evil.py" in report_of(wt) and "failure not committed" in report_of(wt)
    assert not any(s.startswith("task: a") for s in commit_subjects(repo))  # no done commit, and the hook refused the failed one


def test_hand_added_bib_fields_do_not_survive_regeneration(repo, monkeypatch):
    def inject(wt):
        bib = wt / "library.bib"
        bib.write_text(bib.read_text(encoding="utf-8").replace("  year = {2099},", "  year = {2099},\n  injected = {evil},", 1),
                       encoding="utf-8", newline="\n")
        idx = wt / "INDEX.md"
        idx.write_text(idx.read_text(encoding="utf-8") + "\nhand-written row\n", encoding="utf-8", newline="\n")

    agent_doing(monkeypatch, {"a": inject})
    tasks.run(repo, date=DATE)
    wt = worktree(repo)
    assert status_of(wt / "tasks" / "a.md") == "done"
    assert "injected" not in (wt / "library.bib").read_text(encoding="utf-8")
    assert "hand-written" not in (wt / "INDEX.md").read_text(encoding="utf-8")
    assert "injected" not in g(repo, "show", f"batch/{DATE}:library.bib")
    assert base_errors(wt) == []


def test_files_written_by_done_commands_fail_the_task_and_do_not_leak(repo, monkeypatch):
    write(repo, "leak.py", "open('leak.txt', 'w').write('x')\n")
    (repo / "tasks" / "a.md").write_text(task_text(done="python leak.py"), encoding="utf-8", newline="\n")
    g(repo, "add", "-A")
    g(repo, "commit", "-qm", "a leaks")
    agent_doing(monkeypatch, {})
    tasks.run(repo, date=DATE)
    wt = assert_rejected(repo, "a", "done commands left uncommitted changes: leak.txt")
    assert not (wt / "leak.txt").exists() and status_of(wt / "tasks" / "b.md") == "done"
    assert "leak.txt" not in g(repo, "ls-tree", "-r", "--name-only", f"batch/{DATE}")


def test_done_command_pycache_is_not_a_change(repo, monkeypatch):
    write(repo, "mod.py", "VALUE = 1\n")
    write(repo, "uses_mod.py", "import mod\n")
    (repo / "tasks" / "a.md").write_text(task_text(done="python uses_mod.py"), encoding="utf-8", newline="\n")
    g(repo, "add", "-A")
    g(repo, "commit", "-qm", "a imports")
    agent_doing(monkeypatch, {})
    tasks.run(repo, date=DATE)
    assert status_of(worktree(repo) / "tasks" / "a.md") == "done"


@pytest.mark.parametrize("touch", [
    lambda wt: write(wt, "issues/README.md", "hacked\n"),                                   # existing README edited
    lambda wt: write(wt, "issues/example_issue.md", "hacked\n"),                            # an existing issue edited
    lambda wt: (wt / "issues" / "example_issue.md").unlink(),                               # an existing issue deleted
    lambda wt: (tasks.file_issue(wt, PAPER, "a", "Real doubt", "Body.", today=DATE),
                write(wt, "issues/README.md", "hacked\n")),                                 # a new issue next to an edit
])
def test_stopped_by_agent_needs_only_new_issue_files(repo, monkeypatch, touch):
    write(repo, "issues/README.md", "readme\n")
    g(repo, "add", "-A")
    g(repo, "commit", "-qm", "issues readme")

    def fake(task, cwd, *a, **k):
        if task.name == "a":
            touch(Path(cwd))
        return 0, "ok"

    monkeypatch.setattr(tasks, "run_agent", fake)
    tasks.run(repo, date=DATE)
    wt = worktree(repo)
    assert status_of(wt / "tasks" / "a.md") == "failed"
    assert "stopped by agent" not in report_of(wt) and "paths outside allowed: issues/" in report_of(wt)
    assert (wt / "issues" / "README.md").read_text(encoding="utf-8") == "readme\n"
    assert (wt / "issues" / "example_issue.md").read_text(encoding="utf-8") == (FIXTURE / "issues" / "example_issue.md").read_text(encoding="utf-8")
    assert base_errors(wt) == [] and any("rejected by the guardrail" in i.read_text(encoding="utf-8") for i in new_issues(wt))


def test_stopped_by_agent_with_an_invalid_issue_goes_down_the_reject_path(repo, monkeypatch):
    def fake(task, cwd, *a, **k):
        if task.name == "a":
            write(cwd, "issues/2026-03-04_broken.md", f"---\nstatus: open\npaper: {PAPER}\n---\n")  # no body
        return 0, "ok"

    monkeypatch.setattr(tasks, "run_agent", fake)
    tasks.run(repo, date=DATE)
    wt = worktree(repo)
    assert status_of(wt / "tasks" / "a.md") == "failed" and not (wt / "issues" / "2026-03-04_broken.md").exists()
    assert "literarthur check failed" in report_of(wt) and "stopped by agent" not in report_of(wt)
    assert len(new_issues(wt)) == 1 and base_errors(wt) == []


def test_stopped_by_agent_commit_skips_the_hook(repo, monkeypatch):
    install_hook(repo, "git diff --cached --name-only | grep -q cannot-tell && exit 1\nexit 0\n")

    def fake(task, cwd, *a, **k):
        if task.name == "a":
            tasks.file_issue(cwd, PAPER, task.name, "Cannot tell", "Doubt.", today=DATE)
        return 0, "ok"

    monkeypatch.setattr(tasks, "run_agent", fake)
    tasks.run(repo, date=DATE)
    assert "stopped by agent: issues/2026-03-04_cannot-tell.md" in report_of(worktree(repo))


def test_ctrl_c_during_the_guardrail_leaves_no_unchecked_commit(repo, monkeypatch):
    def interrupted(command, cwd, timeout=1):
        raise KeyboardInterrupt

    agent_doing(monkeypatch, {})
    monkeypatch.setattr(tasks, "run_shell", interrupted)
    with pytest.raises(KeyboardInterrupt):
        tasks.run(repo, date=DATE)
    wt = worktree(repo)
    assert commit_subjects(repo) == []  # the candidate "done" commit was reset
    assert not (wt / "notes" / "a.md").exists() and g(wt, "status", "--porcelain") == ""


def test_run_agent_sets_pythondontwritebytecode(repo, popen, tmp_path):
    made = popen("ok")
    tasks.run_agent(tasks.load_tasks(repo)[0], tmp_path, log=tmp_path / "a.log")
    assert made[0].kw["env"]["PYTHONDONTWRITEBYTECODE"] == "1"


def test_repo_gitignore_ignores_pycache():
    assert "__pycache__/" in (TESTS.parent / ".gitignore").read_text(encoding="utf-8").splitlines()


# ---- accept / reject --------------------------------------------------------------

CARD = f"papers/{PAPER}/card.md"


def edit_card(root, old, new):
    f = Path(root) / CARD
    text = f.read_text(encoding="utf-8")
    assert old in text
    f.write_text(text.replace(old, new, 1), encoding="utf-8", newline="\n")


def commit_everything(repo, message, regenerate=False):
    if regenerate:
        tasks.regenerate(repo)
    g(repo, "add", "-A")
    g(repo, "commit", "-q", "-m", message)


@pytest.fixture
def batch(repo, monkeypatch):
    """A finished batch: task a retitles the card, task b adds a tag (non-adjacent card lines, one INDEX row)."""
    agent_doing(monkeypatch, {"a": lambda wt: edit_card(wt, 'title: "A synthetic', 'title: "A1 synthetic'),
                              "b": lambda wt: edit_card(wt, "tags: [flash,", "tags: [kinetics, flash,")})
    assert tasks.run(repo, date=DATE) == 0
    return repo


def cli(repo, *args):
    return tasks.main(["tasks.py", "--root", str(repo), *args])


def assert_untouched(repo, head):
    """HEAD where it was, nothing in progress, no change left in the checkout."""
    assert g(repo, "rev-parse", "HEAD") == head and g(repo, "status", "--porcelain") == ""
    assert not (repo / ".git" / "MERGE_HEAD").exists() and not (repo / ".git" / "CHERRY_PICK_HEAD").exists()


def test_accept_merges_the_whole_batch_and_marks_tasks_accepted(batch, capsys):
    before = g(batch, "rev-parse", "HEAD")
    assert cli(batch, "accept", DATE) == 0
    merge = g(batch, "rev-list", "--parents", "-n", "1", "HEAD~1").split()  # HEAD is the status commit
    assert len(merge) == 3 and merge[1] == before
    assert [status_of(batch / "tasks" / f"{n}.md") for n in "ab"] == ["accepted", "accepted"]
    assert (batch / "notes" / "a.md").exists() and (batch / "notes" / "b.md").exists()
    assert (batch / "tasks" / "reports" / f"{DATE}.md").exists()
    assert g(batch, "log", "-1", "--format=%s") == f"accept: a, b (batch {DATE})"
    assert "A1 synthetic" in (batch / "INDEX.md").read_text(encoding="utf-8")
    assert base_errors(batch) == [] and g(batch, "status", "--porcelain") == ""
    assert "accepted: a, b" in capsys.readouterr().out


def test_accept_named_tasks_cherry_picks_only_those_commits(batch):
    assert cli(batch, "accept", DATE, "b") == 0
    assert (batch / "notes" / "b.md").exists() and not (batch / "notes" / "a.md").exists()
    assert status_of(batch / "tasks" / "b.md") == "accepted" and status_of(batch / "tasks" / "a.md") == "queued"
    assert g(batch, "log", "--format=%s", "-3").splitlines() == [f"accept: b (batch {DATE})", "task: b (done)", "init"]
    assert "Task: tasks/b.md" in g(batch, "log", "-2", "--format=%B")  # the trailer survives the cherry-pick
    assert base_errors(batch) == [] and g(batch, "status", "--porcelain") == ""


def test_cherry_pick_conflict_on_generated_files_is_resolved_by_rebuilding_them(batch):
    # b alone, without a: its INDEX.md and library.bib diffs assume a's title, so both generated files conflict
    assert cli(batch, "accept", DATE, "b") == 0
    index = (batch / "INDEX.md").read_text(encoding="utf-8")
    bib = (batch / "library.bib").read_text(encoding="utf-8")
    assert "kinetics" in index and "A1 synthetic" not in index and "<<<<" not in index + bib
    assert "A synthetic paper" in bib
    assert base_errors(batch) == []  # the generated files equal a fresh build
    assert not (batch / ".git" / "CHERRY_PICK_HEAD").exists()


def test_the_tasks_cherry_picked_one_by_one(batch):
    assert cli(batch, "accept", DATE, "b") == 0 and cli(batch, "accept", DATE, "a") == 0
    index = (batch / "INDEX.md").read_text(encoding="utf-8")
    assert "kinetics" in index and "A1 synthetic" in index and base_errors(batch) == []
    assert [status_of(batch / "tasks" / f"{n}.md") for n in "ab"] == ["accepted", "accepted"]


def test_merge_conflict_on_generated_files_is_resolved_by_rebuilding_them(batch):
    edit_card(batch, "year: 2099", "year: 2098")  # the user's branch moved on: same INDEX row, other card line
    commit_everything(batch, "user edit", regenerate=True)
    assert cli(batch, "accept", DATE) == 0
    index = (batch / "INDEX.md").read_text(encoding="utf-8")
    assert "A1 synthetic" in index and "2098" in index and "<<<<" not in index
    assert base_errors(batch) == [] and g(batch, "status", "--porcelain") == ""
    assert not (batch / ".git" / "MERGE_HEAD").exists()
    assert status_of(batch / "tasks" / "a.md") == "accepted"


@pytest.mark.parametrize("names", [(), ("a",)])
def test_other_conflicts_abort_and_leave_the_checkout_as_it_was(batch, capsys, names):
    write(batch, "notes/a.md", "the user's own note\n")  # add/add conflict with the batch's notes/a.md
    commit_everything(batch, "user note")
    head = g(batch, "rev-parse", "HEAD")
    assert cli(batch, "accept", DATE, *names) == 1
    out = capsys.readouterr().out
    assert "error:" in out and "notes/a.md" in out and "aborted" in out
    assert_untouched(batch, head)
    assert (batch / "notes" / "a.md").read_text(encoding="utf-8") == "the user's own note\n"
    assert status_of(batch / "tasks" / "a.md") == "queued"


def test_a_conflict_in_a_later_commit_of_the_sequence_aborts_all_of_it(batch):
    write(batch, "notes/b.md", "the user's own note\n")
    commit_everything(batch, "user note")
    head = g(batch, "rev-parse", "HEAD")
    assert cli(batch, "accept", DATE, "a", "b") == 1
    assert_untouched(batch, head)
    assert not (batch / "notes" / "a.md").exists() and status_of(batch / "tasks" / "a.md") == "queued"


@pytest.mark.parametrize("names", [(), ("b",)])
def test_accept_refuses_uncommitted_changes_in_affected_files(batch, capsys, names):
    write(batch, "notes/b.md", "work in progress\n")  # untracked, but the batch writes this file
    head = g(batch, "rev-parse", "HEAD")
    assert cli(batch, "accept", DATE, *names) == 1
    out = capsys.readouterr().out
    assert "uncommitted changes" in out and "notes/b.md" in out
    assert g(batch, "rev-parse", "HEAD") == head
    assert (batch / "notes" / "b.md").read_text(encoding="utf-8") == "work in progress\n"
    assert status_of(batch / "tasks" / "b.md") == "queued"


def test_accept_refuses_a_modified_tracked_file_and_staged_changes(batch, capsys):
    edit_card(batch, "year: 2099", "year: 2098")  # modified, and the batch edits this card
    assert cli(batch, "accept", DATE, "a") == 1 and CARD in capsys.readouterr().out
    g(batch, "checkout", "--", CARD)
    write(batch, "unrelated.txt", "staged\n")
    g(batch, "add", "unrelated.txt")
    assert cli(batch, "accept", DATE) == 1 and "staged" in capsys.readouterr().out
    assert not (batch / "notes" / "a.md").exists()


def test_unrelated_uncommitted_files_do_not_block_accept(batch):
    write(batch, "scratch-notes.txt", "mine\n")
    assert cli(batch, "accept", DATE, "a") == 0
    assert (batch / "scratch-notes.txt").read_text(encoding="utf-8") == "mine\n"
    assert "scratch-notes.txt" not in g(batch, "log", "-2", "--name-only", "--format=")


@pytest.mark.parametrize("args,part", [
    (("2026-01-01",), "does not exist"), (("soon",), "YYYY-MM-DD"), ((DATE, "nope"), "not a task of"),
])
def test_accept_and_reject_refuse_unknown_batches_and_tasks(batch, capsys, args, part):
    for verb in ("accept", "reject"):
        assert cli(batch, verb, *args) == 1 and part in capsys.readouterr().out
    assert g(batch, "status", "--porcelain") == "" and status_of(batch / "tasks" / "a.md") == "queued"


def test_accept_refuses_a_failed_task_and_a_task_already_settled(repo, monkeypatch, capsys):
    monkeypatch.setattr(tasks, "run_agent", lambda task, cwd, *a, **k: (1, "boom") if task.name == "a" else (0, ""))
    tasks.run(repo, date=DATE)
    assert cli(repo, "accept", DATE, "a") == 1 and "failed" in capsys.readouterr().out
    assert cli(repo, "accept", DATE, "b") == 0
    assert cli(repo, "accept", DATE, "b") == 1 and "accepted in this checkout" in capsys.readouterr().out


def test_reject_marks_the_rest_after_a_partial_accept(batch, capsys):
    assert cli(batch, "accept", DATE, "a") == 0
    assert cli(batch, "reject", DATE) == 0
    assert [status_of(batch / "tasks" / f"{n}.md") for n in "ab"] == ["accepted", "rejected"]
    assert g(batch, "log", "-1", "--format=%s") == f"reject: b (batch {DATE})"
    assert g(batch, "show", "--name-only", "--format=", "HEAD").split() == ["tasks/b.md"]
    assert base_errors(batch) == [] and g(batch, "status", "--porcelain") == ""
    assert not (batch / "notes" / "b.md").exists()  # a rejected task's work never lands
    capsys.readouterr()
    assert cli(batch, "reject", DATE) == 0 and "nothing to reject" in capsys.readouterr().out


def test_reject_named_tasks_only(batch):
    assert cli(batch, "reject", DATE, "a") == 0
    assert [status_of(batch / "tasks" / f"{n}.md") for n in "ab"] == ["rejected", "queued"]
    assert cli(batch, "reject", DATE, "a") == 1  # already settled


def test_reject_can_name_a_failed_task_but_the_rest_leaves_it(repo, monkeypatch):
    monkeypatch.setattr(tasks, "run_agent", lambda task, cwd, *a, **k: (1, "boom") if task.name == "a" else (0, ""))
    tasks.run(repo, date=DATE)
    assert cli(repo, "reject", DATE) == 0
    assert [status_of(repo / "tasks" / f"{n}.md") for n in "ab"] == ["queued", "rejected"]
    assert cli(repo, "reject", DATE, "a") == 0 and status_of(repo / "tasks" / "a.md") == "rejected"


def test_reject_refuses_a_task_that_a_merge_already_accepted(batch):
    assert cli(batch, "accept", DATE) == 0
    assert cli(batch, "reject", DATE, "a") == 1 and status_of(batch / "tasks" / "a.md") == "accepted"
    assert cli(batch, "reject", DATE) == 0 and status_of(batch / "tasks" / "b.md") == "accepted"


def test_reject_refuses_a_dirty_task_file(batch, capsys):
    f = batch / "tasks" / "b.md"
    f.write_text(f.read_text(encoding="utf-8") + "more\n", encoding="utf-8", newline="\n")
    assert cli(batch, "reject", DATE, "b") == 1 and "tasks/b.md" in capsys.readouterr().out
    assert status_of(f) == "queued"


@pytest.mark.parametrize("names", [(), ("b",)])
@pytest.mark.parametrize("dirt", ["untracked folder", "edited tracked file"])
def test_accept_refuses_uncommitted_work_under_papers(batch, capsys, names, dirt):
    # INDEX.md and library.bib are rebuilt from the working tree: a paper in progress must not leak in
    if dirt == "untracked folder":
        write(batch, "papers/2098_New_paper/card.md", "---\nkey: New_2098\n---\n")
        dirty = "papers/2098_New_paper/card.md"
    else:
        write(batch, LITE, "edited by the user\n")  # tracked, and not a file the batch changes
        dirty = LITE
    head = g(batch, "rev-parse", "HEAD")
    assert cli(batch, "accept", DATE, *names) == 1
    out = capsys.readouterr().out
    assert "under papers/" in out and dirty in out
    assert g(batch, "rev-parse", "HEAD") == head and not (batch / "notes" / "b.md").exists()
    assert status_of(batch / "tasks" / "b.md") == "queued"
    assert "New_2098" not in (batch / "INDEX.md").read_text(encoding="utf-8")


def fix_up_commit(repo, files=("notes/fix.md",)):
    """The user's own commit on top of the batch branch, made in the batch worktree."""
    wt = worktree(repo)
    for f in files:
        write(wt, f, "fix-up\n")
    g(wt, "add", "-A")
    g(wt, "commit", "-q", "-m", "user fix-up")


def test_a_fix_up_commit_on_the_batch_branch_does_not_hide_its_tasks(batch, capsys):
    fix_up_commit(batch)
    assert sorted(tasks.load_batch(batch, DATE)[2]) == ["a", "b"]
    assert cli(batch, "accept", DATE) == 0
    assert [status_of(batch / "tasks" / f"{n}.md") for n in "ab"] == ["accepted", "accepted"]
    assert (batch / "notes" / "fix.md").exists() and "accepted: a, b" in capsys.readouterr().out
    assert sorted(tasks.load_batch(batch, DATE)[2]) == ["a", "b"]  # still found once merged
    assert cli(batch, "reject", DATE) == 0


def test_a_fix_up_commit_does_not_hide_tasks_from_a_cherry_pick(batch):
    fix_up_commit(batch)
    assert cli(batch, "accept", DATE, "a") == 0
    assert status_of(batch / "tasks" / "a.md") == "accepted" and not (batch / "notes" / "fix.md").exists()
    assert cli(batch, "reject", DATE) == 0 and status_of(batch / "tasks" / "b.md") == "rejected"


def test_a_fix_up_commit_files_are_checked_for_uncommitted_changes(batch, capsys):
    fix_up_commit(batch)
    write(batch, "notes/fix.md", "mine\n")
    assert cli(batch, "accept", DATE) == 1 and "notes/fix.md" in capsys.readouterr().out


def test_a_batch_branch_without_task_commits_fails_loudly(repo, capsys):
    g(repo, "branch", "batch/2026-03-05")
    assert cli(repo, "accept", "2026-03-05") == 1 and "no task commit" in capsys.readouterr().out
    assert cli(repo, "reject", "2026-03-05") == 1 and "no task commit" in capsys.readouterr().out
    assert status_of(repo / "tasks" / "a.md") == "queued"


def test_a_failed_status_commit_restores_the_files(batch, capsys):
    head = g(batch, "rev-parse", "HEAD")
    install_hook(batch, "exit 1\n")
    assert cli(batch, "reject", DATE) == 1 and "files restored" in capsys.readouterr().out
    assert_untouched(batch, head)
    assert status_of(batch / "tasks" / "a.md") == "queued"


def half_regenerate(root):
    """A regeneration that writes half of INDEX.md, then fails (no literarthur command, `build db` crashed)."""
    (Path(root) / "INDEX.md").write_text("half\n", encoding="utf-8")
    raise RuntimeError("literarthur build db failed (exit 101): boom")


@pytest.mark.parametrize("names", [(), ("b",)])
def test_a_failed_regeneration_of_conflicted_generated_files_aborts(batch, monkeypatch, capsys, names):
    if not names:  # the user's branch moved on: the merge conflicts on INDEX.md (b alone conflicts anyway)
        edit_card(batch, "year: 2099", "year: 2098")
        commit_everything(batch, "user edit", regenerate=True)
    head = g(batch, "rev-parse", "HEAD")
    monkeypatch.setattr(tasks, "regenerate", half_regenerate)
    assert cli(batch, "accept", DATE, *names) == 1
    out = capsys.readouterr().out
    assert "aborted, the checkout is as it was: could not regenerate" in out and "boom" in out
    assert_untouched(batch, head)
    assert status_of(batch / "tasks" / "b.md") == "queued"


def test_a_failed_regeneration_before_the_accept_status_commit_restores_the_files(batch, monkeypatch, capsys):
    monkeypatch.setattr(tasks, "regenerate", half_regenerate)
    assert cli(batch, "accept", DATE) == 1  # no conflict: regenerate first runs before the status commit
    out = capsys.readouterr().out
    assert "could not commit the accepted status, files restored" in out and "boom" in out
    assert g(batch, "log", "-1", "--format=%s") == f"accept: merge batch/{DATE}"
    assert_untouched(batch, g(batch, "rev-parse", "HEAD"))  # the merge stays; INDEX.md and the statuses are back
    assert [status_of(batch / "tasks" / f"{n}.md") for n in "ab"] == ["done", "done"]


def test_an_earlier_batchs_commits_below_the_fork_are_not_swept_in(repo, monkeypatch):
    """The batch is read from its report, not from the merge-base with whatever branch is checked out."""
    g(repo, "branch", "side")  # a branch forked before an earlier batch's task was cherry-picked
    write(repo, "notes/old.md")
    g(repo, "add", "-A")
    g(repo, "commit", "-q", "-m", "task: old (done)\n\nTask: tasks/old.md\n")
    agent_doing(monkeypatch, {})
    assert tasks.run(repo, date=DATE) == 0
    old = g(repo, "rev-parse", "main")
    g(repo, "checkout", "-q", "side")
    branch, shas, found = tasks.load_batch(repo, DATE)
    assert sorted(found) == ["a", "b"] and old not in shas
    assert [g(repo, "log", "-1", "--format=%s", s) for s in shas] == ["task: a (done)", "task: b (done)", f"report: batch {DATE}"]
    assert cli(repo, "accept", DATE, "a") == 0 and status_of(repo / "tasks" / "a.md") == "accepted"


def test_a_batch_cut_short_before_its_report_is_read_from_its_tip(repo):
    g(repo, "checkout", "-q", "-b", "batch/2026-03-05")
    write(repo, "notes/a.md")
    g(repo, "add", "-A")
    g(repo, "commit", "-q", "-m", "task: a (done)\n\nTask: tasks/a.md\n")
    g(repo, "checkout", "-q", "main")
    assert sorted(tasks.load_batch(repo, "2026-03-05")[2]) == ["a"]


# ---- generate ---------------------------------------------------------------------

GEN_PAPER = f"papers/{PAPER}"
OUTCOMES = ("created", "exists", "skipped", "issue filed")


def generate(repo, capsys, *flags):
    """Run `generate` through the CLI; the names it reports, by outcome."""
    capsys.readouterr()
    assert cli(repo, "generate", *flags) == 0
    lines = capsys.readouterr().out.splitlines()
    return {o: [line[len(o) + 1:].split(":")[0].strip() for line in lines if line.startswith(o + " ")] for o in OUTCOMES}


def task_fields(repo, name):
    path = repo / "tasks" / f"{name}.md"
    return tasks.parse_frontmatter(path.read_text(encoding="utf-8")), tasks.Task(repo, path).body


def decided_issue(repo, name, ruling, status="decided", paper=PAPER):
    write(repo, f"issues/{name}.md", f"---\nstatus: {status}\npaper: {paper}\n---\n# Title\n\nWhat was found.\n\nRuling:\n{ruling}\n")
    return f"issue-{tasks.slugify(name)}-{tasks.short_hash(name + '.md')}"


def listing(repo):
    return sorted(f.name for f in (repo / "tasks").glob("*.md"))


def break_the_card(repo):
    """One failure of each kind: a missing field, a stale tag and a stale correction (mechanical), an obsolete topic."""
    edit_card(repo, "doi: 10.0000/fixture.2099.001\n", "")
    edit_card(repo, "tags: [flash,", "tags: [bogus, flash,")
    edit_card(repo, "tags: [bogus,", "topic: Nope\ntags: [bogus,")
    lite = repo / LITE
    lite.write_text(lite.read_text(encoding="utf-8").replace("Body text of", "Body tcxt of"), encoding="utf-8", newline="\n")


def break_mechanical(repo):
    """Only mechanical failures of the paper: a missing field, a stale tag, a correction to re-apply."""
    edit_card(repo, "doi: 10.0000/fixture.2099.001\n", "")
    edit_card(repo, "tags: [flash,", "tags: [bogus, flash,")
    lite = repo / LITE
    lite.write_text(lite.read_text(encoding="utf-8").replace("Body text of", "Body tcxt of"), encoding="utf-8", newline="\n")


def test_failures_carry_their_paper_and_kind(repo):
    break_the_card(repo)
    errors = [e for e in base_errors(repo) if e.kind != "generated"]  # INDEX and bib go stale with the card
    assert {(e.paper, e.kind) for e in errors} == {(PAPER, "card-field"), (PAPER, "stale-tag"), (PAPER, "card"),
                                                   (PAPER, "correction-stale")}
    assert all(isinstance(e, str) and "\n" not in e for e in errors)  # still the messages the check prints


def test_generate_makes_a_task_from_a_decided_primary(repo, capsys):
    name = decided_issue(repo, "2026-03-01_move", "primary: pfas")
    decided_issue(repo, "2026-03-01_open", "primary: pfas", status="open")
    vague = decided_issue(repo, "2026-03-01_vague", "Please look at it.")
    assert generate(repo, capsys) == {"created": [name], "exists": [], "skipped": [vague], "issue filed": []}
    fm, body = task_fields(repo, name)
    assert fm == {"status": "queued", "paper": PAPER, "allowed": [f"{GEN_PAPER}/card.md"],
                  "done": [f"literarthur check --paper {PAPER}"], "ocr_pages": "0"}
    assert "Make `pfas` the Primary tag" in body and "issues/2026-03-01_move.md" in body and "What was found." in body
    assert tasks.task_errors(repo) == []
    assert listing(repo) == sorted(["a.md", "b.md", f"{name}.md"])


def test_generate_makes_a_task_from_a_free_text_ruling(repo, capsys):
    name = decided_issue(repo, "2026-03-01_free", "\n## Decision\n\n**Ruling (user, 2026-03-02):** add the tag geant4-dna.")
    empty = decided_issue(repo, "2026-03-01_empty", "\n## Decision\n\n")
    # --issues: the empty Decision is also a check failure, which plain `generate` files as an issue
    assert generate(repo, capsys, "--issues") == {"created": [name], "exists": [], "skipped": [empty], "issue filed": []}
    fm, body = task_fields(repo, name)
    assert fm == {"status": "queued", "paper": PAPER,
                  "allowed": [f"{GEN_PAPER}/card.md", f"{GEN_PAPER}/corrections.yaml", f"{GEN_PAPER}/records.yaml",
                              f"{GEN_PAPER}/{PAPER}.lite.md", f"{GEN_PAPER}/{PAPER}.si.lite.md"],
                  "done": [f"literarthur check --paper {PAPER}"], "ocr_pages": "0"}
    assert "`## Decision` section" in body and "add the tag geant4-dna" in body and "file an issue" in body
    assert f"literarthur build lite {PAPER}" in body and tasks.task_errors(repo) == []
    task = tasks.Task(repo, repo / "tasks" / f"{name}.md")
    assert f"Bash(literarthur build lite {PAPER})" in tasks.allowed_tools(task)


def test_a_structured_line_wins_over_the_free_text(repo, capsys):
    name = decided_issue(repo, "2026-03-01_both", "\n## Decision\n\nIt is a PFAS paper.\nprimary: pfas")
    assert generate(repo, capsys)["created"] == [name]
    assert "Make `pfas` the Primary tag" in task_fields(repo, name)[1]


def test_generate_issues_makes_only_issue_tasks(repo, capsys, monkeypatch):
    monkeypatch.setitem(sys.modules, "pypdfium2", None)
    (repo / "papers" / "loose.pdf").write_bytes(b"/Type /Page")
    break_mechanical(repo)
    name = decided_issue(repo, "2026-03-01_move", "primary: pfas")
    capsys.readouterr()
    assert cli(repo, "generate", "--issues") == 0
    out = capsys.readouterr().out
    assert f"created {name}" in out and "ingest-" not in out and "fix-" not in out
    assert listing(repo) == sorted(["a.md", "b.md", f"{name}.md"])


def test_generate_issue_makes_that_one_task(repo, capsys):
    one = decided_issue(repo, "2026-03-01_one", "primary: pfas")
    two = decided_issue(repo, "2026-03-01_two", "primary: pfas")
    decided_issue(repo, "2026-03-01_open", "primary: pfas", status="open")
    for value in ("issues/2026-03-01_one.md", "2026-03-01_one.md", "2026-03-01_one"):
        capsys.readouterr()
        assert cli(repo, "generate", "--issue", value) == 0
        assert capsys.readouterr().out.splitlines()[0] in (f"created {one}", f"exists {one}")
    assert f"{two}.md" not in listing(repo)
    capsys.readouterr()
    assert cli(repo, "generate", "--issue", "2026-03-01_open") == 0
    assert "is not decided" in capsys.readouterr().out
    for bad in ("nope", "README.md", "../papers/x.md"):
        assert cli(repo, "generate", "--issue", bad) == 1
        assert "error: no issue" in capsys.readouterr().out


def test_generate_resolves_a_key_and_plans_a_rename(repo, capsys):
    name = decided_issue(repo, "2026-03-01_rename", "- rename: 2099_Renamed_paper", paper="Testauthor_2099")
    assert generate(repo, capsys)["created"] == [name]
    fm, body = task_fields(repo, name)
    assert fm["paper"] == PAPER and fm["allowed"] == [f"{GEN_PAPER}/**", "papers/2099_Renamed_paper/**"]
    assert "2099_Renamed_paper.lite.md" in body and tasks.task_errors(repo) == []


@pytest.mark.parametrize("ruling,paper", [("primary: nowhere", PAPER), (f"rename: {PAPER}", PAPER), ("primary: pfas", "Missing_2000"), ("move: pfas", PAPER)])
def test_generate_skips_a_ruling_it_cannot_carry_out(repo, capsys, ruling, paper):
    name = decided_issue(repo, "2026-03-01_bad", ruling, paper=paper)
    assert generate(repo, capsys)["skipped"] == [name]
    assert f"{name}.md" not in listing(repo)


def test_generate_makes_one_ingestion_task_per_loose_pdf(repo, capsys, monkeypatch):
    monkeypatch.setitem(sys.modules, "pypdfium2", None)  # no pypdfium2: count the /Type /Page objects
    (repo / "papers" / "Some Paper, 2024.pdf").write_bytes(
        b"%PDF-1.4\n1 0 obj\n<< /Type /Pages /Count 3 >>\n2 0 obj << /Type /Page >>\n3 0 obj << /Type/Page >>\n"
        b"4 0 obj << /Type /Page /Parent 1 0 R >>\n")
    (repo / "papers" / "notes.txt").write_text("not a pdf", encoding="utf-8")
    created = generate(repo, capsys)["created"]
    assert len(created) == 1 and re.fullmatch(r"ingest-some-paper-2024-[0-9a-f]{6}", created[0])
    fm, body = task_fields(repo, created[0])
    assert fm["ocr_pages"] == "3" and fm["status"] == "queued" and fm["allowed"] == ["papers/**"]
    assert fm["web"] == ["api.crossref.org", "doi.org"] and fm["paper"] == "Some_Paper_2024"
    assert ".claude/skills/ingest-papers/SKILL.md" in body and '"../../../papers/Some Paper, 2024.pdf" -o papers' in body
    assert "PDF store" in body and "outside this worktree" in body
    assert tasks.task_errors(repo) == []
    task = tasks.Task(repo, repo / "tasks" / f"{created[0]}.md")
    assert tasks.OCR_RULE in tasks.allowed_tools(task) and "Edit(papers/**)" in tasks.allowed_tools(task)
    assert set(tasks.CROSSREF_RULES) <= set(tasks.allowed_tools(task))
    assert "literarthur crossref work <DOI>" in body and "api.crossref.org/works" not in body
    assert generate(repo, capsys) == {"created": [], "exists": created, "skipped": [], "issue filed": []}


def test_a_crossref_web_entry_grants_the_shared_client_not_webfetch(repo):
    task = tasks.load_tasks(repo)[0]
    task.web = ["api.crossref.org", "doi.org"]
    cmd = tasks.agent_command(task)
    rules = allowed_rules(cmd)
    assert set(tasks.CROSSREF_RULES) <= set(rules)
    assert tasks.CROSSREF_RULES == ("Bash(literarthur crossref work *)",
                                    "Bash(literarthur crossref search *)",
                                    "Bash(literarthur crossref bibtex *)")
    assert "WebFetch(domain:doi.org)" in rules and "WebFetch(domain:api.crossref.org)" not in rules
    assert cmd[cmd.index("--tools") + 1].endswith(",WebFetch")
    notes = cmd[cmd.index("--append-system-prompt") + 1]
    assert "literarthur crossref work *" in notes
    assert matches('literarthur crossref search "Some title, with a comma"', bash_patterns(task))
    assert not matches("literarthur crossref status", bash_patterns(task))
    task.web = ["crossref.org"]  # Crossref only: no WebFetch tool at all
    cmd = tasks.agent_command(task)
    assert cmd[cmd.index("--tools") + 1] == "Read,Glob,Grep,Edit,Write,Bash"
    assert set(tasks.CROSSREF_RULES) <= set(allowed_rules(cmd))
    task.web = []
    assert not set(tasks.CROSSREF_RULES) & set(tasks.allowed_tools(task))


def test_pdf_page_count_with_pypdfium2(tmp_path):
    pdfium = pytest.importorskip("pypdfium2")
    doc = pdfium.PdfDocument.new()
    for _ in range(2):
        doc.new_page(100, 100)
    doc.save(str(tmp_path / "two.pdf"))
    doc.close()
    assert tasks.pdf_page_count(tmp_path / "two.pdf") == 2


def test_generate_skips_a_pdf_it_cannot_count_or_name(repo, capsys, monkeypatch):
    monkeypatch.setitem(sys.modules, "pypdfium2", None)
    (repo / "papers" / "empty.pdf").write_bytes(b"not really a pdf")
    (repo / "papers" / "q%.pdf").write_bytes(b"/Type /Page")
    result = generate(repo, capsys)
    assert result["created"] == [] and len(result["skipped"]) == 2 and listing(repo) == ["a.md", "b.md"]


def test_generate_makes_one_fix_task_per_paper_for_its_mechanical_failures(repo, capsys):
    break_mechanical(repo)
    result = generate(repo, capsys)
    assert len(result["created"]) == 1 and result["issue filed"] == []
    (name,) = result["created"]
    assert re.fullmatch(r"fix-testauthor-synthetic-paper-[0-9a-f]{6}|fix-2099-testauthor-synthetic-paper-[0-9a-f]{6}", name)
    fm, body = task_fields(repo, name)
    assert fm["paper"] == PAPER and fm["ocr_pages"] == "0" and fm["status"] == "queued"
    assert fm["allowed"] == [f"{GEN_PAPER}/card.md", f"{GEN_PAPER}/{PAPER}.lite.md",
                             f"{GEN_PAPER}/{PAPER}.si.lite.md"]  # all files, one task; build lite rewrites the SI too
    assert fm["done"] == [f"literarthur check --paper {PAPER}"]
    assert "missing field 'doi'" in body and "tag 'bogus'" in body and "flash" in body  # the valid tags are listed
    assert f"literarthur build lite {PAPER}" in body and body.index("1. ") < body.index("2. ") < body.index("3. ")
    assert str(repo) not in body and tasks.task_errors(repo) == []  # no machine path in a task
    assert new_issues(repo) == []


def test_a_paper_with_a_judgement_failure_gets_issues_and_no_fix_task(repo, capsys):
    break_the_card(repo)  # three mechanical failures and a bad topic
    result = generate(repo, capsys)
    assert result["created"] == [] and len(result["issue filed"]) == 4 and listing(repo) == ["a.md", "b.md"]
    texts = [f.read_text(encoding="utf-8") for f in new_issues(repo)]
    assert all(tasks.parse_frontmatter(x)["paper"] == PAPER and tasks.parse_frontmatter(x)["status"] == "open" for x in texts)
    assert any("obsolete field 'topic'" in x for x in texts) and any("missing field 'doi'" in x for x in texts)
    assert all("also has failures that need your judgement" in x for x in texts)
    assert any(f"# Check failure: card in {PAPER}" in x for x in texts) and issue_errors(repo) == []
    assert generate(repo, capsys)["issue filed"] == []  # they are open: no second round


def test_a_plain_mechanical_failure_in_one_paper_does_not_depend_on_another_papers_tasks(repo, capsys):
    """One task per paper: its `done` is the paper's whole check, so a task for one kind could never pass alone."""
    break_mechanical(repo)
    ((name),) = generate(repo, capsys)["created"]
    again = generate(repo, capsys)
    assert again["created"] == [] and again["exists"] == [name]  # the same messages, the same name


def test_only_a_task_that_may_write_the_lite_text_may_run_build_lite(repo, capsys):
    edit_card(repo, "tags: [flash,", "tags: [bogus, flash,")  # a card-only fix task
    ((card_only),) = generate(repo, capsys)["created"]
    rule = f"Bash(literarthur build lite {PAPER})"
    assert rule not in tasks.allowed_tools(tasks.Task(repo, repo / "tasks" / f"{card_only}.md"))
    lite = repo / LITE
    lite.write_text(lite.read_text(encoding="utf-8").replace("Body text of", "Body tcxt of"), encoding="utf-8", newline="\n")
    ((both),) = generate(repo, capsys)["created"]
    task = tasks.Task(repo, repo / "tasks" / f"{both}.md")
    assert rule in tasks.allowed_tools(task)
    for command in (f"literarthur build lite --force {PAPER}", "literarthur build lite --all",
                    f"literarthur --root /elsewhere build lite {PAPER}", f"literarthur build lite {PAPER} --force"):
        assert not matches(command, bash_patterns(task)), command  # that one paper, never forced
    assert not [r for r in tasks.allowed_tools(tasks.Task(repo, repo / "tasks" / "a.md")) if "build lite" in r]


def test_generate_twice_creates_nothing_new(repo, capsys):
    break_mechanical(repo)
    decided_issue(repo, "2026-03-01_move", "primary: pfas")
    (repo / "papers" / "x.pdf").write_bytes(b"/Type /Page /Type /Page")
    first = generate(repo, capsys)
    assert len(first["created"]) == 3 and first["issue filed"] == []
    before = (listing(repo), [f.name for f in new_issues(repo)])
    second = generate(repo, capsys)
    assert second["created"] == [] and second["issue filed"] == [] and set(first["created"]) <= set(second["exists"])
    assert (listing(repo), [f.name for f in new_issues(repo)]) == before


def test_an_existing_task_in_any_status_blocks_a_new_one(repo, capsys):
    break_mechanical(repo)
    first = generate(repo, capsys)
    for name in first["created"]:  # the user settled the tasks, whatever the status
        tasks.set_status(repo / "tasks" / f"{name}.md", "accepted")
    again = generate(repo, capsys)
    assert again["created"] == [] and again["issue filed"] == [] and new_issues(repo) == []


def test_a_filed_issue_blocks_a_new_one(repo, capsys):
    break_the_card(repo)
    assert len(generate(repo, capsys)["issue filed"]) == 4
    again = generate(repo, capsys)  # the issues are still open
    assert again["created"] == [] and again["issue filed"] == [] and len(new_issues(repo)) == 4


def test_a_new_failure_of_the_same_kind_makes_a_new_task(repo, capsys):
    edit_card(repo, "doi: 10.0000/fixture.2099.001\n", "")
    first = generate(repo, capsys)["created"]
    edit_card(repo, "year: 2099\n", "")
    second = generate(repo, capsys)["created"]
    assert len(first) == 1 and len(second) == 1 and first != second


def test_generate_leaves_a_clean_base_alone_and_ignores_a_stale_index(repo, capsys):
    assert generate(repo, capsys) == {"created": [], "exists": [], "skipped": [], "issue filed": []}
    (repo / "INDEX.md").write_text("stale\n", encoding="utf-8", newline="\n")
    assert generate(repo, capsys)["issue filed"] == [] and new_issues(repo) == []


def test_global_failures_become_issues_about_the_base(repo, capsys):
    write(repo, "papers/stray/inner/card.md", "x\n")
    result = generate(repo, capsys)
    assert result["created"] == [] and len(result["issue filed"]) >= 1
    assert all(tasks.parse_frontmatter(f.read_text(encoding="utf-8"))["paper"] in ("base", "stray") for f in new_issues(repo))
    assert issue_errors(repo) == []


def test_generated_tasks_run_through_the_launcher(repo, capsys, monkeypatch):
    break_mechanical(repo)
    generate(repo, capsys)
    g(repo, "add", "-A")
    g(repo, "commit", "-q", "-m", "generated")
    agent_doing(monkeypatch, {})
    assert tasks.run(repo, date=DATE) == 0
    rows = [line for line in report_of(worktree(repo)).splitlines() if line.startswith("| fix-")]
    assert len(rows) == 1 and "| failed |" in rows[0]  # picked up; the stub fixes nothing, so the guardrail fails it


# ---- correction pass 1 ------------------------------------------------------------

def set_corrections(repo, text):
    write(repo, f"{GEN_PAPER}/corrections.yaml", text)


def paper_kinds(repo):
    return sorted((e.kind, str(e)) for e in base_errors(repo) if e.kind.startswith("correction"))


@pytest.mark.parametrize("with_ocr_json", [True, False])
def test_only_a_correction_to_reapply_is_stale(repo, with_ocr_json):
    """A correction that cannot apply (even if its message says "not applied") needs a human, not `literarthur build lite`."""
    if not with_ocr_json:
        (repo / GEN_PAPER / "assets" / "ocr.json").unlink()
    good = (repo / GEN_PAPER / "corrections.yaml").read_text(encoding="utf-8")
    set_corrections(repo, good.replace("page: 2", "page: 7"))  # a page the .lite.md does not have
    ((kind, message),) = paper_kinds(repo)
    assert "not applied" in message if with_ocr_json else "has no text" in message
    assert kind == "correction"
    set_corrections(repo, good.replace("Body tcxt of", "Body zzzz of").replace("Body text of", "Body zzzz of the"))
    assert {k for k, _ in paper_kinds(repo)} == {"correction"}
    set_corrections(repo, good)
    (repo / LITE).write_bytes((repo / LITE).read_bytes().replace(b"Body text of", b"Body tcxt of"))  # not re-applied
    assert {k for k, _ in paper_kinds(repo)} == {tasks.KIND_CORRECTION_STALE}


def test_generate_files_an_issue_not_a_fix_task_for_a_correction_that_cannot_apply(repo, capsys):
    good = (repo / GEN_PAPER / "corrections.yaml").read_text(encoding="utf-8")
    set_corrections(repo, good.replace("page: 2", "page: 7"))
    result = generate(repo, capsys)
    assert result["created"] == [] and len(result["issue filed"]) == 1 and listing(repo) == ["a.md", "b.md"]


def test_a_check_failure_comes_back_after_its_issue_is_done(repo, capsys):
    set_corrections(repo, "- wrong: \"zzz\"\n  right: \"yyy\"\n  page: 2\n")
    assert len(generate(repo, capsys)["issue filed"]) == 1
    (issue,) = new_issues(repo)
    title = re.search(r"^# (.+)$", issue.read_text(encoding="utf-8"), re.M).group(1)
    assert re.fullmatch(rf"Check failure: correction in {PAPER} \([0-9a-f]{{6}}\)", title)
    assert generate(repo, capsys)["issue filed"] == []  # open: it blocks
    for status in ("decided", "done"):
        issue.write_text(re.sub(r"status: \w+", f"status: {status}", issue.read_text(encoding="utf-8"), count=1),
                         encoding="utf-8", newline="\n")
        again = generate(repo, capsys)
        assert len(again["issue filed"]) == (status == "done")  # decided blocks; done lets it come back
    assert len(new_issues(repo)) == 2
    set_corrections(repo, "- wrong: \"zzy\"\n  right: \"yyy\"\n  page: 2\n")  # another failure: another title
    assert len(generate(repo, capsys)["issue filed"]) == 1


def test_check_paper_filter_keeps_the_default_output(repo, capsys):
    break_the_card(repo)
    rc, full = run_check(repo, capsys)
    assert rc == 1 and "missing field 'doi'" in full and "INDEX.md" in full
    rc, one = run_check(repo, capsys, "--paper", PAPER)
    assert rc == 1 and "missing field 'doi'" in one and "INDEX.md" not in one and "obsolete field 'topic'" in one
    assert run_check(repo, capsys, "--paper", "Nope_2000")[0] == 2 and run_check(repo, capsys, "--paper")[0] == 2


def test_check_paper_filter_ignores_global_failures(repo, capsys):
    write(repo, "papers/stray/inner/card.md", "x\n")
    assert run_check(repo, capsys)[0] == 1
    rc, out = run_check(repo, capsys, "--paper", PAPER)
    assert rc == 0 and "OK" in out


def test_generated_done_commands_check_only_their_paper(repo, capsys, monkeypatch):
    monkeypatch.setitem(sys.modules, "pypdfium2", None)
    break_mechanical(repo)
    decided_issue(repo, "2026-03-01_move", "primary: pfas")
    decided_issue(repo, "2026-03-01_rename", "rename: 2099_Renamed_paper")
    (repo / "papers" / "x.pdf").write_bytes(b"/Type /Page")
    created = generate(repo, capsys)["created"]
    done = {n.split("-")[0]: sorted(tuple(task_fields(repo, m)[0]["done"]) for m in created if m.startswith(n.split("-")[0] + "-"))
            for n in created}
    assert done["ingest"] == [("literarthur check --new=HEAD~1",)]  # the folder is unknown before the OCR
    assert done["fix"] == [(f"literarthur check --paper {PAPER}",)]
    assert done["issue"] == sorted([(f"literarthur check --paper {PAPER}",),
                                    ("literarthur check --paper 2099_Renamed_paper",)])


def test_issue_task_names_cannot_collide(repo, capsys):
    long = "2026-03-01_" + "x" * 60
    names = [decided_issue(repo, stem, "primary: pfas") for stem in (f"{long}_one", f"{long}_two", "2026-03-01_a_b", "2026-03-01_a-b")]
    assert len(set(names)) == 4  # same slug up to its 60 characters, or the same after `_` -> `-`
    assert sorted(generate(repo, capsys)["created"]) == sorted(names)
    assert names[2] == f"issue-{tasks.slugify('2026-03-01_a_b')}-{tasks.short_hash('2026-03-01_a_b.md')}"


# ---- the guardrail's check step is a delta ----------------------------------------

def test_a_failure_that_was_there_before_the_agent_does_not_fail_the_task(repo, monkeypatch):
    edit_card(repo, "doi: 10.0000/fixture.2099.001\n", "")  # the base already fails, on something unrelated
    commit_everything(repo, "broken", regenerate=True)
    assert any("missing field 'doi'" in e for e in base_errors(repo))
    agent_doing(monkeypatch, {})
    assert tasks.run(repo, date=DATE) == 0
    wt = worktree(repo)
    assert status_of(wt / "tasks" / "a.md") == "done" and status_of(wt / "tasks" / "b.md") == "done"
    assert "literarthur check failed" not in report_of(wt)


def test_a_new_error_still_fails_the_task_next_to_an_old_one(repo, monkeypatch):
    edit_card(repo, "doi: 10.0000/fixture.2099.001\n", "")
    commit_everything(repo, "broken", regenerate=True)
    agent_doing(monkeypatch, {"a": lambda wt: edit_card(wt, "tags: [flash,", "tags: [bogus, flash,")})
    assert tasks.run(repo, date=DATE) == 0
    wt = worktree(repo)
    assert status_of(wt / "tasks" / "a.md") == "failed" and status_of(wt / "tasks" / "b.md") == "done"
    report = report_of(wt)
    assert "literarthur check failed (1 new errors)" in report and "bogus" in report and "missing field" not in report
    assert not (wt / "notes" / "a.md").exists()


# ---- correction pass 2 ------------------------------------------------------------
UNSAFE = "Smith & Jones 2020"


def make_unsafe_folder(repo):
    """The paper's folder under a name that is not shell-safe (the lite text follows its folder)."""
    shutil.move(str(repo / "papers" / PAPER), str(repo / "papers" / UNSAFE))
    shutil.move(str(repo / "papers" / UNSAFE / f"{PAPER}.lite.md"), str(repo / "papers" / UNSAFE / f"{UNSAFE}.lite.md"))


def test_generate_builds_no_task_for_a_folder_name_the_shell_would_misread(repo, capsys):
    make_unsafe_folder(repo)
    edit_card(repo, "doi: 10.0000/fixture.2099.001\n", "") if False else None
    card = repo / "papers" / UNSAFE / "card.md"
    card.write_text(card.read_text(encoding="utf-8").replace("doi: 10.0000/fixture.2099.001\n", "", 1), encoding="utf-8", newline="\n")
    assert any(e.kind == "card-field" and e.paper == UNSAFE for e in base_errors(repo))
    result = generate(repo, capsys)
    assert result["created"] == [] and listing(repo) == ["a.md", "b.md"]  # no task, whatever the failure
    assert len(result["issue filed"]) >= 1
    texts = [f.read_text(encoding="utf-8") for f in new_issues(repo)]
    assert any("No fix task was made" in x and "is not plain" in x for x in texts) and issue_errors(repo) == []
    assert generate(repo, capsys)["issue filed"] == []  # open: no second round


def test_check_paper_done_accepts_only_plain_folder_names():
    for bad in (UNSAFE, "x&echo hi", "a;b", "a b", "a|b", "$(x)", "a\"b", ""):
        with pytest.raises(ValueError):
            tasks.check_paper_done(bad)
    assert tasks.check_paper_done(PAPER) == f"literarthur check --paper {PAPER}"


def test_a_decided_issue_about_an_unsafe_folder_makes_an_issue_not_a_task(repo, capsys):
    make_unsafe_folder(repo)
    decided_issue(repo, "2026-03-01_move", "primary: pfas", paper=UNSAFE)
    result = generate(repo, capsys)
    assert not [n for n in result["created"] if n.startswith("issue-")]
    assert any("Cannot generate a task for issues/2026-03-01_move.md" in f.read_text(encoding="utf-8")
               for f in new_issues(repo) if f.name != "2026-03-01_move.md")


def test_two_unrelated_mechanical_kinds_in_one_paper_cannot_block_each_other(repo, capsys, monkeypatch):
    """The `done` gate is absolute for the paper: the one task fixes both kinds, so it can pass."""
    # the real `done` (`literarthur check --paper`): this repository's binary, which the launcher puts on PATH
    monkeypatch.setenv("LITERARTHUR_BIN", tasks.literarthur_bin())
    break_mechanical(repo)
    ((name),) = generate(repo, capsys)["created"]
    g(repo, "add", "-A")
    g(repo, "commit", "-q", "-m", "generated")

    def fix(wt):
        edit_card(wt, "tags: [bogus, flash,", "tags: [flash,")
        card = wt / CARD
        card.write_text(card.read_text(encoding="utf-8").replace("year: 2099\n", "year: 2099\ndoi: 10.0000/fixture.2099.001\n", 1),
                        encoding="utf-8", newline="\n")
        lite = wt / LITE
        lite.write_text(lite.read_text(encoding="utf-8").replace("Body tcxt of", "Body text of"), encoding="utf-8", newline="\n")

    def fake(task, cwd, *a, **k):  # no note: the task may write only the card and the lite text
        if task.name == name:
            fix(Path(cwd))
        return 0, "ok"

    monkeypatch.setattr(tasks, "run_agent", fake)
    assert tasks.run(repo, date=DATE) == 0
    wt = worktree(repo)
    assert status_of(wt / "tasks" / f"{name}.md") == "done", report_of(wt)


# ---- literarthur check --new -------------------------------------------------------
def add_paper_folder(repo, name="2099_Newauthor_added_paper"):
    """A second paper folder, absent from HEAD (a copy of the fixture paper under another name)."""
    shutil.copytree(repo / "papers" / PAPER, repo / "papers" / name)
    shutil.move(str(repo / "papers" / name / f"{PAPER}.lite.md"), str(repo / "papers" / name / f"{name}.lite.md"))
    return name


def run_check(repo, capsys, *args):
    """`literarthur check <args>` on the repo: (exit code, printed text). `capsys` is unused (the command
    prints in its own process); it stays for the callers' signature."""
    r = subprocess.run([tasks.literarthur_bin(), "--root", str(repo), "check", *args], capture_output=True,
                       encoding="utf-8")
    return r.returncode, r.stdout


def test_check_new_without_a_new_folder_fails(repo, capsys):
    rc, out = run_check(repo, capsys, "--new")
    assert rc == 1 and "no paper folder is new" in out
    assert run_check(repo, capsys, "--new=HEAD")[0] == 1


def test_check_new_reports_only_the_folders_absent_from_the_revision(repo, capsys):
    new = add_paper_folder(repo)
    edit_card(repo, "doi: 10.0000/fixture.2099.001\n", "")  # the old paper fails; it is not new
    new_card = repo / "papers" / new / "card.md"
    new_card.write_text(new_card.read_text(encoding="utf-8").replace("year: 2099\n", "", 1), encoding="utf-8", newline="\n")
    rc, out = run_check(repo, capsys, "--new")
    assert rc == 1 and "missing field 'year'" in out and new in out
    assert "missing field 'doi'" not in out and "1 problem(s) in 1 papers" in out  # the old paper's failure is not reported
    rc_full, full = run_check(repo, capsys)
    assert rc_full == 1 and "missing field 'doi'" in full and "missing field 'year'" in full  # default output: both


def test_check_new_revision_names_the_parent_of_a_committed_paper(repo, capsys):
    new = add_paper_folder(repo)
    g(repo, "add", "-A")
    g(repo, "commit", "-q", "-m", "added")
    assert run_check(repo, capsys, "--new")[0] == 1  # nothing is new since HEAD
    rc, out = run_check(repo, capsys, "--new=HEAD~1")
    assert "no paper folder is new" not in out  # the committed folder is the new one since HEAD~1
    assert run_check(repo, capsys, "--new=HEAD~1", "--paper", PAPER)[0] == 2  # the two cannot be combined
    assert run_check(repo, capsys, "--new=no-such-rev")[0] == 2


def test_the_ingestion_done_command_is_the_new_gate(repo, capsys, monkeypatch):
    monkeypatch.setitem(sys.modules, "pypdfium2", None)
    (repo / "papers" / "x.pdf").write_bytes(b"/Type /Page")
    ((name),) = generate(repo, capsys)["created"]
    fm, body = task_fields(repo, name)
    assert fm["done"] == [tasks.NEW_DONE] == ["literarthur check --new=HEAD~1"]
    assert "literarthur check --new" in body and "literarthur check`" not in body


def test_check_new_ignores_a_folder_left_with_only_ignored_files(repo, capsys):
    new = add_paper_folder(repo)
    g(repo, "add", "-A")
    g(repo, "commit", "-q", "-m", "added")
    leftover = repo / "papers" / "2024_X_leftover"
    (leftover / "not_to_use").mkdir(parents=True)
    (leftover / "not_to_use" / "x.pdf").write_bytes(b"%PDF")  # ignored, as a rejected ingestion leaves it
    with open(repo / ".git" / "info" / "exclude", "a", encoding="utf-8") as fh:
        fh.write("\n*.pdf\n")
    assert g(repo, "status", "--porcelain", "--", "papers/2024_X_leftover").strip() == ""
    rc, out = run_check(repo, capsys, "--new=HEAD~1")
    assert "2024_X_leftover" not in out and "no paper folder is new" not in out


# ---- backfill: records for a synthesis question ----------------------------------------

SECOND = "2099_Second_synthetic_paper"
PAGE = "synthesis/flash_test-question.md"
RECORDS = ("schema_version: 2\nrecords:\n  - id: Testauthor_2099#finding-1\n    type: finding\n    page: 2\n"
           "    statement: \"The fixture paper reports nothing.\"\n")


def add_second_paper(repo, with_records=False):
    """A second paper (key Second_2099), a copy of the fixture's, and a synthesis page citing both papers."""
    folder = repo / "papers" / SECOND
    shutil.copytree(repo / GEN_PAPER, folder)
    (folder / "corrections.yaml").unlink()
    (folder / f"{PAPER}.lite.md").rename(folder / f"{SECOND}.lite.md")
    card = (folder / "card.md").read_text(encoding="utf-8").replace("Testauthor_2099", "Second_2099")
    write(repo, f"papers/{SECOND}/card.md", card.replace("fixture.2099.001", "fixture.2099.002"))
    if with_records:
        write(repo, f"papers/{SECOND}/records.yaml", RECORDS.replace("Testauthor_2099", "Second_2099"))


def synthesis_page_text(*claims):
    return ('---\ntag: flash\nquestion: "Does the fixture\n  depend on dose rate?"\n---\n'.replace("\n  ", " ")
            + "\n# Page\n\n" + "\n".join(claims) + "\n")


def backfill(repo, capsys, *args):
    capsys.readouterr()
    rc = cli(repo, "backfill", *args)
    lines = capsys.readouterr().out.splitlines()
    out = {o: [line[len(o) + 1:].split(":")[0].strip() for line in lines if line.startswith(o + " ")] for o in OUTCOMES}
    return rc, out


def records_name(folder):
    return f"records-{tasks.slugify(folder)[:40]}-{tasks.short_hash(folder)}"


def test_cited_keys_skips_code_and_repeats():
    text = "A [@One_2020#finding-1]. B [@Two_2021, card]. `[@Code_2022]` again [@One_2020, PDF p. 3]\n```\n[@Fenced_2023]\n```\n"
    assert tasks.cited_keys(text) == ["One_2020", "Two_2021"]


def test_backfill_makes_one_task_per_cited_paper_without_records(repo, capsys):
    add_second_paper(repo, with_records=True)
    write(repo, PAGE, synthesis_page_text("Claim [@Testauthor_2099, card].", "Another [@Second_2099#finding-1, unverified].",
                                          "Again [@Testauthor_2099, PDF p. 2].", "Ghost [@Missing_1999, card]."))
    rc, out = backfill(repo, capsys, "flash_test-question")
    name = records_name(PAPER)
    assert rc == 0 and out["created"] == [name]
    assert sorted(out["skipped"]) == sorted([records_name(SECOND), "Missing_1999"])  # has records; no such paper
    fm, body = task_fields(repo, name)
    assert fm == {"status": "queued", "paper": PAPER, "allowed": [f"{GEN_PAPER}/records.yaml"],
                  "done": [f"literarthur records validate {GEN_PAPER}/records.yaml",
                           f"literarthur check --paper {PAPER}"], "ocr_pages": "0"}
    assert "Does the fixture depend on dose rate?" in body and "synthesis/flash_test-question.md" in body
    assert "key `Testauthor_2099`" in body and "Never set or change `verified`" in body
    assert tasks.task_errors(repo) == []
    task = tasks.Task(repo, repo / "tasks" / f"{name}.md")
    rules = tasks.allowed_tools(task)
    assert f"Edit({GEN_PAPER}/records.yaml)" in rules and tasks.OCR_RULE not in rules and not task.web
    assert "Bash(literarthur build db)" not in rules and not any("build db" in r for r in rules)
    assert backfill(repo, capsys, "flash_test-question")[1]["exists"] == [name]  # a rerun makes nothing new
    assert listing(repo) == sorted(["a.md", "b.md", f"{name}.md"])


def test_backfill_takes_a_question_with_named_papers_and_refuses_without(repo, capsys):
    add_second_paper(repo)
    rc, out = backfill(repo, capsys, "How does X depend on Y?", "--paper", "Second_2099", "--paper", SECOND, "--paper", "Nobody_1")
    assert rc == 0 and out["created"] == [records_name(SECOND)] and out["skipped"] == ["Nobody_1"]
    _, body = task_fields(repo, records_name(SECOND))
    assert "> How does X depend on Y?" in body and "synthesis page" not in body
    assert backfill(repo, capsys, "How does X depend on Y?")[0] == 2
    assert backfill(repo, capsys, PAGE)[0] == 2  # not an existing page: read as a question, no paper named


def test_backfill_adds_named_papers_to_a_page_and_skips_papers_with_records(repo, capsys):
    add_second_paper(repo)
    write(repo, f"{GEN_PAPER}/records.yaml", RECORDS)
    write(repo, PAGE, synthesis_page_text("Claim [@Testauthor_2099#finding-1, unverified]."))
    rc, out = backfill(repo, capsys, PAGE, "--paper", SECOND)
    assert rc == 0 and out["created"] == [records_name(SECOND)] and out["skipped"] == [records_name(PAPER)]
    assert (repo / PAGE).is_file() and backfill(repo, capsys, str(repo / PAGE), "--paper", SECOND)[1]["exists"] == [records_name(SECOND)]


def test_backfill_files_an_issue_for_a_folder_name_the_shell_would_misread(repo, capsys):
    odd = repo / "papers" / "Odd & Name 2099"
    shutil.copytree(repo / GEN_PAPER, odd)
    card = (odd / "card.md").read_text(encoding="utf-8").replace("Testauthor_2099", "Odd_2099")
    write(repo, "papers/Odd & Name 2099/card.md", card)
    rc, out = backfill(repo, capsys, "A question?", "--paper", "Odd_2099")
    assert rc == 0 and out["issue filed"] and out["created"] == []
    assert not any(f.startswith("records-") for f in listing(repo))


def test_regenerate_writes_the_records_database_only_once_the_base_has_records(repo):
    tasks.regenerate(repo)
    assert not (repo / "records.sql").exists() and not (repo / "records.sqlite").exists()
    write(repo, f"{GEN_PAPER}/records.yaml", RECORDS)
    tasks.regenerate(repo)
    assert "Testauthor_2099#finding-1" in (repo / "records.sql").read_text(encoding="utf-8")
    assert (repo / "records.sqlite").is_file()
    write(repo, f"{GEN_PAPER}/records.yaml", "not: valid\n")
    before = (repo / "records.sql").read_bytes()
    tasks.regenerate(repo)  # the check reports the bad file; the database is left alone
    assert (repo / "records.sql").read_bytes() == before


def test_a_records_task_runs_through_the_launcher_and_the_database_follows(repo, capsys, monkeypatch):
    for name in ("a", "b"):
        (repo / "tasks" / f"{name}.md").unlink()
    write(repo, PAGE, synthesis_page_text("Claim [@Testauthor_2099, card]."))
    assert backfill(repo, capsys, PAGE)[0] == 0
    name = records_name(PAPER)
    task_file = repo / "tasks" / f"{name}.md"  # the fixture's card is incomplete on purpose: keep only the records.yaml check
    task_file.write_text(task_file.read_text(encoding="utf-8").replace(f", literarthur check --paper {PAPER}", ""),
                         encoding="utf-8", newline="\n")
    g(repo, "add", "-A")
    g(repo, "commit", "-q", "-m", "generated")
    monkeypatch.setattr(tasks, "run_agent", lambda task, cwd, *a, **k: (write(cwd, f"{GEN_PAPER}/records.yaml", RECORDS), (0, "ok"))[1])
    monkeypatch.setattr(tasks, "check_errors", lambda wt: [e for e in base_errors(wt) if "synthesis" not in e.kind])
    assert tasks.run(repo, date=DATE) == 0
    wt = worktree(repo)
    rows = [line for line in report_of(wt).splitlines() if line.startswith(f"| {name}")]
    assert len(rows) == 1 and "| done |" in rows[0], rows
    committed = g(wt, "show", "--name-only", "--format=", "HEAD~1").split()
    assert {f"{GEN_PAPER}/records.yaml", "records.sql", "records.sqlite"} <= set(committed)


# ---- correction pass 1: the database and `verified` ------------------------------------

VERIFIED = RECORDS + "    verified: {date: 2026-11-24, page: 2}\n"


def one_records_task(repo, capsys, monkeypatch, agent_writes):
    """Commit one backfill task for the fixture paper and run it with an agent that calls `agent_writes(cwd)`."""
    for name in ("a", "b"):
        (repo / "tasks" / f"{name}.md").unlink()
    write(repo, PAGE, synthesis_page_text("Claim [@Testauthor_2099, card]."))
    assert backfill(repo, capsys, PAGE)[0] == 0
    name = records_name(PAPER)
    task_file = repo / "tasks" / f"{name}.md"
    task_file.write_text(task_file.read_text(encoding="utf-8").replace(
        f"done: [literarthur records validate {GEN_PAPER}/records.yaml, literarthur check --paper {PAPER}]",
        "done: [python -c pass]"), encoding="utf-8", newline="\n")  # the guardrail is under test
    g(repo, "add", "-A")
    g(repo, "commit", "-q", "-m", "generated")

    def fake(task, cwd, *a, **k):
        agent_writes(Path(cwd))
        return 0, "ok"

    monkeypatch.setattr(tasks, "run_agent", fake)
    assert tasks.run(repo, date=DATE) == 0
    rows = [line for line in report_of(worktree(repo)).splitlines() if line.startswith(f"| {name}")]
    assert len(rows) == 1
    return rows[0]


def test_a_records_task_that_marks_a_record_verified_fails(repo, capsys, monkeypatch):
    row = one_records_task(repo, capsys, monkeypatch, lambda cwd: write(cwd, f"{GEN_PAPER}/records.yaml", VERIFIED))
    assert "| failed |" in row and "verified" in row and "Testauthor_2099#finding-1" in row


def test_a_task_may_leave_an_earlier_verified_record_alone(repo, monkeypatch):
    write(repo, f"{GEN_PAPER}/records.yaml", VERIFIED)
    text = task_text().replace("allowed: [notes/*.md,", f"allowed: [{GEN_PAPER}/records.yaml, notes/*.md,")
    write(repo, "tasks/a.md", text)
    (repo / "tasks" / "b.md").unlink()
    g(repo, "add", "-A")
    g(repo, "commit", "-q", "-m", "a record verified by the user")

    def fake(task, cwd, *a, **k):  # an edit that keeps the mark, and adds an unverified record
        write(cwd, f"{GEN_PAPER}/records.yaml", VERIFIED + RECORDS.split("records:\n")[1].replace("-1", "-2"))
        return 0, "ok"

    monkeypatch.setattr(tasks, "run_agent", fake)
    assert tasks.run(repo, date=DATE) == 0
    row = [line for line in report_of(worktree(repo)).splitlines() if line.startswith("| a |")][0]
    assert "| done |" in row, row  # the mark was already at HEAD~1: not the task's doing


def test_a_task_that_edits_a_verified_record_fails(repo, monkeypatch):
    write(repo, f"{GEN_PAPER}/records.yaml", VERIFIED)
    text = task_text().replace("allowed: [notes/*.md,", f"allowed: [{GEN_PAPER}/records.yaml, notes/*.md,")
    write(repo, "tasks/a.md", text)
    (repo / "tasks" / "b.md").unlink()
    g(repo, "add", "-A")
    g(repo, "commit", "-q", "-m", "a record verified by the user")

    def fake(task, cwd, *a, **k):  # the statement changes, the verified line stays
        write(cwd, f"{GEN_PAPER}/records.yaml", VERIFIED.replace("reports nothing", "reports something"))
        return 0, "ok"

    monkeypatch.setattr(tasks, "run_agent", fake)
    tasks.run(repo, date=DATE)
    row = [line for line in report_of(worktree(repo)).splitlines() if line.startswith("| a |")][0]
    assert "| failed |" in row and "verified" in row, row


def test_the_database_is_never_what_the_agent_wrote(repo, capsys, monkeypatch):
    add_second_paper(repo)
    write(repo, f"papers/{SECOND}/records.yaml", "not: valid\n")  # regenerate cannot rebuild the database
    g(repo, "add", "-A")
    g(repo, "commit", "-q", "-m", "an invalid records.yaml")

    def tamper(cwd):
        write(cwd, f"{GEN_PAPER}/records.yaml", RECORDS)
        write(cwd, "records.sql", "-- forged\n")
        (cwd / "records.sqlite").write_bytes(b"forged")

    one_records_task(repo, capsys, monkeypatch, tamper)
    wt = worktree(repo)
    assert not (wt / "records.sql").exists() and not (wt / "records.sqlite").exists()  # HEAD had none; nothing forged stays


def test_restore_generated_puts_head_back_and_removes_what_head_lacks(repo):
    write(repo, "records.sql", "-- head\n")
    g(repo, "add", "-A")
    g(repo, "commit", "-q", "-m", "db")
    write(repo, "records.sql", "-- changed\n")
    (repo / "records.sqlite").write_bytes(b"new")
    tasks.restore_generated(repo)
    assert (repo / "records.sql").read_text(encoding="utf-8") == "-- head\n" and not (repo / "records.sqlite").exists()


def test_agent_prompt_lists_shell_commands_and_issue_form(repo):
    task = tasks.load_tasks(repo)[0]
    task.batch_date = "2000-01-01"
    notes = tasks.agent_command(task)[-1]
    assert "literarthur check" in notes and "literarthur build index" in notes
    assert "that one command only" in notes and "always run literarthur check" in notes
    assert "issues/2000-01-01_SLUG.md" in notes and f"task: {task.name}" in notes
    assert not any(c in notes for c in '"%<>|&\n')  # one plain line through the .cmd shim


def test_run_logs_progress_per_task_and_a_summary(repo, agent, capsys):
    assert tasks.run(repo, ocr_cap=0, date=DATE) == 0
    out = capsys.readouterr().out.splitlines()
    assert out[0].startswith(f"batch batch/{DATE}: 2 queued task(s), OCR cap 0;")
    assert "[1/2]" in out[1] and "start a" in out[1] and "a.log" in out[1]
    assert out[2].startswith("[1/2] done    a (") and "[2/2]" in out[3] and "start b" in out[3]
    assert "batch finished in" in out[-2] and "2 done" in out[-2]


def test_duration_format():
    assert tasks.duration(65) == "1m05s" and tasks.duration(3725) == "1h02m05s"


# ---- the base's files as tasks.py reads them, and the check it runs -----------------------

def test_tag_table_keeps_file_order_and_descriptions(tmp_path):
    # moved from test_check.py: tasks.py has its own reader of tags.toml (check.py is gone)
    (tmp_path / "tags.toml").write_text('[tags]\nzeta = "last letter"\nalpha = ""\n', encoding="utf-8")
    assert list(tasks.load_tag_table(tmp_path).items()) == [("zeta", "last letter"), ("alpha", "")]


def test_list_items_keep_inner_quotes():
    # moved from test_check.py: tasks.py has its own frontmatter reader (check.py is gone)
    fm = tasks.parse_frontmatter('---\ndone: [python -c "raise SystemExit(3)", "quoted", \'single\']\n---\n')
    assert fm["done"] == ['python -c "raise SystemExit(3)"', "quoted", "single"]


def test_check_errors_rebuild_failures_with_paper_and_kind(repo):
    break_the_card(repo)
    errors = real_check_errors(repo)
    doi = next(e for e in errors if "missing field 'doi'" in e)
    assert isinstance(doi, str) and (doi.paper, doi.kind) == (PAPER, tasks.KIND_CARD_FIELD)
    assert any(e.paper is None and e.kind == "generated" for e in errors)


@pytest.mark.parametrize("binary", ["missing", "not-literarthur"])
def test_a_check_that_cannot_run_is_a_tooling_error_and_files_nothing(repo, capsys, monkeypatch, binary):
    break_the_card(repo)
    monkeypatch.setenv("LITERARTHUR_BIN", str(repo / "no-such-literarthur") if binary == "missing" else sys.executable)
    with pytest.raises(RuntimeError, match="install.ps1"):
        real_check_errors(repo)
    monkeypatch.setattr(tasks, "check_errors", real_check_errors)
    capsys.readouterr()
    assert cli(repo, "generate") == 0
    out, err = capsys.readouterr()
    assert "warning: no task or issue from the check" in err and "install.ps1" in err
    assert "issue filed" not in out and new_issues(repo) == [] and listing(repo) == ["a.md", "b.md"]
