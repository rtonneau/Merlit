# Ticket 01: specs-data-and-conversion

**Status:** ✅ Done

## Local Test Result

Per the parent's addendum, `spec.js baseline` and the two `spec.js` calls were not run by me; the parent runs the real `spec.js validate` and `spec.js` after baseline.

- Payload: `.scratch/spec-baseline-01.md` (four `--- spec: <capability> ---` blocks). Nothing under `.work/specs/`.
- `node .scratch/tests/2026-12-15__first-living-specs-baseline/validate.js` (parseSpec + validateSpec per block, and every `scenario: <capability>/<name>` comment in tracked files checked against the payload; output in `evidence/validate.txt`):
  - data-root: 7 requirements, 24 scenarios, valid, traced 24
  - paper-conversion: 6 requirements, 26 scenarios, valid, traced 25 (untraced: Oversized or non-PDF file is refused)
  - ingest-runs: 7 requirements, 23 scenarios, valid, traced 22 (untraced: Another desktop holding the Data root lock refuses it)
  - generated-files: 5 requirements, 18 scenarios, valid, traced 18
  - no misnamed trace comment
- `cargo test --workspace --no-run`: every test target compiles.
- `git diff main -- crates dashboard`: 16 files, 89 insertions, 0 deletions, all `// scenario:` comment lines (checked by filtering them out: nothing left).
- Also ran the traced tests: `cargo test -p merlit --test lock --test data --test dedup --test build_bib_index --test records_db --test ocr --test build_lite` and `cargo test -p merlit-cli -p merlit-core --lib`: all pass (the `check`, `cli`, `crossref` and `data_migrate` targets were only compiled, not run).

## Review Notes

- Base: 8dd00515118eecd4216e28c9edd03e832c254508. Pre-existing changes: gps session files only (owned by the parent). Recovery passes used: 0.

- Each requirement was read against the code (`dataroot.rs`, `data.rs`, `lock.rs`, `settings.rs`, `ocr/`, `dedup.rs`, core `dedup.rs`, `ingest.rs`, `build/`) and against the test that proves it; a scenario was traced only where a test asserts it. `data migrate` is one requirement. No wording says the installer never asks.
- Two scenarios have no test: the 50 MiB / non-PDF refusal of `ocr` (code: `check_pdf`) and an Ingest run refused by another desktop's Data root lock (code: `ingest::run`; the lock tests cover a Batch only). No tests added (ticket forbids).
- Disagreements between the docs and the code, none fixed (no product change in this ticket):
  1. Glossary, Ingest run: status file under `.scratch/dashboard/`, agents run "in the main checkout". Code (`ingest.rs`): state folder of the Data root (`dataroot::state_path`, `dashboard/` below it); `ingest duplicate` also moves to the state folder `duplicates/`, not the Data root.
  2. Ingest runs also take the Data root lock (kind `ingest`) before the per-machine `ingest.lock`; neither the `ingest.rs` header nor the glossary says so.
  3. `settings.rs` header: "one tracked file per desktop"; the Data root is outside git (glossary: Data root), so the file is not tracked.
  4. Glossary, Machine settings: lists PdfCraft path, OCR cap and Contact e-mail; `Settings` also holds digiplot path, ingest budget, theme, viewers and last viewer.
  5. Glossary, Tag list: "tracked `tags.toml` at the repository root"; it is in the Data root (`data init` writes it). `build/db.rs` also says "at the repository root" for records.sql and records.sqlite, which are in the Data root.
- Nothing changed after review.

- Parent acceptance: read all four specs and the diff (89 added lines, all `scenario:` comments); `spec.js baseline` and `spec.js validate` pass with traced counts 24/25/22/18. No independent review: no product code changed and the verification was seen passing (review rule: risk).

## Blockers / Challenges

None

## Commits

- af8396a test: link existing tests to the data and conversion specs (ticket 01)

## Time Spent

13m (ticket-start.js to ticket-complete.js)
