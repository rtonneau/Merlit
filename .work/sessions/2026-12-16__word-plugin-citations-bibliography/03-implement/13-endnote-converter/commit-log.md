# Ticket 13: endnote-converter

**Status:** ✅ Done

## Local Test Result

`cargo test -p merlit-word`: exit 0. 27 unit tests and 12 new converter tests (`crates/word/tests/endnote.rs`) pass. Output: `.scratch/tests/2026-12-16__word-plugin-citations-bibliography/evidence/13-verify.log`.

Also run: clippy on `merlit-word` (no warning in the new code). One-off, not kept: a made-up document of 3000 citations of 3000 works converts in 7 s in a debug build; an earlier output of the same kind was read whole by Python's `zipfile` and `lxml`. Not run: the full workspace tests, and no converted document was opened in Word (no live check in this ticket; ticket 14 has one).

## Review Notes

Base: `23582bcb707acd01c5d2b2f421bb24be059c0a0b`; no pre-existing changes but the gps session config. Corrections used: 1.

**How it works**
- `merlit_word::endnote::convert(file, cards, refs) -> Result<Conversion, String>`: no writes, no network. `Conversion` has `document`, `converted`, `matched`, `to_add` (with their keys), `left` (text, place, why), `asks` and `list_kept`.
- `docx.rs` reads the package, the XML by position and the structure of the fields. A part changes only by replacing single tags and run contents in their place, so tracked changes, links, tables and the formatting stay. Each changed part is parsed again before it is written; other entries are copied as they are compressed.
- A record is written as a RIS entry and read by the existing import (`references/import.rs`), so it passes the same cleaning; what goes into the document also passes `WorkDetails::to_carry`.

**For ticket 14**
- The visible text and the entries of the list stay as EndNote wrote them until the pane runs Update.
- `asks`: texts that Update will ask about (their `text` in the data differs on purpose): a text that is not EndNote's `DisplayText`, so changed by hand, and the forms Merlit has not, `Doe (2020)` (`AuthorYear`) and no year (`ExcludeYear`).
- `matched` keeps the document's own details as copy under the key of the base; Update puts those of the base. A work of a citation marked as deleted is also in `to_add`.

**Choices**
- The list of works becomes the bibliography by putting its paragraphs into the content control, without the field. Text beside it in the first or last paragraph stays outside, a section break too. Kept, with an empty Document bibliography before it, when a citation is left anywhere (also in a header) or the list has another form (a table, half deleted); `list_kept` says why. A document without a list gets none.
- Left and listed: citations in headers, footers, comments and text boxes, with no record or title, with no visible text, half deleted by a tracked change, with another field in the text. Links to EndNote's list inside a citation are taken away, their text stays.
- Matching by title and year follows `references::find`, also when the DOIs differ, as the import does. Two new works of one title and year are one only with the same authors or DOI.
- Limits: file 100 MB, 10,000 entries, 128 MB of XML expanded, 256 levels, 5 million elements in a part. A document type declaration in any XML part is refused.

**Beyond "Files to Touch":** none. `zip`, `quick-xml` and `base64` were in `Cargo.lock` already; no new crate.

**Limits**
- Temporary citations typed as text (`{Doe, 2019 #7}` without a field) are not found.
- The EndNote format was taken from a public description, not from a real document: the check with one is in the plan, before merging.
- How Word gives a non-breaking hyphen of a visible text was not tried; if it differs, Update asks about that citation.

**Independent review (round 1)**, base 23582bc; its probe is in the scratch dir, `13-review/tests/r.rs`. Cited and article pages, cleaning of records, package limits, scope: no defect. Seven findings, all accepted, for correction pass 1, each with a test:

1. P2 `docx.rs:125` overlapping zip entries blow up the output (40 KB to 5.4 MB, and far more): refuse when the compressed sizes add up to more than the file, or data ranges overlap.
2. P2 `docx.rs:203,229` two byte order marks: panic. Refuse the second, use a checked `get` for slices.
3. P2 quadratic time on small files: 16,000 unended `EN.CITE` fields (228 s), many `xmlns:` with many paragraphs, 40,000 attributes on a `w:t`, 4,000 `EN.REFLIST`. Limit field nesting, attributes and namespace declarations per tag, and lists (or scan only the paragraph's own items); test `fldChar` before reading attributes. Refuse or stay fast: no input within the limits may take more than some seconds.
4. P2 `endnote.rs:442` a citation whose visible part holds something else than text (drawing, footnote mark, equation) is converted without a word, and Update would remove it: leave it and list it.
5. P2 `endnote.rs:560` an equation (or other content that is no run) beside the list in its first or last paragraph goes into the bibliography control, where Update rewrites it: keep the list and say why.
6. P2 `endnote.rs:27,135` `ADDIN EN.SECTION.REFLIST` (one bibliography for each section) is ignored without a word. Merlit has one bibliography for the document, so keep such lists, make the Document bibliography as for a list that is kept, and report them in `list_kept`. Report any other `EN.` field that is not known too, rather than nothing.
7. P3 `crates/word/Cargo.toml` the new dependencies stand between a comment and its line.

Also close the gap: run converter output through the pane's own `isCitation` and `readCitation` (for example a small sample written by a Rust test and read by a web test).

**Correction pass 1** (all seven findings and the gap; `cargo test -p merlit-word`: exit 0, 27 unit and 19 converter tests; web: `vitest run` 219 pass, typecheck and lint clean; log: `.scratch/tests/2026-12-16__word-plugin-citations-bibliography/evidence/13-verify-pass1.log`). Tests are in `crates/word/tests/endnote.rs`, last block.
1. `docx.rs` `Package::read`: the data ranges of all entries are sorted; a file is refused when they overlap or their compressed sizes add up to more than the file (`entries_that_share_their_bytes_are_refused`: 200 entries on one 1 MB part, file under 100 KB).
2. `Xml::parse`: a second byte order mark is refused; the name slice is a checked `get` that must equal the reader's name (`a_second_byte_order_mark_is_refused_not_a_panic`).
3. Time: `Xml::parse` now uses the plain reader with its own namespace stack, so the limits are met before the reader pays for them: 512 attributes per tag, 512 namespaces in force, 64 fields inside one another (`Fields::begin`), and attributes are read without the quadratic duplicate check. `fldChar` is tested before its attribute is read. Only the first list of works is converted; any other stays (so 4,000 lists cost nothing). `visible()` marks the code items once instead of a search per item. New works are found by a hash of title and year and of DOI, and matched keys by a set (before: a scan of all works for each). Measured in a debug build, before to after: 16,000 unended fields 228 s to refused in 0.15 s; 40,000 attributes 8.7 s to refused in 27 ms; 16,000 namespaces 10.5 s to refused in 14 ms; 4,000 lists to 0.27 s; 4,000 links in one citation 0.56 s to 0.2 s; 2,000 distinct works 1.4 s (unchanged: mostly the key search of `free_key` in core, linear for works with the same author and year, left as it is). `input_that_would_take_quadratic_time_is_refused_or_fast` checks each case and a total under 30 s.
4. `Of::only_text`: between the separate mark and the end of a citation only text, runs, tracked-change wrappers, links to EndNote's list and paragraph marks may stand; a picture, note mark, symbol, equation, text box or other element leaves the citation as it was, listed in `left` (`a_citation_whose_text_holds_more_than_text_is_left_and_listed`). The older test of a text box inside a citation now expects it left.
5. `Of::list`: runs of the first and last paragraph are told apart as before; now any other element beside the list there (an equation, a content control, a smart tag) makes the list stay, with the reason in `list_kept` (`an_equation_beside_the_list_keeps_the_list`).
6. `EN.SECTION.REFLIST` is kept with an empty Document bibliography before it and `list_kept` says why; a second list of any kind stays and is said. Any other `EN.` field not inside a known one (for example `EN.LAYOUT`) goes to `left` with its name; a document with only such a field is no longer "no EndNote citation" (`lists_for_each_section_and_other_fields_of_endnote_are_kept_and_reported`).
7. `crates/word/Cargo.toml`: each comment now stands directly over its own line(s).
- Gap: `what_the_converter_writes_is_what_the_pane_reads` writes a converted citation (field code and data) and compares it with `crates/word/tests/data/converted-citation.json` (`MERLIT_WRITE_FIXTURES=1` writes it again); `dashboard/web/test/convertedCitation.test.ts` reads that file through the pane's own `isCitation` and `readCitation`.
- Neighbours looked for: the code part of a citation (non-run content before the separate mark is refused by the same rule via `delete_code`), other slices (`text[...]` in `Xml` and `Of` are on offsets the parser made; the `cut` slice needs a non-empty paragraph, which holds the mark), other quadratic walks (`around()` is bounded by the field depth, `fields_in` by the span, `holding` by the one converted list). Not done: `disk::find` still scans the base for each distinct record (linear in the base, fine for thousands of works); `free_key` is core code.

**Independent review (round 2)**: all corrections hold, no findings; a made-up manuscript of 51 MB with 400 citations and nested tables of contents converts whole in 0.5 s.

**Acceptance (parent):** two independent reviews, all seven findings fixed, the second without findings; verification re-run, all pass. Not tried: a real EndNote document (on the list before merging).

## Blockers / Challenges

None.

## Commits

- c9d1454 feat: convert EndNote citations of a Word document (ticket 13)

## Time Spent

47m (ticket-start.js to ticket-complete.js)
