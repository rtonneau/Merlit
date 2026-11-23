#!/usr/bin/env python3
"""Install the git pre-commit hook that runs the consistency check.

Usage: python tools/base/install-hooks.py [ROOT] [--force]

ROOT defaults to the repository root. The hook runs `python tools/base/check.py`
from the top of the work tree and blocks the commit when the check fails
(bypass once with `git commit --no-verify`). The check reads only the
repository, never the PDF store, so the hook works without the store.

Re-running is safe: a hook this script wrote is replaced. A pre-commit hook
written by anything else is left alone unless --force is given.
"""
import argparse
import os
import stat
import subprocess
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
MARKER = "# LiterArthur pre-commit hook (installed by tools/base/install-hooks.py)"
HOOK = f"""#!/bin/sh
{MARKER}
# Runs the base consistency check; `git commit --no-verify` skips it once.
cd "$(git rev-parse --show-toplevel)" || exit 1
for py in python python3; do
  if command -v "$py" >/dev/null 2>&1; then
    exec "$py" tools/base/check.py
  fi
done
echo "pre-commit: python not found on PATH; cannot run tools/base/check.py" >&2
exit 1
"""


def hooks_dir(root):
    r = subprocess.run(["git", "-C", str(root), "rev-parse", "--git-path", "hooks"],
                       capture_output=True, text=True)
    if r.returncode != 0:
        raise SystemExit(f"{root} is not inside a git work tree")
    return Path(root) / r.stdout.strip()


def install(root, force=False):
    """Write the hook; return its path. Raise SystemExit on a foreign hook."""
    path = hooks_dir(Path(root).resolve()) / "pre-commit"
    if path.exists() and not force:
        if MARKER not in path.read_text(encoding="utf-8", errors="replace"):
            raise SystemExit(f"{path} exists and was not written by this script; "
                             "use --force to replace it")
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(HOOK.encode("utf-8"))
    os.chmod(path, os.stat(path).st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    return path


def main(argv=None):
    ap = argparse.ArgumentParser(description="Install the pre-commit hook that runs the base check.")
    ap.add_argument("root", nargs="?", default=str(REPO_ROOT), help="repository root")
    ap.add_argument("--force", action="store_true", help="replace a pre-commit hook not written by this script")
    args = ap.parse_args(argv)
    path = install(args.root, force=args.force)
    print(f"installed {path}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
