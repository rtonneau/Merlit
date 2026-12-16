# Ticket 10: word-update

**Acceptance Criteria:**
- [ ] `word-citations/Moved citations are renumbered`
- [ ] `word-citations/Changed details reach the document`
- [ ] `word-citations/Failed update changes nothing`
- [ ] `word-citations/Opened without Merlit`: a test formats a document from its stored data alone, with an empty base, and gets the same text
- [ ] `reference-list/Ingested paper takes over`: Update uses the paper's details
- [ ] The whole document is updated after each insert, and on the Update button
- [ ] The bibliography is inserted at the cursor on request and kept in one tagged content control

**Files to Touch:**
- `crates/word/src/service.rs`
- `dashboard/web/src/word/Pane.svelte`
- `dashboard/web/src/word/update.ts`
- `dashboard/web/src/word/wordAdapter.ts`
- `dashboard/web/src/word/fakeDocument.ts`
- `dashboard/web/test/word.test.ts`
- `tools/word-live-check.ps1`

**Verification Step:**

Run:
```bash
cargo test -p merlit-word && cd dashboard/web && npm run build && npm test && npm run typecheck && npm run lint
```

Expected:
All pass.

**Notes:**

Compute everything first, then write in one `Word.run`, and only the citations whose text or data changed: 100 citations took about 4 s to insert and 0.7 s to update. `compareLocationWith` orders footnotes against the body (proven). Live check, under the plan's rule for live checks: three citations, one in a footnote, and the bibliography; move one and Update; the numbers follow the document order.
