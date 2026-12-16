# Ticket 14: endnote-pane

**Acceptance Criteria:**
- [ ] `word-citations/Preview before converting`
- [ ] `word-citations/Confirmed conversion`
- [ ] `word-citations/Cancelled conversion`
- [ ] A conversion that fails opens no document and adds no Listed reference
- [ ] The preview says which details will be added to the Listed references

**Files to Touch:**
- `crates/word/src/service.rs`
- `crates/word/tests/`
- `dashboard/src/dto.rs`
- `dashboard/web/src/generated/`
- `dashboard/web/src/word/Convert.svelte`
- `dashboard/web/src/word/Pane.svelte`
- `dashboard/web/src/word/wordAdapter.ts`
- `dashboard/web/src/word/fakeDocument.ts`
- `dashboard/web/test/word.test.ts`
- `tools/word-live-check.ps1`

**Verification Step:**

Run:
```bash
cargo test -p merlit-word && cargo test -p merlit-dashboard && cd dashboard/web && npm run build && npm test && npm run typecheck && npm run lint
```

Expected:
All pass.

**Notes:**

The pane sends the file from `getFileAsync`; Rust converts it; `createDocument(base64).open()` opens the copy (proven). Build the copy first, then add the works in one write, then open it. Live check, under the rule below: convert a made-up EndNote document; the copy opens and the original is unchanged.

**Running without the user:** this run is unattended (`02-plan/plan.md`, "Running without stops"). Never wait for an answer or a click. For a choice left open, follow `01-grill/resume.md` and the specs, else take the simplest option that keeps the user's data safe, and write it in Review Notes. Stop only for a permission denial, a danger to the user's real files, or a needed change to the agreed specs. Never report failing work as done.

Live check in Word: only when Word is not already running and the desktop is reachable, with a time limit, always cleaning up. If it cannot run, write "not run" and the reason in Review Notes and go on. A defect of the feature that it shows is fixed before the ticket is done.
