# Ticket 04: references-import

**Acceptance Criteria:**
- [ ] `reference-list/Imported from a file`
- [ ] BibTeX and RIS exports of EndNote, Zotero and Crossref are read, including accents, several authors and page ranges
- [ ] Entries whose DOI is in the base or already listed are shown as duplicates; same title and year is shown as a likely duplicate, not ticked
- [ ] A file that is not UTF-8 is read as Windows-1252 when that is what it is, else refused with the reason

**Files to Touch:**
- `crates/core/src/ris.rs`
- `crates/core/src/references.rs`
- `dashboard/src/references.rs`
- `dashboard/src/dto.rs`
- `dashboard/web/src/references/`
- `dashboard/web/test/references.test.ts`
- `tests/fixture-imports/`

**Verification Step:**

Run:
```bash
cargo test -p merlit-core && cargo test -p merlit-dashboard references && cd dashboard/web && npm test && npm run typecheck && npm run lint
```

Expected:
All pass.

**Notes:**

Preview first, then one write for all confirmed entries. Use made-up works in the test files: no real library exports in the public repository.

**Running without the user:** this run is unattended (`02-plan/plan.md`, "Running without stops"). Never wait for an answer or a click. For a choice left open, follow `01-grill/resume.md` and the specs, else take the simplest option that keeps the user's data safe, and write it in Review Notes. Stop only for a permission denial, a danger to the user's real files, or a needed change to the agreed specs. Never report failing work as done.
