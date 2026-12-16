# Ticket 03: server-log

**Status:** ✅ Done

## Local Test Result

`cargo test -p merlit-dashboard && cargo test --workspace`: all pass (dashboard crate: 230 passed, 1 ignored helper; workspace: 1330 passed, 0 failed). Also `cargo clippy -p merlit-dashboard --all-targets` (no new warning), `GENERATE_API_TYPES=1 cargo test -p merlit-dashboard generated_api_types` (api.d.ts regenerated, now current) and `npm run typecheck` in `dashboard/web` (0 errors). The new tests are in `dashboard/src/log.rs` (14, each with its `// scenario:` line) and `tasks::tests::the_end_of_a_run_is_told_once_whoever_reaps_it`.

## Review Notes

- Base: 76882877f038d5a9a5ebf7e29b51c0b26c66afc3. Pre-existing changes: none outside the session record. Recovery passes used: 0.

Against the Acceptance Criteria:
- Action is logged: `log::layer` (over every route, inside `guard_origin`, outside `note_agent` and `agent_gate`) names each non-GET request from `NAMES` (method and route template, first path parameter percent-decoded as `run_write` reads it), takes the source from the agent header, and maps 2xx/3xx to done, 4xx to refused, 5xx to failed with `link::with_reason`. `a_route_that_is_not_a_get_has_a_name_or_is_bookkeeping` reads the registered routes (`link::tests::registered`, now `pub(crate)`) and fails for a route with neither a name nor a place in `BOOKKEEPING`. A Confirm accept is named `Confirmed for the agent: <summary>`, source agent, with the outcome of the Confirm request (`log::Note`); a screen command is named by its command, never its arguments. Non-GET requests run in a task of their own (`an abandoned request` test: the client stops waiting for a slow save, and it is logged once it ends).
- Run at both ends: the request entry is the started entry; `Maintenance <command> ended` (its error), `Batch ended` and `Ingest run ended` (exit of the launcher, and the `final` result of the status file) come from `maintenance::run` and an end hook. `tasks::BatchSlot` now holds a `Run` (child plus hook) and `Run::alive` is the one place that takes the exit status: `slot_alive`, `tasks::start` and the watcher thread (`tasks::watch`) all go through it, so the hook is called once whoever reaps first; the hook is set under the slot lock when the child is stored (new last parameter `on_end` of `tasks::start` and `ingest::start`; `start_tasks_locked` and `ingest_start_locked` take the `source`, the Confirm path passes agent). The launcher is still detached and outlives the server.
- Error: failed GETs of `/api/...` leave an error entry (path without query, `status: reason`); a successful GET and a missing static file leave none; identical errors in a row (nothing but details between) raise `count` and `last`.
- Survives a restart: `log/log.jsonl` under `dataroot::state_path`, appended by a writer thread, entries read back by `Log::new` (a later line of an id wins, a broken or cut line skipped, the next line starts on its own line), newest 1,000 actions and errors and 1,000 details, file rewritten past twice the limits.
- Secrets and input: no body or query is read; the reason is dropped (`QUIET_REASON`) for `PUT /api/keys/{name}` and `PUT /api/crossref/mailto` (an e-mail refusal quotes the value). Tested on the file's bytes for a key, a valid and a refused Contact e-mail, and failing search and semantic requests.
- Unwritable log: the writer ignores its errors; the test puts a file where the folder should be and the collection is created and answered as without it.
- Agent: `GET` and `POST /api/log` are `Closed(LOG_REASON)` in `agent_rule` (403) and the refusal is in the Log and in the activity list; rows added to `link::tests::every_route`. `GET /api/log` newest first; `POST /api/log` takes at most 50 `{kind: detail|error, label, message?}`, cuts long text, refuses other shapes (422/400); the page's own calls of both, and tab focus/result, are not logged.
- Agent activity list unchanged (its tests pass untouched, apart from the two new `every_route` rows).
- Types are `LogKind`, `LogSource`, `LogOutcome`, `LogEntry`, `LogView`, `LogPage*` so that the generated global declarations do not clash with link's `Outcome`. README section "Log" added.
- Known limit: an end entry can come before its start entry only when the command ends within microseconds of the response (entries are ordered by append, not by time).

- Parent review: (1) repeats are counted only when directly in a row, so two polls that fail in turn fill the Log; (2) a done action does not say what it made or changed although the handlers already say it (WriteNote). Correction pass 1 of 1, inline by the parent.

- Parent: correction done inline: an identical error is counted until the next action (two failing polls stay two entries), and a done action carries the handler's own note (names and ids only, read for each handler). cargo test --workspace re-run and green. A browser walk over every view and a paper left no false error (only the fixture's missing PDFs). No separate review: no auth, migration or public API change, automated verification seen passing; the parent read the whole diff, the secret paths included. Implementer: opus, high.

## Blockers / Challenges

Two test launchers shared one script path (the second overwrote the first); fixed by naming the scripts. The first type names (`Outcome`, `Entry`) clashed with link's `Outcome` in the generated declarations (`every_type_is_declared_once`), hence the `Log` prefix. Nothing blocking.

## Commits

- 6130b09 feat: the server keeps a Log of actions, errors and run ends (ticket 03)

## Time Spent

33m (ticket-start.js to ticket-complete.js)
