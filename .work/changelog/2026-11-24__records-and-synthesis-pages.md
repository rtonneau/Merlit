---
bump: minor
floor: minor
---
- Papers can carry `records.yaml`: rate constants, G-values, beam parameters and findings, each anchored to a PDF page, validated by `check.py`.
- `build.py db` generates `records.sqlite` and a diffable `records.sql` from all records; `build.py migrate` upgrades records to the current schema.
- Synthesis pages (`synthesis/`) answer one research question across papers, with citations to records and pages checked by `check.py`.
- Ingest extracts records for new papers, and `tasks.py backfill` queues record extraction for cited papers that lack them; unattended tasks can never set or change `verified`.
