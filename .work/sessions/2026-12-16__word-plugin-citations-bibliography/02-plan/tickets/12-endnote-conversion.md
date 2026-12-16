# Ticket 12: endnote-conversion

**Acceptance Criteria:**
- [ ] `word-citations/Preview before converting`
- [ ] `word-citations/Confirmed conversion`
- [ ] `word-citations/Cancelled conversion`
- [ ] `word-citations/Unreadable EndNote citation`
- [ ] Citations in the body, footnotes and endnotes are converted, in both EndNote forms (details in the field code, and in the field data)
- [ ] EndNote's own bibliography is replaced by the Document bibliography at the same place; when unreadable citations remain, it is kept as well
- [ ] Everything else in the document package is kept byte for byte, apart from the parts that hold citations
- [ ] A document with no EndNote citation, or one that cannot be read, is refused with the reason
- [ ] A file over the size or entry limits, or with a document type declaration in its XML, is refused (tested with made-up files)

**Files to Touch:**
- `crates/word/Cargo.toml`
- `Cargo.lock`
- `crates/word/src/endnote.rs`
- `crates/word/src/docx.rs`
- `crates/word/src/service.rs`
- `crates/word/tests/endnote.rs`
- `crates/word/tests/data/`
- `dashboard/web/src/word/Convert.svelte`
- `dashboard/web/src/word/wordAdapter.ts`
- `dashboard/web/test/word.test.ts`

**Verification Step:**

Run:
```bash
cargo test -p merlit-word && cd dashboard/web && npm run build && npm test && npm run typecheck && npm run lint
```

Expected:
All pass. Then a live check in Word through the debug HTTP mode on a made-up EndNote document: the copy opens, the original is unchanged.

**Notes:**

The pane sends the file from `getFileAsync`; Rust converts it; `createDocument(base64).open()` opens the copy (proven). Fields nest (`EN.CITE` holds `EN.CITE.DATA`) and split over runs, so parse the field structure, not text. `<Pages>` before `<record>` is the cited page; `<pages>` inside `<record>` is the article's range. Add unmatched works only after the copy was built. Merlit writes field data as base64 of UTF-16LE in `w:fldData`, as Word does. Test documents are made up; check one real EndNote document of the user by hand, never commit it.
