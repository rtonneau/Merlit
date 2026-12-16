# Ticket 01: maintenance-server

**Effort:** high

**Acceptance Criteria:**
- [ ] `POST /api/maintenance/{command}` starts `check`, `rebuild`, `vectors` or `templates` in the server process and returns at once; `GET /api/maintenance` gives for each command its state (idle, running with a progress text, done, failed), when it ended and its result.
- [ ] The check's result lists errors (message, paper folder, kind) and warnings.
- [ ] The rebuild runs index, bib and db, and gives one result per file with the reason of a failure (`dashboard/Rebuild reports each file`).
- [ ] The vectors update reports progress as texts embedded out of the total.
- [ ] A second command is refused with 409, naming the one that runs (`dashboard/Second command is refused`).
- [ ] The rebuild, the vectors and the templates are refused under a Batch or an Ingest run, with nothing written; the check runs (`dashboard/Writing command waits for a live run`). A Batch or an Ingest run does not start while one of these three runs.
- [ ] The POST route is closed to agents and the refusal is listed in the activity list (`dashboard/Agent cannot start maintenance`).

**Files to Touch:**
- `dashboard/src/maintenance.rs`
- `dashboard/src/lib.rs`
- `dashboard/src/link.rs`
- `dashboard/src/confirm.rs`
- `dashboard/src/dto.rs`
- `dashboard/web/src/generated/api.d.ts`
- `crates/semantic/src/cache.rs`
- `crates/cli/src/semantic.rs`
- `dashboard/README.md`

**Verification Step:**

Run:
```bash
cargo test -p merlit-dashboard && cargo test -p merlit-semantic && cargo test -p merlit --test semantic
```

Expected:
every test passes, with new tests for the results, the refusals, the closed route, and a Batch and an Ingest run that do not start while a writing Maintenance command runs

**Notes:**

Reuse `merlit_cli::check::check`, `build::run_step`, `semantic::embed` and `data::update`; write no second version of them. `Cache::refresh` has no progress yet: add an optional callback and keep the command line's output as it is. Tests use `MERLIT_SEMANTIC_FAKE=1`. `every_route()` in `link.rs` must name the new routes, and `registered()` there reads the source of `lib.rs`, `link.rs` and `confirm.rs` only, so register them in `lib.rs`. `api.d.ts` is generated from `dto.rs` (see its tests). Hold the write lock only for the rebuild and the templates: the vectors take minutes, write outside the base and must not block edits. Batch and Ingest run starts live in `lib.rs` (`*_locked`) and are shared by `confirm.rs`.
