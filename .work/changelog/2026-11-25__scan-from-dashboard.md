---
bump: minor
floor: minor
---
- Dashboard Library: an Add papers panel scans papers/ for loose PDFs and supplements, uploads PDFs from the browser (several at once, as new papers or as a paper's supplement), shows the OCR cost estimate and converts the ticked rows.
- Dashboard: live progress of an Ingest run (to come, processing step, done, duplicate, failed with reason), with the final check result and the run log.
- New machine setting ingest_budget_usd: the most the headless ingest agent may spend per PDF (default 3 USD).
- tools/base/ingest.py runs the ingest-papers skill headless, one agent per PDF; scan.py gains --json.
