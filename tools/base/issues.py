#!/usr/bin/env python3
"""File issues for the user in ROOT/issues/ (format: issues/README.md).

    from issues import file_issue
    path = file_issue(root, paper, task, title, body)

Writes issues/YYYY-MM-DD_<slug>.md (slug from the title; suffix -2, -3 on a
collision) with `status: open`. Only the user sets `decided`.
"""
import re
from datetime import date
from pathlib import Path

ISSUES_DIR = "issues"


def slugify(title):
    slug = re.sub(r"[^a-z0-9]+", "-", title.lower()).strip("-")[:60].strip("-")
    return slug or "issue"


SEVERITIES = ("error", "warning")


def file_issue(root, paper, task, title, body, today=None, severity="error"):
    """Write a new open issue and return its path. `task` may be None or empty. `severity` is
    `error` (the default, not written to the file) or `warning`."""
    if severity not in SEVERITIES:
        raise ValueError(f"severity must be one of {', '.join(SEVERITIES)}: {severity!r}")
    if not paper or not title or not body or not body.strip():
        raise ValueError("paper, title and body are required")
    for name, value in (("paper", paper), ("task", task or "")):
        if re.search(r"[\r\n,\[\]]", value):
            raise ValueError(f"{name} must be a single plain value: {value!r}")
    folder = Path(root) / ISSUES_DIR
    folder.mkdir(parents=True, exist_ok=True)
    stem = f"{today or date.today().isoformat()}_{slugify(title)}"
    lines = ["---", "status: open", f"paper: {paper}"]
    if task:
        lines.append(f"task: {task}")
    if severity != "error":
        lines.append(f"severity: {severity}")
    lines += ["---", f"# {' '.join(title.split())}", "", body.strip(), ""]
    text = "\n".join(lines)
    n = 1
    while True:
        path = folder / (f"{stem}.md" if n == 1 else f"{stem}-{n}.md")
        try:
            with open(path, "x", encoding="utf-8", newline="\n") as fh:  # never overwrite
                fh.write(text)
            return path
        except FileExistsError:
            n += 1
