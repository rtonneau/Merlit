# Changelog

All notable changes to this project. Versions follow [semantic versioning](https://semver.org/).

## 0.1.0 (2026-11-24)

- Papers now live in one flat `papers/<folder>/` layout, mirrored in the PDF store; a paper's topic is the `topic:` field of its card.
- `python tools/base/check.py` validates the layout, every card, the page markers and the corrections; a pre-commit hook runs it (`python tools/base/install-hooks.py`).
- `INDEX.md` and `library.bib` are generated from the cards with `python tools/base/build.py index` and `bib`; the check fails when either is stale.
- Every `.lite.md` marks each page with `<!-- page N -->` (the PDF page index), rebuilt with `python tools/base/build.py lite`.
- Confirmed OCR errors go in a paper's `corrections.yaml` and are re-applied on every rebuild; errors in the paper itself go in the card's `## Known issues` section.
- `python tools/base/page.py <Key> <page> [--png]` prints a paper's PDF path for a page and can render the page to a PNG.
- The `ingest-papers` skill takes PDFs dropped loose in `papers/`, picks the topic, stores the PDF and `ocr.json` backup without overwriting, and rebuilds the index, bib and check.
- Task stack: queue self-contained content work as `tasks/*.md` files and run it unattended with `python tools/base/tasks.py run`, one `claude -p` per task on a `batch/<date>` branch, with an OCR page cap and a morning report.
- Guardrails reject a task whose diff leaves its allowed paths or whose done commands or new check errors fail, and file an issue in `issues/`.
- `tasks.py accept` / `reject` merge a batch or cherry-pick single tasks, regenerating `INDEX.md` and `library.bib` on conflict.
- `tasks.py generate` creates tasks from decided issues, loose PDFs and mechanical check failures.
- `check.py` validates task and issue files and gains `--paper FOLDER` and `--new[=REV]`.
- Papers can carry `records.yaml`: rate constants, G-values, beam parameters and findings, each anchored to a PDF page, validated by `check.py`.
- `build.py db` generates `records.sqlite` and a diffable `records.sql` from all records; `build.py migrate` upgrades records to the current schema.
- Synthesis pages (`synthesis/`) answer one research question across papers, with citations to records and pages checked by `check.py`.
- Ingest extracts records for new papers, and `tasks.py backfill` queues record extraction for cited papers that lack them; unattended tasks can never set or change `verified`.
