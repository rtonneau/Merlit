#!/usr/bin/env python3
"""Flatten the LiterArthur base: <TOPIC>/<folder>/ becomes papers/<folder>/.

Usage:
    python tools/base/flatten.py --dry-run          list every move, change nothing
    python tools/base/flatten.py                    do the repo move and the store move
    python tools/base/flatten.py --skip-store       repo move only
    python tools/base/flatten.py --skip-repo        store move only
    python tools/base/flatten.py --reverse MANIFEST undo the store moves of a run

Two trees are flattened the same way:

- the repository (ROOT, default: this repository): each paper folder moves with
  `git mv` (plain rename when ROOT is not a git work tree or the folder holds
  nothing tracked); the old per-topic INDEX.md files are removed (git history
  keeps them) and an interim root INDEX.md is written from the cards, until
  `tools/base/build.py index` generates the real one;
- the PDF store (STORE, default: `pdf_store` of the machine settings, env/<MACHINE>/settings.toml):
  each paper folder is renamed to papers/<folder>/ under the store root.

The `topic:` field stays in every card; the folder no longer carries it.

Both phases look at what exists now, so a run is safe to repeat: a tree that is
already flat has nothing left to move. A move whose destination exists is a
conflict: nothing is moved at all.

Every executed move is written to a manifest (JSON, paths relative to the
repository / to the store, so it never holds the store's own path). `--reverse`
reads a manifest and moves the store folders back; repo moves are undone with
git. Store paths are printed as <pdf_store>/..., never as the real
path. Exit 0 when done, 1 on a conflict or failed move, 2 on a usage error.
"""
import argparse
import datetime
import errno
import json
import os
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check import PAPERS_DIR, parse_frontmatter  # noqa: E402
import settings  # noqa: E402

REPO_ROOT = Path(__file__).resolve().parents[2]
STORE_LABEL = settings.STORE_LABEL
LEGACY_TOPICS = ("UHDR", "PFAS")
INDEX_NAME = "INDEX.md"
# A folder another process briefly holds open (indexer, antivirus, preview) refuses
# to move or delete on Windows; try a few times before giving up.
RETRIES = 3
RETRY_WAIT = 0.5


class FlattenError(Exception):
    """A conflict or a failed move; the message says what to fix."""


def rel_path(base, rel):
    return Path(base).joinpath(*rel.split("/"))


def label(kind, rel):
    """How a path is shown: store paths never reveal the store's real location."""
    return f"{STORE_LABEL}/{rel}" if kind == "store" else rel


def git(root, *args):
    return subprocess.run(["git", "-C", str(root), *args], capture_output=True, text=True)


def in_git(root):
    try:
        r = git(root, "rev-parse", "--is-inside-work-tree")
    except OSError:
        return False
    return r.returncode == 0 and r.stdout.strip() == "true"


def is_tracked(root, rel):
    r = git(root, "ls-files", "--", rel)
    return r.returncode == 0 and bool(r.stdout.strip())


def plan_moves(base, topics):
    """Return (moves, loose): (src, dst) relative pairs, and files left in place."""
    moves, loose = [], []
    for topic in topics:
        td = Path(base) / topic
        if not td.is_dir():
            continue
        for entry in sorted(td.iterdir()):
            if entry.is_dir():
                moves.append((f"{topic}/{entry.name}", f"{PAPERS_DIR}/{entry.name}"))
            elif entry.name != INDEX_NAME:
                loose.append(f"{topic}/{entry.name}")
    return moves, loose


def conflicts(kind, base, moves):
    """Messages for destinations that would collide; empty when the plan is safe."""
    out, seen = [], {}
    for src, dst in moves:
        if dst in seen:
            out.append(f"{label(kind, src)} and {label(kind, seen[dst])} both map to {label(kind, dst)}")
        seen[dst] = src
        if rel_path(base, dst).exists():
            out.append(f"{label(kind, dst)} already exists (from {label(kind, src)})")
    return out


def rename(src, dst):
    """Plain rename on one volume; never copy, so a refused move cannot leave a duplicate."""
    if Path(dst).exists():
        raise FileExistsError(errno.EEXIST, "destination exists", str(dst))
    os.rename(src, dst)


def move_repo(root, src, dst, use_git):
    if use_git and is_tracked(root, src):
        r = git(root, "mv", src, dst)
        if r.returncode != 0:
            raise FlattenError(f"git mv {src} {dst} failed: {r.stderr.strip()}")
    else:
        rename(rel_path(root, src), rel_path(root, dst))


def run_move(kind, root, base, src, dst, use_git):
    """Move one folder; any failure becomes a FlattenError that never shows the store path."""
    for attempt in range(RETRIES):
        try:
            if kind == "repo":
                move_repo(root, src, dst, use_git)
            else:
                rename(rel_path(base, src), rel_path(base, dst))
            return
        except (OSError, FlattenError) as e:
            if attempt < RETRIES - 1 and rel_path(base, src).exists():
                time.sleep(RETRY_WAIT)
                continue
            if isinstance(e, FlattenError):
                raise
            raise FlattenError(f"cannot move {label(kind, src)} -> {label(kind, dst)}: "
                               f"{e.strerror or type(e).__name__}") from None


def undo_moves(root, bases, done):
    """Move back what a failed run already moved; return the moves that could not be undone."""
    use_git = in_git(root)
    left = []
    for m in reversed(done):
        try:
            run_move(m["kind"], root, bases[m["kind"]], m["dst"], m["src"], use_git and m["kind"] == "repo")
        except FlattenError:
            left.append(m)
    return left[::-1]


def remove_old_indexes(root, topics, use_git):
    removed = []
    for topic in topics:
        rel = f"{topic}/{INDEX_NAME}"
        path = rel_path(root, rel)
        if not path.is_file():
            continue
        if use_git and is_tracked(root, rel):
            r = git(root, "rm", "-q", "-f", "--", rel)
            if r.returncode != 0:
                raise FlattenError(f"git rm {rel} failed: {r.stderr.strip()}")
        else:
            path.unlink()
        removed.append(rel)
    return removed


def interim_index_text(root):
    rows = []
    for card in sorted((Path(root) / PAPERS_DIR).glob("*/card.md")):
        fm = parse_frontmatter(card.read_text(encoding="utf-8")) or {}
        tags = fm.get("tags", [])
        tags = ", ".join(tags) if isinstance(tags, list) else str(tags)
        title = str(fm.get("title", "")).replace("|", "\\|")
        rows.append((str(fm.get("year", "")), str(fm.get("key", "")), title,
                     str(fm.get("topic", "")), tags, card.parent.name))
    rows.sort(key=lambda r: (r[0], r[1]))
    lines = [
        "# Paper index",
        "",
        "One row per paper, sorted by year then key. Interim index written by",
        "`tools/base/flatten.py` from the cards; the generated index",
        "(`tools/base/build.py index`) replaces it.",
        "",
        "| Key | Year | Title | Topic | Tags | Card |",
        "|---|---|---|---|---|---|",
    ]
    for year, key, title, topic, tags, folder in rows:
        lines.append(f"| [@{key}] | {year} | {title} | {topic} | {tags} "
                     f"| [{folder}]({PAPERS_DIR}/{folder}/card.md) |")
    return "\n".join(lines) + "\n"


def write_interim_index(root):
    path = Path(root) / INDEX_NAME
    if path.exists():
        return False
    path.write_bytes(interim_index_text(root).encode("utf-8"))
    return True


def rmdir_if_empty(path):
    """Remove a directory that a move left empty; leave it alone if anything is in it."""
    path = Path(path)
    for attempt in range(RETRIES):
        try:
            path.rmdir()
            return
        except FileNotFoundError:
            return
        except OSError:
            if not path.is_dir() or any(path.iterdir()):
                return
            time.sleep(RETRY_WAIT)  # empty but refused: held open for a moment


def write_manifest(path, moves):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    data = {
        "version": 1,
        "created": datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds"),
        "moves": moves,
    }
    path.write_bytes((json.dumps(data, indent=2) + "\n").encode("utf-8"))


def default_manifest(root):
    stamp = datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    return Path(root) / ".scratch" / f"flatten-manifest-{stamp}.json"


def do_flatten(root, store, topics, repo=True, store_too=True, dry_run=False,
               manifest=None, out=print):
    """Plan, check and (unless dry_run) execute. Returns the manifest path or None."""
    root = Path(root).resolve()
    plans = []  # (kind, base, moves)
    loose_all = []
    if repo:
        moves, loose = plan_moves(root, topics)
        plans.append(("repo", root, moves))
        loose_all += [("repo", p) for p in loose]
    if store_too:
        store = Path(store)
        moves, loose = plan_moves(store, topics)
        plans.append(("store", store, moves))
        loose_all += [("store", p) for p in loose]

    problems = []
    for kind, base, moves in plans:
        problems += conflicts(kind, base, moves)
    if problems:
        raise FlattenError("conflicts, nothing moved:\n  " + "\n  ".join(problems))

    old_indexes, new_index = [], False
    if repo:
        old_indexes = [f"{t}/{INDEX_NAME}" for t in topics if rel_path(root, f"{t}/{INDEX_NAME}").is_file()]
        repo_moves = next(m for k, b, m in plans if k == "repo")
        new_index = bool(repo_moves or old_indexes) and not (root / INDEX_NAME).exists()

    prefix = "dry-run: " if dry_run else ""
    for kind, base, moves in plans:
        if not moves:
            out(f"{prefix}{kind}: nothing to move")
        for src, dst in moves:
            out(f"{prefix}{kind:5} {label(kind, src)} -> {label(kind, dst)}")
    for rel in old_indexes:
        out(f"{prefix}repo  remove {rel}")
    if new_index:
        out(f"{prefix}repo  write {INDEX_NAME} (interim index from the cards)")
    for kind, p in loose_all:
        out(f"{prefix}{kind}: leaving {label(kind, p)} in place (not a paper folder)")
    total = {k: len(m) for k, b, m in plans}
    out(f"{prefix}{total.get('repo', 0)} repo move(s), {total.get('store', 0)} store move(s)"
        + ("; nothing changed" if dry_run else ""))
    if dry_run:
        return None

    done = []
    manifest = Path(manifest) if manifest else default_manifest(root)
    bases = {kind: base for kind, base, _moves in plans}
    try:
        try:
            for kind, base, moves in plans:
                if not moves:
                    continue
                (Path(base) / PAPERS_DIR).mkdir(exist_ok=True)
                use_git = kind == "repo" and in_git(root)
                for src, dst in moves:
                    run_move(kind, root, base, src, dst, use_git)
                    done.append({"kind": kind, "src": src, "dst": dst})
        except FlattenError as e:
            done, why = undo_moves(root, bases, done), str(e)
            for base in bases.values():
                rmdir_if_empty(Path(base) / PAPERS_DIR)
            if done:
                raise FlattenError(f"{why}\n  could not undo {len(done)} move(s); they are in the manifest") from None
            raise FlattenError(f"{why}\n  the moves made so far were undone") from None
        if repo:
            remove_old_indexes(root, topics, in_git(root))
            if new_index:
                write_interim_index(root)
        for kind, base, _moves in plans:
            for t in topics:
                rmdir_if_empty(Path(base) / t)
    finally:
        if done:
            write_manifest(manifest, done)
            out(f"manifest: {manifest}")
    return manifest


def do_reverse(manifest, store, dry_run=False, out=print):
    """Move the store folders of a manifest back to their old place."""
    data = json.loads(Path(manifest).read_text(encoding="utf-8"))
    store_moves = [m for m in data.get("moves", []) if m.get("kind") == "store"]
    skipped = sum(1 for m in data.get("moves", []) if m.get("kind") != "store")
    store = Path(store)
    problems, todo, already = [], [], 0
    for m in store_moves:
        dst_ok = rel_path(store, m["dst"]).is_dir()
        src_ok = rel_path(store, m["src"]).exists()
        if src_ok and not dst_ok:
            already += 1  # moved back by an earlier, interrupted reverse
        elif dst_ok and not src_ok:
            todo.append(m)
        elif dst_ok and src_ok:
            problems.append(f"{label('store', m['src'])} and {label('store', m['dst'])} both exist")
        else:
            problems.append(f"{label('store', m['dst'])} is missing, cannot move it back")
    if problems:
        raise FlattenError("cannot reverse, nothing moved:\n  " + "\n  ".join(problems))
    prefix = "dry-run: " if dry_run else ""
    if already:
        out(f"{prefix}{already} store folder(s) already moved back, skipped")
    for m in reversed(todo):
        out(f"{prefix}store {label('store', m['dst'])} -> {label('store', m['src'])}")
        if not dry_run:
            try:
                rel_path(store, m["src"]).parent.mkdir(parents=True, exist_ok=True)
            except OSError as e:
                raise FlattenError(f"cannot create the parent of {label('store', m['src'])}: "
                                   f"{e.strerror or type(e).__name__}") from None
            run_move("store", None, store, m["dst"], m["src"], False)
    if not dry_run:
        rmdir_if_empty(store / PAPERS_DIR)
    out(f"{prefix}{len(todo)} store move(s) reversed"
        + (f"; {skipped} repo move(s) are undone with git" if skipped else ""))


def build_parser():
    ap = argparse.ArgumentParser(
        description="Flatten <TOPIC>/<folder>/ to papers/<folder>/ in the repo and the PDF store.")
    ap.add_argument("--dry-run", action="store_true", help="list every move, change nothing")
    ap.add_argument("--root", default=str(REPO_ROOT), help="repository root (default: this repository)")
    ap.add_argument("--store", help="PDF store root (default: pdf_store in env/<MACHINE>/settings.toml)")
    ap.add_argument("--skip-repo", action="store_true", help="leave the repository alone")
    ap.add_argument("--skip-store", action="store_true", help="leave the PDF store alone")
    ap.add_argument("--manifest", help="where to write the move manifest "
                    "(default: <root>/.scratch/flatten-manifest-<time>.json)")
    ap.add_argument("--topics", nargs="+", default=list(LEGACY_TOPICS), metavar="TOPIC",
                    help="topic folders to flatten (default: %(default)s)")
    ap.add_argument("--reverse", metavar="MANIFEST", help="move the store folders of MANIFEST back")
    return ap


def main(argv=None):
    args = build_parser().parse_args(argv)
    need_store = bool(args.reverse) or not args.skip_store
    store = args.store or settings.pdf_store_or_none(args.root)
    if need_store and not store:
        print(f"pdf_store is not set in {settings.settings_path(args.root)}: set it, or pass --store "
              "(or --skip-store).", file=sys.stderr)
        return 2
    if need_store and not Path(store).is_dir():
        print(f"the PDF store ({STORE_LABEL}) is not a directory.", file=sys.stderr)
        return 2
    try:
        if args.reverse:
            do_reverse(args.reverse, store, dry_run=args.dry_run)
        else:
            if args.skip_repo and args.skip_store:
                print("--skip-repo and --skip-store leave nothing to do.", file=sys.stderr)
                return 2
            do_flatten(args.root, store, args.topics, repo=not args.skip_repo,
                       store_too=not args.skip_store, dry_run=args.dry_run,
                       manifest=args.manifest)
    except FlattenError as e:
        print(f"ERROR {e}", file=sys.stderr)
        return 1
    except OSError as e:
        print(f"ERROR {type(e).__name__}: {e.strerror or e}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
