# Ticket 01: maintenance-server

**Status:** ✅ Done

## Local Test Result

Command: `cargo test -p merlit-dashboard && cargo test -p merlit-semantic && cargo test -p merlit --test semantic`

- `merlit-dashboard`: 194 passed, 0 failed, 1 ignored (the ignored one is not mine). Includes 9 new `maintenance::tests`, the route-table test (`the_route_table_names_every_registered_route`, with the two new routes) and `generated_api_types_are_current` (api.d.ts regenerated).
- `merlit-semantic`: 52 passed, 0 failed (new: `refresh_with_reports_the_texts_embedded_out_of_the_total`).
- `merlit --test semantic`: 6 passed, 0 failed (the command line's `merlit embed` output is unchanged).
- `cargo clippy` on the three crates: no warning in the files I wrote (`maintenance.rs`, `cache.rs`, `cli/src/semantic.rs`); the warnings shown are in code I did not touch.

## Review Notes

- Base: 8e3dcf2e40c78f971a59bbfb09ee34e8180c14a7; tree clean but for gps's own session files. Recovery passes used: 0.

Against the Acceptance Criteria:

1. POST starts and answers 202 at once; GET gives state / progress / ended / error / result per command (`maintenance.rs`, tests `the_check_runs_in_the_background...`, `a_second_command...`).
2. Check result: `papers`, `errors` (message, paper, kind), `warnings` (test asserts the "Gone G." warning). A check with errors is `done`.
3. Rebuild: INDEX.md, library.bib, records.sql and records.sqlite, one `{file, error}` each; a failed step names its printed reason, the others still run; state `failed` (`the_rebuild_gives_one_result_per_file...`). Steps are `cardmeta::builder_for(root)` (`run_step` and `db::run`), so `stub_build` works in tests.
4. Vectors: `Cache::refresh_with` / `rebuild_with` (new, optional callback `(embedded, total)`; the total comes from a planning pass that reads the base once more, only when a callback is given) and `semantic::embed_with`; `embed` and `merlit embed` are unchanged. Progress text reads "N of M texts embedded". `sync` was split: the per-paper reading moved into `Cache::plan` (same logic, used by both passes).
5. Second command: 409 naming the one that runs.
6. Rebuild, vectors and templates refused 409 with "nothing was written" under a live Batch (slot), Ingest run (`ingest::is_live`) or a lock of the Data root; the check runs. `Maintenance::blocks` refuses the Batch and Ingest starts in the handlers (before the write lock a rebuild holds), in `start_tasks_locked` / `ingest_start_locked` (so the Confirm accept is covered) and in the Confirm preview (`confirm.rs` `prepare`). Rebuild and templates re-check the live run under the write lock.
7. Agents: `POST /api/maintenance/{command}` is `Closed(MAINTENANCE_REASON)` in `link.rs`, so refused and listed; `GET /api/maintenance` is closed to agents by default (NOT_OPEN). Both rows are in `every_route()`; the unmarked-request test lists the new reason.

Write lock: only the rebuild and the templates hold it; the vectors hold none.

Gaps: the Confirm path of the Batch / Ingest refusal (`prepare`, `_locked`) has no test of its own; the handler path does. The `_locked` check and the maintenance state are not atomic with the POST (a Batch spawned between the POST check and `begin`): rebuild and templates close it with the re-check under the lock; the vectors write no base file, so they do not need it. No CHANGELOG fragment was written (parent's).

- Parent acceptance: diff read in full. Rebuild and templates check for a live run again under the write lock; the vectors write outside the base. No separate reviewer: the agent rule added only closes routes, the route table test covers it, and the Verification Step passed. Implementer model: inherit.

## Blockers / Challenges

None

## Commits

- e2b2bac feat(dashboard): run Maintenance commands in the server (ticket 01)

## Time Spent

13m (ticket-start.js to ticket-complete.js)
