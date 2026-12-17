# Ticket 13: endnote-converter

**Acceptance Criteria:**
- [ ] Given a document and the papers and Listed references, the converter returns the works matched by DOI, else by title and year, the works to add, the citations it cannot read, and the converted document
- [ ] Citations in the body, footnotes and endnotes are converted, in both EndNote forms (details in the field code, and in the field data), with pages, prefixes and suffixes kept
- [ ] `word-citations/Unreadable EndNote citation`
- [ ] EndNote's own bibliography is replaced by the Document bibliography at the same place; when unreadable citations remain, it is kept as well
- [ ] Every part of the document package that holds no citation is kept byte for byte
- [ ] A document with no EndNote citation, or one that cannot be read, is refused with the reason
- [ ] A file over the size or entry limits, or with a document type declaration in its XML, is refused (tested with made-up files)
- [ ] The citations it writes are read back by the code of ticket 9 as Merlit's own

**Files to Touch:**
- `crates/word/Cargo.toml`
- `Cargo.lock`
- `crates/word/src/lib.rs`
- `crates/word/src/endnote.rs`
- `crates/word/src/docx.rs`
- `crates/word/tests/endnote.rs`
- `crates/word/tests/data/`

**Verification Step:**

Run:
```bash
cargo test -p merlit-word
```

Expected:
All tests pass.

**Notes:**

A pure function over bytes, with no Word and no writes to the Data root. Fields nest (`EN.CITE` holds `EN.CITE.DATA`) and split over runs, so parse the field structure, not text. `<Pages>` before `<record>` is the cited page; `<pages>` inside `<record>` is the article's range. Merlit writes field data as base64 of UTF-16LE in `w:fldData`, as Word does. Test documents are made up; never commit or copy a real one.

**Running without the user:** this run is unattended (`02-plan/plan.md`, "Running without stops"). Never wait for an answer or a click. For a choice left open, follow `01-grill/resume.md` and the specs, else take the simplest option that keeps the user's data safe, and write it in Review Notes. Stop only for a permission denial, a danger to the user's real files, or a needed change to the agreed specs. Never report failing work as done.
