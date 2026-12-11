---
bump: minor
floor: minor
---
- The paper base now lives in a Data root, a plain folder outside git (for example a OneDrive folder). Commands find it from `--data`, the `MERLIT_DATA` variable, or `data_root` in the User config (`merlit settings set-data <path>`); per-machine caches and state move to `%LOCALAPPDATA%\merlit`.
- `merlit data init <path>` creates a Data root with the content agent instructions and skills; `merlit data update` refreshes those template files.
- `merlit data migrate` copies an old checkout's data and its PDF store into a new Data root, verifies every file by SHA-256 and runs `check`; it deletes the sources only with `--delete-sources` and a passing verification.
- PDFs and `ocr.json` now sit in each paper folder (`not_to_use/`, `assets/`). The separate PDF store, the `pdf_store` setting, `ingest store` and `flatten` are gone.
- Batches run in a local Staging copy of the Data root; each task leaves a Change set that `tasks accept` copies in (refusing files changed since) and `tasks reject` drops. No git branches are used.
- A lock file in the Data root stops a second desktop from starting a Batch or an Ingest run at the same time; `tasks unlock --force` clears a stale one.
- `check --added-since YYYY-MM-DD` replaces `check --new`, and `check` reports OneDrive conflict copies.
- Removed: Dashboard Publish, the pre-commit hook and `install-hooks`, and the Mobile Dashboard (with its wasm build and Pi scripts).
