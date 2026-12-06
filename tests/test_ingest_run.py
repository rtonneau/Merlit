"""The Dashboard's Ingest run launcher (tools/base/ingest.py), with a fake agent."""
import importlib.util
import json
import os
import sys
from pathlib import Path

import pytest

TOOLS = Path(__file__).resolve().parent.parent / "tools" / "base"
sys.path.insert(0, str(TOOLS))
spec = importlib.util.spec_from_file_location("ingest", TOOLS / "ingest.py")
ingest = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ingest)


@pytest.fixture
def repo(tmp_path):
    (tmp_path / "papers" / "2020_Old_paper").mkdir(parents=True)
    for name in ("a.pdf", "b.pdf", "c.pdf"):
        (tmp_path / "papers" / name).write_bytes(b"%PDF-1.4")
    (tmp_path / "papers" / "2020_Old_paper" / "si.pdf").write_bytes(b"%PDF-1.4")
    return tmp_path


@pytest.fixture
def no_final(monkeypatch):
    calls = []
    monkeypatch.setattr(ingest, "final_steps", lambda root: calls.append(root) or {"ok": True, "output": "OK"})
    return calls


def read(path):
    return json.loads(Path(path).read_text(encoding="utf-8"))


def test_new_status_lists_papers_and_supplements(repo):
    path = ingest.new_status(repo, ["papers/a.pdf", "papers/2020_Old_paper/si.pdf"], budget=2, stamp="t")
    data = read(path)
    assert path.name == "ingest-t.json"
    assert [(e["pdf"], e["kind"], e["target"], e["state"]) for e in data["entries"]] == [
        ("papers/a.pdf", "paper", None, "queued"),
        ("papers/2020_Old_paper/si.pdf", "si", "2020_Old_paper", "queued")]
    assert data["budget"] == 2 and data["final"] is None


@pytest.mark.parametrize("bad", ["INDEX.md", "papers/missing.pdf", "papers/x/y/z.pdf"])
def test_new_status_refuses_other_files(repo, bad):
    (repo / "INDEX.md").write_text("x")
    with pytest.raises(ValueError):
        ingest.new_status(repo, [bad])


def test_run_records_done_duplicate_and_failed(repo, monkeypatch, no_final):
    status = ingest.new_status(repo, ["papers/a.pdf", "papers/b.pdf", "papers/c.pdf"], stamp="t")

    def fake(job, root, log, claude, budget, timeout):
        i = int(job.name.rsplit("-", 1)[1]) - 1
        assert read(status)["entries"][i]["state"] == "processing"
        assert budget == 4
        if i == 0:  # converted and carded
            (root / "papers" / "2024_New_a").mkdir()
            (root / "papers" / "2024_New_a" / "card.md").write_text("---\n---\n")
            ingest.mark(status, i, step="card", folder="2024_New_a")
            return 0, "ok"
        if i == 1:
            ingest.mark(status, i, state="duplicate", error="duplicate of 2020_Old_paper")
            return 0, ""
        return 3, "mistral said no"

    monkeypatch.setattr(ingest, "run_agent", fake)
    assert ingest.run(repo, status, budget=4) == 0
    data = read(status)
    assert [e["state"] for e in data["entries"]] == ["done", "duplicate", "failed"]
    assert "agent exit 3" in data["entries"][2]["error"] and "mistral said no" in data["entries"][2]["error"]
    assert data["final"] == {"ok": True, "output": "OK"} and len(no_final) == 1
    assert data["pid"] == os.getpid()
    assert not (repo / ingest.STATE_DIR / ingest.LOCK_NAME).exists()


def test_run_without_a_done_entry_skips_the_final_steps(repo, monkeypatch, no_final):
    status = ingest.new_status(repo, ["papers/a.pdf"], stamp="t")
    monkeypatch.setattr(ingest, "run_agent", lambda *a: (0, ""))  # exit 0 but no card: failed
    ingest.run(repo, status)
    data = read(status)
    assert data["entries"][0]["state"] == "failed" and not no_final and data["final"]["ok"] is False


def test_a_live_lock_refuses_and_a_stale_one_is_taken(repo, monkeypatch, no_final, capsys):
    status = ingest.new_status(repo, ["papers/a.pdf"], stamp="t")
    lock = repo / ingest.STATE_DIR / ingest.LOCK_NAME
    lock.write_text("4242")
    monkeypatch.setattr(ingest, "run_agent", lambda *a: (0, ""))
    monkeypatch.setattr(ingest, "pid_alive", lambda pid: True)
    assert ingest.run(repo, status) == 1
    assert "4242" in capsys.readouterr().out and lock.read_text() == "4242"
    monkeypatch.setattr(ingest, "pid_alive", lambda pid: False)
    assert ingest.run(repo, status) == 0
    assert not lock.exists()


def test_pid_alive_of_this_process_and_of_none():
    assert ingest.pid_alive(os.getpid())
    assert not ingest.pid_alive(0)


def test_mark_rejects_bad_index_and_state(repo):
    status = ingest.new_status(repo, ["papers/a.pdf"], stamp="t")
    with pytest.raises(ValueError):
        ingest.mark(status, 5, step="x")
    with pytest.raises(ValueError):
        ingest.mark(status, 0, state="nope")


def test_agent_command_is_scoped(repo):
    status = ingest.new_status(repo, ["papers/a.pdf"], stamp="t")
    job = ingest.Job(repo, status, 0, read(status)["entries"][0])
    cmd = ingest.agent_command(job, "claude", 3)
    assert cmd[cmd.index("--max-budget-usd") + 1] == "3"
    assert cmd[cmd.index("--permission-mode") + 1] == "dontAsk"
    allowed = cmd[cmd.index("--allowedTools") + 1]
    assert "Bash(python tools/base/ingest.py mark *)" in allowed and "Edit(papers/**)" in allowed
    assert "papers/a.pdf" in job.body and "index 0" in job.body
    rules = allowed.split(",")
    for name in ("work", "search", "bibtex"):
        assert f"Bash(literarthur crossref {name} *)" in rules
    assert "WebFetch(domain:doi.org)" in rules and "WebFetch(domain:api.crossref.org)" not in rules
    notes = cmd[cmd.index("--append-system-prompt") + 1]
    assert "literarthur crossref bibtex *" in notes


def test_the_skill_runs_crossref_as_the_rules_allow():
    """Every `literarthur crossref` command the skill tells the agent to run matches an allowed rule, and the skill
    no longer sends agents to api.crossref.org."""
    skill = (TOOLS.parents[1] / ingest.SKILL).read_text(encoding="utf-8")
    prefixes = [r[len("Bash("):-len("*)")] for r in ingest.BASH_RULES if "literarthur crossref" in r]
    assert len(prefixes) == 3
    for prefix in prefixes:
        assert prefix in skill, prefix
    assert "api.crossref.org" not in skill


def test_store_never_overwrites_and_duplicate_moves_out(repo, monkeypatch, tmp_path):
    d = repo / "papers" / "2024_New_a"
    (d / "not_to_use").mkdir(parents=True)
    (d / "assets").mkdir()
    (d / "not_to_use" / "2024_New_a.pdf").write_bytes(b"pdf")
    (d / "assets" / "ocr.json").write_text("{}")
    store_root = tmp_path / "store"
    monkeypatch.setattr(ingest.settings_mod, "pdf_store_or_none", lambda root: store_root)
    assert len(ingest.store(repo, "2024_New_a")) == 2
    assert (store_root / "papers/2024_New_a/not_to_use/2024_New_a.pdf").is_file()
    assert not (d / "not_to_use" / "2024_New_a.pdf").exists()
    assert (store_root / "papers/2024_New_a/assets/ocr.json").is_file() and (d / "assets/ocr.json").is_file()
    (d / "not_to_use" / "2024_New_a.pdf").write_bytes(b"again")
    assert any("conflict" in line for line in ingest.store(repo, "2024_New_a"))
    assert (d / "not_to_use" / "2024_New_a.pdf").is_file()
    assert ingest.duplicate(repo, "2024_New_a") == repo / ".scratch/duplicates/2024_New_a"
    assert not d.exists()


def test_scan_json(repo, capsys):
    skill = TOOLS.parent.parent / ".claude" / "skills" / "ingest-papers" / "scan.py"
    sp = importlib.util.spec_from_file_location("scan", skill)
    scan = importlib.util.module_from_spec(sp)
    sp.loader.exec_module(scan)
    assert scan.main(["--root", str(repo), "--json"]) == 0
    data = json.loads(capsys.readouterr().out)
    assert [r["pdf"] for r in data["papers"]] == ["papers/a.pdf", "papers/b.pdf", "papers/c.pdf"]
    assert [r["folder"] for r in data["supplements"]] == ["2020_Old_paper"]
    assert set(data["papers"][0]) == {"pdf", "folder", "name", "pages", "mib", "usd", "note", "duplicates"}
