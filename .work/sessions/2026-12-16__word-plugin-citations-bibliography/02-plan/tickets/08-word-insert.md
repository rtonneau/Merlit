# Ticket 08: word-insert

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

**Verification Step:**

Run:
```bash
cargo test -p merlit-core && cargo test -p merlit-dashboard && cargo test -p merlit-word && cd dashboard/web && npm run build && npm test && npm run typecheck && npm run lint
```

Expected:
All pass. Then a live check in Word through the debug HTTP mode: insert a citation of two works in the body and one in a footnote, save, reopen: both keep their data.

**Notes:**

Proven calls: `insertField('End', 'Addin', ...)`, then `field.data` and `field.result.insertText`. Here an inserted citation is formatted on its own; ticket 9 formats the whole document. All Office.js calls stay in `wordAdapter.ts`. For the live check, register the debug manifest and remove it afterwards; close only documents the check opened.
