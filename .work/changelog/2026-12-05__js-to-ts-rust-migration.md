---
bump: minor
floor: minor
---
- Every Python tool is replaced by the `literarthur` command (Rust). Install or update it with `dashboard/install.ps1`, which also refreshes the pre-commit hook. Python is no longer needed to use the base; `python -m keyring` is kept only to store the Mistral key.
- Command changes: `python tools/base/check.py` → `literarthur check`; `build.py index|bib|db|migrate|lite` → `literarthur build index|bib|db|migrate|lite`; `authors.py fetch|dump` → `literarthur authors fetch|dump|validate`; `tasks.py` → `literarthur tasks list|generate|backfill|run|accept|reject`; `tools/ocr/mistral-ocr.py` and `mistral-trim-md.py` → `literarthur ocr` and `literarthur trim-md`; `ingest.py` → `literarthur ingest`; `page.py`, `review.py`, `digitise.py`, `flatten.py`, `dedup.py`, `issues.py`, `apikeys.py`, `crossref.py`, `openalex.py`, `install-hooks.py` → `literarthur page|review|digitise|flatten|dedup|issue file|apikeys|crossref|openalex|install-hooks`.
- The pre-commit hook runs `literarthur check`, and says how to install the command when it is missing or too old. Re-run `dashboard/install.ps1` (or `literarthur install-hooks`) in each clone after updating.
- The Dashboard link's MCP server is now `literarthur mcp` (same tools); the mcp-hub `literarthur` entry runs it.
- `literarthur check --json` gives machine-readable failures; `literarthur records validate|parse` check one `records.yaml`.
- The Dashboard refuses to start a Batch, make a task or start an Ingest run when the installed `literarthur` is from another build, and says how to update it.
- Task files whose status line cannot be rewritten (lone CR line endings, two `status:` lines) are now reported as invalid instead of breaking or repeating a Batch; `tasks accept` refuses a batch with no report.
- A missing or outdated `literarthur` no longer files one issue per paper when generating tasks.
- The mobile Dashboard answers every request through the same Rust core as the desktop server (compiled to WebAssembly), so both show the same results; the Pi needs the updated `pi-setup.sh` once.
- The INDEX.md, library.bib, records.sql and authors.toml headers now name the `literarthur` commands that generate them.
