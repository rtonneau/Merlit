# Ticket 09: word-insert

**Acceptance Criteria:**
- [ ] `word-citations/Several works in one citation`
- [ ] `word-citations/Citation in a footnote`
- [ ] `word-citations/Missing detail is shown`
- [ ] A citation is a Word field holding its visible text and a versioned data format with a copy of its works' details; the format is defined once, in Rust, with generated TypeScript
- [ ] Data written by a newer version of Merlit is left untouched, with a notice
- [ ] Citations of other tools are never changed

**Files to Touch:**
- `crates/core/src/document_citation.rs`
- `crates/core/src/lib.rs`
- `crates/word/src/service.rs`
- `dashboard/src/dto.rs`
- `dashboard/web/src/generated/`
- `dashboard/web/src/word/Pane.svelte`
- `dashboard/web/src/word/document.ts`
- `dashboard/web/src/word/wordAdapter.ts`
- `dashboard/web/src/word/fakeDocument.ts`
- `dashboard/web/test/word.test.ts`
- `tools/word-live-check.ps1`

**Verification Step:**

Run:
```bash
cargo test -p merlit-core && cargo test -p merlit-dashboard && cargo test -p merlit-word && cd dashboard/web && npm run build && npm test && npm run typecheck && npm run lint
```

Expected:
All pass.

**Notes:**

Proven calls: `insertField('End', 'Addin', ...)`, then `field.data` and `field.result.insertText`. Here an inserted citation is formatted on its own; ticket 10 formats the whole document. All Office.js calls stay in `wordAdapter.ts`. This ticket also writes `tools/word-live-check.ps1`, which later tickets extend: it starts the debug service over plain HTTP on a made-up Data root, registers the debug manifest, opens a test document that shows the pane, lets the pane run its steps by itself and report to the service, then always closes its documents and removes the registration. The throwaway test in `.scratch/tests/2026-12-16__word-plugin-citations-bibliography/word-proof` did exactly this and can be reused. The self-running steps exist in debug builds only. Live check, under the rule below: insert a citation of two works in the body and one in a footnote, save, reopen: both keep their data.

**Running without the user:** this run is unattended (`02-plan/plan.md`, "Running without stops"). Never wait for an answer or a click. For a choice left open, follow `01-grill/resume.md` and the specs, else take the simplest option that keeps the user's data safe, and write it in Review Notes. Stop only for a permission denial, a danger to the user's real files, or a needed change to the agreed specs. Never report failing work as done.

Live check in Word: only when Word is not already running and the desktop is reachable, with a time limit, always cleaning up. If it cannot run, write "not run" and the reason in Review Notes and go on. A defect of the feature that it shows is fixed before the ticket is done.
