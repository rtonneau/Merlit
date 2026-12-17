# Ticket 11: word-edit-styles

**Acceptance Criteria:**
- [ ] `word-citations/Existing citation is edited`
- [ ] `word-citations/Automatic updating is off`
- [ ] `word-citations/Hand-edited citation is not overwritten silently`
- [ ] `word-citations/Work unknown to this base`
- [ ] `word-citations/Style is switched`
- [ ] `word-citations/Style is missing on this computer`
- [ ] The user adds a CSL file to the Data root from the pane

**Files to Touch:**
- `dashboard/web/src/word/Pane.svelte`
- `dashboard/web/src/word/CitationForm.svelte`
- `dashboard/web/src/word/StylePicker.svelte`
- `dashboard/web/src/word/update.ts`
- `dashboard/web/src/word/wordAdapter.ts`
- `dashboard/web/test/word.test.ts`
- `tools/word-live-check.ps1`
- `crates/word/src/service.rs`

**Verification Step:**

Run:
```bash
cargo test -p merlit-word && cd dashboard/web && npm run build && npm test && npm run typecheck && npm run lint
```

Expected:
All pass.

**Notes:**

`getSelection().fields` does not find the field around the cursor: read the fields of the cursor's paragraph and compare locations (proven, in footnotes too). Keep the style and the automatic switch in the document settings. A hand edit is found by comparing the visible text with the one stored in the field data. Live check, under the rule below: edit a citation with the cursor in it, change the style, type over a citation and Update.

**Running without the user:** this run is unattended (`02-plan/plan.md`, "Running without stops"). Never wait for an answer or a click. For a choice left open, follow `01-grill/resume.md` and the specs, else take the simplest option that keeps the user's data safe, and write it in Review Notes. Stop only for a permission denial, a danger to the user's real files, or a needed change to the agreed specs. Never report failing work as done.

Live check in Word: only when Word is not already running and the desktop is reachable, with a time limit, always cleaning up. If it cannot run, write "not run" and the reason in Review Notes and go on. A defect of the feature that it shows is fixed before the ticket is done.
