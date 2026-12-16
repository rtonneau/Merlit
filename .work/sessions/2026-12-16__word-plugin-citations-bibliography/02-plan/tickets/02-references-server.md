# Ticket 02: references-server

**Acceptance Criteria:**
- [ ] `reference-list/Added by DOI`
- [ ] `reference-list/Found by title`
- [ ] `reference-list/Typed by hand`
- [ ] `reference-list/Crossref cannot be reached`
- [ ] `reference-list/Paper already in the base`
- [ ] `reference-list/Change made elsewhere is not overwritten`: the server refuses a save made from an older version of the file and returns the new content
- [ ] Two processes writing at once lose no entry
- [ ] Agents cannot write Listed references in this version: such a request is refused by the agent gate
- [ ] Each write is recorded in the Log

**Files to Touch:**
- `crates/cli/src/references.rs`
- `crates/cli/src/lib.rs`
- `dashboard/src/references.rs`
- `dashboard/src/lib.rs`
- `dashboard/src/dto.rs`
- `dashboard/src/link.rs`
- `dashboard/src/log.rs`
- `dashboard/web/src/generated/`

**Verification Step:**

Run:
```bash
cargo test -p merlit-cli references && cargo test -p merlit-dashboard
```

Expected:
All tests pass.

**Notes:**

File access lives in `crates/cli` because the Word service shares it. Take a short OS file lock kept in the state folder (the `.lock` of the Data root is for Batches and Ingest runs), compare the content hash, then replace atomically as `dashboard/src/collections.rs::write` does. The Crossref client has `work`, `search` and `bibtex`. Crossref gives full given names: keep them. Required details per type (article, book, chapter, thesis, report, web page) are defined once in the core and used by the form and by the missing-detail notice of ticket 9. Regenerate the TypeScript types the way the dto tests describe.

**Running without the user:** this run is unattended (`02-plan/plan.md`, "Running without stops"). Never wait for an answer or a click. For a choice left open, follow `01-grill/resume.md` and the specs, else take the simplest option that keeps the user's data safe, and write it in Review Notes. Stop only for a permission denial, a danger to the user's real files, or a needed change to the agreed specs. Never report failing work as done.
