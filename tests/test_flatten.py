import hashlib
import importlib.util
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

TESTS = Path(__file__).resolve().parent
BASE_TOOLS = TESTS.parent / "tools" / "base"


def load(name, filename):
    spec = importlib.util.spec_from_file_location(name, BASE_TOOLS / filename)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


check = load("check", "check.py")
build = load("build", "build.py")
flatten = load("flatten", "flatten.py")
settings = flatten.settings


def set_store(root, store):
    """Write the machine settings of a test repo root with its pdf_store (None: no file)."""
    path = settings.settings_path(root)
    if store is None:
        path.unlink(missing_ok=True)
        return
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(f"pdf_store = '{Path(store).as_posix()}'\n", encoding="utf-8")
hooks = load("install_hooks", "install-hooks.py")

FIXTURE = TESTS / "fixture"
PAPER_A = "2099_Testauthor_synthetic_paper"
PAPER_B = "2098_Otherauthor_second_paper"
GIT = shutil.which("git")


def tree(base):
    """Every file under base as {relative posix path: sha1}, empty dirs as 'dir/'."""
    out = {}
    for p in sorted(Path(base).rglob("*")):
        rel = p.relative_to(base).as_posix()
        if p.is_dir():
            out[rel + "/"] = ""
        else:
            out[rel] = hashlib.sha1(p.read_bytes()).hexdigest()
    return out


def make_paper(folder, key, year, topic):
    src = FIXTURE / "papers" / PAPER_A
    shutil.copytree(src, folder)
    (folder / f"{PAPER_A}.lite.md").rename(folder / f"{folder.name}.lite.md")
    (folder / f"{PAPER_A}.si.lite.md").rename(folder / f"{folder.name}.si.lite.md")
    card = folder / "card.md"
    text = card.read_text(encoding="utf-8")
    text = text.replace("key: Testauthor_2099", f"key: {key}").replace("year: 2099", f"year: {year}")
    text = text.replace("topic: UHDR", f"topic: {topic}")
    text = text.replace("doi: 10.0000/fixture.2099.001", f"doi: 10.0000/fixture.{year}.002")
    card.write_bytes(text.encode("utf-8"))


@pytest.fixture
def legacy(tmp_path):
    """A pre-flatten base (UHDR/ and PFAS/ topic folders) and a mirrored fake store."""
    base = tmp_path / "base"
    base.mkdir()
    shutil.copy(FIXTURE / "tags.toml", base / "tags.toml")
    (base / "UHDR").mkdir()
    (base / "PFAS").mkdir()
    shutil.copytree(FIXTURE / "papers" / PAPER_A, base / "UHDR" / PAPER_A)
    make_paper(base / "PFAS" / PAPER_B, "Otherauthor_2098", "2098", "PFAS")
    (base / "UHDR" / "INDEX.md").write_text("# UHDR index\n", encoding="utf-8")
    (base / "PFAS" / "INDEX.md").write_text("# PFAS index\n", encoding="utf-8")
    store = tmp_path / "store"
    for topic, folder in (("UHDR", PAPER_A), ("PFAS", PAPER_B)):
        nt = store / topic / folder / "not_to_use"
        nt.mkdir(parents=True)
        (nt / f"{folder}.pdf").write_bytes(b"%PDF-" + folder.encode())
        assets = store / topic / folder / "assets"
        assets.mkdir()
        (assets / "ocr.json").write_text('{"pages": []}', encoding="utf-8")
    return base, store


def run(*argv):
    return flatten.main([str(a) for a in argv])


def args(base, store, *extra):
    return ["--root", base, "--store", store, *extra]


def test_dry_run_lists_every_move_and_changes_nothing(legacy, tmp_path, capsys):
    base, store = legacy
    before = (tree(base), tree(store))
    assert run(*args(base, store, "--dry-run")) == 0
    out = capsys.readouterr().out
    assert (tree(base), tree(store)) == before
    for topic, folder in (("UHDR", PAPER_A), ("PFAS", PAPER_B)):
        assert f"repo  {topic}/{folder} -> papers/{folder}" in out
        assert f"store <pdf_store>/{topic}/{folder} -> <pdf_store>/papers/{folder}" in out
    assert "UHDR/INDEX.md" in out and "nothing changed" in out
    assert str(store) not in out
    assert not list(base.rglob("flatten-manifest*"))


def test_flatten_moves_repo_and_store_and_writes_manifest(legacy, tmp_path):
    base, store = legacy
    manifest = tmp_path / "m.json"
    before_papers = {
        PAPER_A: tree(base / "UHDR" / PAPER_A),
        PAPER_B: tree(base / "PFAS" / PAPER_B),
    }
    before_store = {
        PAPER_A: tree(store / "UHDR" / PAPER_A),
        PAPER_B: tree(store / "PFAS" / PAPER_B),
    }
    assert run(*args(base, store, "--manifest", manifest)) == 0

    assert not (base / "UHDR").exists() and not (base / "PFAS").exists()
    assert not (store / "UHDR").exists() and not (store / "PFAS").exists()
    for folder in (PAPER_A, PAPER_B):
        assert tree(base / "papers" / folder) == before_papers[folder]
        assert tree(store / "papers" / folder) == before_store[folder]

    index = (base / "INDEX.md").read_text(encoding="utf-8")
    assert "[@Testauthor_2099]" in index and "[@Otherauthor_2098]" in index
    assert index.index("Otherauthor_2098") < index.index("Testauthor_2099")  # sorted by year
    assert f"(papers/{PAPER_A}/card.md)" in index

    data = json.loads(manifest.read_text(encoding="utf-8"))
    moves = {(m["kind"], m["src"], m["dst"]) for m in data["moves"]}
    assert moves == {
        ("repo", f"UHDR/{PAPER_A}", f"papers/{PAPER_A}"),
        ("repo", f"PFAS/{PAPER_B}", f"papers/{PAPER_B}"),
        ("store", f"UHDR/{PAPER_A}", f"papers/{PAPER_A}"),
        ("store", f"PFAS/{PAPER_B}", f"papers/{PAPER_B}"),
    }
    assert str(store) not in manifest.read_text(encoding="utf-8")

    errors, n = check.check(base)
    assert len(errors) == 2  # interim INDEX.md and missing library.bib: not generated yet
    build.write(base / "INDEX.md", build.index_text(base))
    build.write(base / "library.bib", build.bib_text(base))
    errors, n = check.check(base)
    assert errors == [] and n == 2


def test_reverse_restores_the_store_exactly(legacy, tmp_path, capsys):
    base, store = legacy
    store_before = tree(store)
    manifest = tmp_path / "m.json"
    assert run(*args(base, store, "--manifest", manifest)) == 0
    assert tree(store) != store_before
    repo_after = tree(base)

    assert run("--store", store, "--reverse", manifest, "--dry-run") == 0
    assert "reversed" in capsys.readouterr().out
    assert tree(base) == repo_after and tree(store) != store_before  # dry-run moved nothing

    assert run("--store", store, "--reverse", manifest) == 0
    assert tree(store) == store_before
    assert tree(base) == repo_after  # repo moves are undone with git, not here


def test_flatten_twice_has_nothing_left_to_move(legacy, tmp_path, capsys):
    base, store = legacy
    assert run(*args(base, store, "--manifest", tmp_path / "m.json")) == 0
    snapshot = (tree(base), tree(store))
    capsys.readouterr()
    second = tmp_path / "second.json"
    assert run(*args(base, store, "--manifest", second)) == 0
    assert "nothing to move" in capsys.readouterr().out
    assert (tree(base), tree(store)) == snapshot
    assert not second.exists()


def test_skip_store_then_store_only_run(legacy, tmp_path):
    base, store = legacy
    store_before = tree(store)
    repo_manifest, store_manifest = tmp_path / "repo.json", tmp_path / "store.json"
    assert run(*args(base, store, "--skip-store", "--manifest", repo_manifest)) == 0
    assert tree(store) == store_before
    assert (base / "papers" / PAPER_A).is_dir()
    kinds = {m["kind"] for m in json.loads(repo_manifest.read_text(encoding="utf-8"))["moves"]}
    assert kinds == {"repo"}

    assert run(*args(base, store, "--manifest", store_manifest)) == 0  # repo already flat
    kinds = {m["kind"] for m in json.loads(store_manifest.read_text(encoding="utf-8"))["moves"]}
    assert kinds == {"store"}
    assert (store / "papers" / PAPER_B / "not_to_use" / f"{PAPER_B}.pdf").is_file()


def test_conflict_stops_before_any_move(legacy, tmp_path, capsys):
    base, store = legacy
    (store / "papers" / PAPER_A).mkdir(parents=True)
    before = (tree(base), tree(store))
    assert run(*args(base, store, "--manifest", tmp_path / "m.json")) == 1
    assert (tree(base), tree(store)) == before
    err = capsys.readouterr().err
    assert PAPER_A in err and "nothing moved" in err
    assert str(store) not in err


def test_failed_move_is_rolled_back(legacy, tmp_path, monkeypatch, capsys):
    base, store = legacy
    before = (tree(base), tree(store))
    real_rename = flatten.rename

    def locked(src, dst):  # a store folder another process holds open
        if Path(src) == store / "PFAS" / PAPER_B:
            raise PermissionError(13, "Access is denied")
        real_rename(src, dst)

    monkeypatch.setattr(flatten, "rename", locked)
    monkeypatch.setattr(flatten, "RETRY_WAIT", 0)
    manifest = tmp_path / "m.json"
    assert run(*args(base, store, "--manifest", manifest)) == 1
    err = capsys.readouterr().err
    assert "Access is denied" in err and "undone" in err
    assert f"<pdf_store>/PFAS/{PAPER_B}" in err and str(store) not in err
    assert (tree(base), tree(store)) == before  # repo and store moves all went back
    assert not manifest.exists()


def test_same_folder_name_in_two_topics_is_a_conflict(legacy, tmp_path, capsys):
    base, store = legacy
    shutil.copytree(base / "UHDR" / PAPER_A, base / "PFAS" / PAPER_A)
    assert run(*args(base, store, "--skip-store", "--manifest", tmp_path / "m.json")) == 1
    assert "both map to" in capsys.readouterr().err
    assert (base / "UHDR" / PAPER_A).is_dir()


def test_loose_file_stays_and_keeps_the_topic_folder(legacy, tmp_path, capsys):
    base, store = legacy
    (base / "UHDR" / "loose.pdf").write_bytes(b"%PDF-loose")
    assert run(*args(base, store, "--skip-store", "--manifest", tmp_path / "m.json")) == 0
    assert (base / "UHDR" / "loose.pdf").is_file()
    assert not (base / "PFAS").exists()
    assert "leaving UHDR/loose.pdf in place" in capsys.readouterr().out


def test_missing_store_setting_is_a_usage_error(legacy, monkeypatch, capsys):
    base, _store = legacy
    assert run("--root", base, "--dry-run") == 2
    assert "pdf_store" in capsys.readouterr().err
    assert (base / "UHDR").is_dir()
    assert run("--root", base, "--dry-run", "--skip-store") == 0  # repo only needs no store


def test_store_taken_from_the_machine_settings(legacy, monkeypatch, capsys):
    base, store = legacy
    set_store(base, store)
    assert run("--root", base, "--dry-run") == 0
    out = capsys.readouterr().out
    assert "<pdf_store>/UHDR/" in out and str(store) not in out


@pytest.mark.skipif(GIT is None, reason="git not available")
def test_repo_move_uses_git_mv_and_carries_untracked_files(legacy, tmp_path):
    base, store = legacy

    def git(*a):
        return subprocess.run([GIT, "-C", str(base), *a], capture_output=True, text=True, check=True).stdout

    git("init", "-q")
    (base / ".gitignore").write_text("*.pdf\n", encoding="utf-8")
    pdf = base / "UHDR" / PAPER_A / "not_to_use" / f"{PAPER_A}.pdf"
    pdf.parent.mkdir()
    pdf.write_bytes(b"%PDF-ignored")  # ignored by git: not tracked, must still move
    git("add", "-A")
    git("-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "commit", "-q", "-m", "legacy")
    assert git("ls-files", "UHDR", "PFAS").strip()

    assert run(*args(base, store, "--skip-store", "--manifest", tmp_path / "m.json")) == 0

    assert git("ls-files", "UHDR", "PFAS").strip() == ""
    status = git("diff", "--cached", "--name-status")
    assert f"R100\tUHDR/{PAPER_A}/card.md\tpapers/{PAPER_A}/card.md" in status.replace("\r", "") \
        or f"papers/{PAPER_A}/card.md" in status
    assert (base / "papers" / PAPER_A / "not_to_use" / f"{PAPER_A}.pdf").read_bytes() == b"%PDF-ignored"
    assert not (base / "UHDR").exists()
    assert (base / "INDEX.md").is_file()


# --- install-hooks.py ---------------------------------------------------


@pytest.mark.skipif(GIT is None, reason="git not available")
def test_install_hook_writes_marked_executable_hook(tmp_path):
    subprocess.run([GIT, "-C", str(tmp_path), "init", "-q"], check=True)
    path = hooks.install(tmp_path)
    assert path.name == "pre-commit" and path.parent.name == "hooks" and path.is_file()
    text = path.read_text(encoding="utf-8")
    assert hooks.MARKER in text and "tools/base/check.py" in text
    assert "\r" not in text
    assert hooks.install(tmp_path) == path  # re-running replaces our own hook


@pytest.mark.skipif(GIT is None, reason="git not available")
def test_install_hook_refuses_a_foreign_hook_without_force(tmp_path):
    subprocess.run([GIT, "-C", str(tmp_path), "init", "-q"], check=True)
    foreign = tmp_path / ".git" / "hooks" / "pre-commit"
    foreign.parent.mkdir(exist_ok=True)
    foreign.write_text("#!/bin/sh\necho mine\n", encoding="utf-8")
    with pytest.raises(SystemExit):
        hooks.install(tmp_path)
    assert "echo mine" in foreign.read_text(encoding="utf-8")
    hooks.install(tmp_path, force=True)
    assert hooks.MARKER in foreign.read_text(encoding="utf-8")


@pytest.mark.skipif(GIT is None or shutil.which("python") is None, reason="git or python not on PATH")
def test_hook_blocks_a_commit_that_breaks_the_base(tmp_path):
    repo = tmp_path / "repo"
    shutil.copytree(FIXTURE, repo, ignore=shutil.ignore_patterns("ocr.json", "ocr.si.json"))
    (repo / "tools" / "base").mkdir(parents=True)
    for tool in ("check.py", "build.py", "records.py", "settings.py", "authors.py"):
        shutil.copy(BASE_TOOLS / tool, repo / "tools" / "base" / tool)
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}

    def git(*a, check=True):
        return subprocess.run(
            [GIT, "-C", str(repo), "-c", "user.name=t", "-c", "user.email=t@t",
             "-c", "commit.gpgsign=false", *a],
            capture_output=True, text=True, env=env, check=check)

    git("init", "-q")
    hooks.install(repo)
    git("add", "-A")
    assert git("commit", "-q", "-m", "ok", check=False).returncode == 0

    card = repo / "papers" / PAPER_A / "card.md"
    card.write_bytes(card.read_bytes().replace(b"[flash, radiolysis, review]", b"[notatag]"))
    git("add", "-A")
    bad = git("commit", "-q", "-m", "bad", check=False)
    assert bad.returncode != 0 and "notatag" in bad.stdout + bad.stderr
    assert git("commit", "-q", "--no-verify", "-m", "forced", check=False).returncode == 0


def test_refused_rename_never_copies(legacy, tmp_path, monkeypatch):
    """A locked folder must fail cleanly: no copy, no nested duplicate (review P2)."""
    base, store = legacy
    monkeypatch.setattr(flatten, "RETRY_WAIT", 0)
    real = os.rename

    def locked(src, dst):
        if Path(src).name == PAPER_B and "store" in Path(src).parts:
            raise PermissionError(13, "Access is denied", str(src))
        return real(src, dst)

    monkeypatch.setattr(flatten.os, "rename", locked)
    store_before = tree(store)
    assert run(*args(base, store, "--manifest", tmp_path / "m.json")) != 0
    assert not (store / "papers" / PAPER_B).exists()
    assert tree(store) == store_before


def test_interrupted_reverse_resumes(legacy, tmp_path, monkeypatch):
    base, store = legacy
    manifest = tmp_path / "m.json"
    assert run(*args(base, store, "--manifest", manifest)) == 0
    store_before_reverse = tree(store)
    monkeypatch.setattr(flatten, "RETRY_WAIT", 0)
    real = os.rename

    def lock_a(src, dst):  # reverse runs B first, then A: A stays locked on every retry
        if Path(src).name == PAPER_A:
            raise PermissionError(13, "Access is denied", str(src))
        return real(src, dst)

    monkeypatch.setattr(flatten.os, "rename", lock_a)
    assert run("--store", store, "--reverse", manifest) != 0
    assert tree(store) != store_before_reverse  # partly reversed
    monkeypatch.setattr(flatten.os, "rename", real)
    assert run("--store", store, "--reverse", manifest) == 0
    assert (store / "UHDR" / PAPER_A).is_dir() and (store / "PFAS" / PAPER_B).is_dir()
    assert not (store / "papers").exists()
