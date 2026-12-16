# Ticket 03: server-log

**Model:** heavy
**Effort:** high

**Acceptance Criteria:**
- [ ] `dashboard/Action is logged with its result`: each request that changes or starts something leaves one entry with a plain name ("Create collection", "Save card <folder>"), the source (user, or agent by the agent header) and done, refused or failed with the server's reason; a test fails when a route with a method other than GET has neither a name nor a place in the list of bookkeeping routes.
- [ ] `dashboard/Run is logged at both ends`: a Maintenance command, a Batch and an Ingest run started here get a started entry and, when this server sees them end, one that says how (Maintenance: its error; Batch and Ingest run: the exit of the child and, for an Ingest run, its final result).
- [ ] `dashboard/Error is logged`, the server's half: a failed GET leaves an error entry with its path and without its query string; a successful GET leaves none; an identical error in a row raises the count and the time of the last one.
- [ ] `dashboard/Log survives a restart`: the entries are read back from the file; the newest 1,000 actions and errors and, apart, the newest 1,000 details are kept; a broken line is skipped.
- [ ] `dashboard/Log keeps secrets and input out`: setting an API key, saving the Contact e-mail and a failing search leave neither value in the file (tested on the file's bytes).
- [ ] `dashboard/Log that cannot be written stops nothing`: with an unwritable log path the action answers as without it.
- [ ] `dashboard/Agent cannot read or write the Log`: `GET` and `POST /api/log` with the agent header are refused (403), and the Log has an entry of that refusal, as of any refused request of an agent.
- [ ] `GET /api/log` gives the entries newest first; `POST /api/log` takes a bounded list of page entries (detail or error; label and message cut to a maximum length) and refuses others; the page's own calls of both are not logged.
- [ ] The agent activity list is unchanged.

**Files to Touch:**
- `dashboard/src/log.rs` (new)
- `dashboard/src/lib.rs`
- `dashboard/src/maintenance.rs`
- `dashboard/src/tasks.rs`
- `dashboard/src/ingest.rs`
- `dashboard/src/link.rs`
- `dashboard/src/confirm.rs`
- `dashboard/src/dto.rs`
- `dashboard/web/src/generated/api.d.ts` (generated)
- `dashboard/README.md`

**Verification Step:**

Run:
```bash
cargo test -p merlit-dashboard && cargo test --workspace
```

Expected:
All pass, with the new tests of `log.rs` carrying the `// scenario:` lines.

**Notes:**

The layer goes inside `guard_origin` (a foreign page must not fill the log) and outside `note_agent` and `agent_gate`, so a refused agent request is seen. It needs the route template (`MatchedPath`) for the name and the first path parameter percent-decoded, as `run_write` in `link.rs` reads it; a key's name may be logged, its body never. `link::with_reason` and `error_text` already turn an error answer into a reason. Run the request in its own task only if an abandoned request would otherwise go unlogged. Bookkeeping routes: `/api/link/tabs/{id}/focus`, `/api/link/tabs/{id}/result`, `/api/log`; agent screen commands are already in the activity list but also belong in the Log, as source agent. Confirm requests: the accept runs the action on behalf of the agent; name it so. `PUT /api/tasks/selection` and pause or resume of the link are actions. A refusal is a 4xx, a failure a 5xx. `slot_alive` reaps the child and drops its exit status: the end watcher must not race it (one place takes the exit status; `confirm.rs` and `lib.rs` call it too). A Batch or Ingest run must still outlive the server. File: `dataroot::state_path(root, "log/log.jsonl")`, appended per entry and rewritten when it holds about twice the limits; write outside the lock of requests that answer the page. Follow the module style of `maintenance.rs` (doc comment, `tsify` derives in tests, `dto::sorted`). Use the glossary's word Log; do not call it activity.
