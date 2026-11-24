---
bump: minor
floor: minor
---
- Task stack: queue self-contained content work as `tasks/*.md` files and run it unattended with `python tools/base/tasks.py run`, one `claude -p` per task on a `batch/<date>` branch, with an OCR page cap and a morning report.
- Guardrails reject a task whose diff leaves its allowed paths or whose done commands or new check errors fail, and file an issue in `issues/`.
- `tasks.py accept` / `reject` merge a batch or cherry-pick single tasks, regenerating `INDEX.md` and `library.bib` on conflict.
- `tasks.py generate` creates tasks from decided issues, loose PDFs and mechanical check failures.
- `check.py` validates task and issue files and gains `--paper FOLDER` and `--new[=REV]`.
