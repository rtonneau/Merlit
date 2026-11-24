---
bump: minor
floor: minor
---
- New local dashboard (`dashboard/`, Rust server with a Svelte app, bound to 127.0.0.1): build the app in `dashboard/web`, then run the binary with `--root <repo>`.
- Library view: every paper from its `card.md`, filtered by topic, tag and year.
- Issue queue: an issue's `.lite.md` passage beside its PDF page (pdf.js, PDF read from `$LITERARTHUR_PDF_ROOT`); saving a ruling sets `status: decided` and appends a dated `## Decision` section, which `check.py` now validates.
- Plain search over `.lite.md`, cards and notes, matching text the OCR wrote as LaTeX (`2 µm` finds `2 \( \mu \) m`), refreshed when a file changes.
- Task stack: tick tasks, then Start queues and commits only those files and launches `tasks.py run` in the background (it keeps running when the dashboard stops), with its log shown live.
