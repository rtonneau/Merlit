# Ticket 09: word-insert

**Status:** ✅ Done

## Local Test Result

`cargo test -p merlit-core && cargo test -p merlit-dashboard && cargo test -p merlit-word && cd dashboard/web && npm run build && npm test && npm run typecheck && npm run lint`: exit 0. 288 core, 246 dashboard (1 ignored), 19 word and 191 web tests pass; typecheck and lint clean. Output: `.scratch/tests/2026-12-16__word-plugin-citations-bibliography/evidence/09-verify.log`.

Also run: `cargo test -p merlit-cite` (16 pass), `cargo test -p merlit --test word` (6 pass), clippy on core, word and cite (no warning in the new code), `cargo check --release -p merlit-word` (compiles without the live check). Not run: the full workspace tests.

**Live check in Word: run, 17 checks pass, 1 not run** (`pwsh tools/word-live-check.ps1`; `evidence/09-word-live-check.log`, `09-report-*.jsonl`, `09-requests.log`, `09-live-check.docx`). Over plain HTTP, with made-up data:
- The pane loads and works behind the guard: Word asks for the page with `Sec-Fetch-Site: none` and nothing was refused. No other Microsoft host was needed; the policy is unchanged.
- A citation of two works in the text and one in a footnote: after save, end of Word and opening again, both keep data and text, and the footnote counts first.
- Not run: the ribbon icons. The screen was locked, Word drew no ribbon and never asked for them. The script checks them when the screen is not locked.

Afterwards no Word and no service process was left, and the `WEF\Developer` key, which was not there before, is gone.

## Review Notes

Base: `f01a4e7b5abd54aea3d33c4a7c38b6afc33c3b70`; no pre-existing changes but the gps session config. Corrections used: 0.

**Format** (`crates/core/src/document_citation.rs`, TypeScript generated): field code ` ADDIN MERLIT.CITE `, data `{"version": 1, "text", "items": [{"key", "page"?, "prefix"?, "suffix"?, "hide_author", "work": {"kind", "fields"}}]}`. `text` is the visible text as written, for the hand-edit check of ticket 11. `/api/format` reads the same items. The version is a literal type in TypeScript, so raising it in Rust breaks the type check of the pane until that is changed too.

**Nothing private in the document:** `WorkDetails::to_carry` keeps a fixed list of fields, those a style can show (no `note`, `file`, `keywords`, `abstract`), and a `url` only of the web. `/api/format` gives only these. A test formats the made-up works in all ten styles from the reduced details: same text.

**Newer or unreadable data** is never written to and is told in the pane. Fields of other tools are recognised by their code and never touched; inside one the insert is refused, at its edge the citation goes behind (or before) it.

**The live check found two defects of the proven calls, fixed:**
- After `insertField('End', 'Addin', ...)` the field has no result part: `field.result.insertText` writes the text *behind* the field. The field is now made as a `Quote` field and its code changed to ours. The "proven" note in `01-grill/resume.md` is wrong on this.
- At the end of a result the cursor is still in the field, also with `result.getRange('After')`: a second citation would be nested in the first. `field.select('End')` leaves the field.

**Choices:**
- Style: APA for every document until ticket 11 (`STYLE` in `document.ts`, `shortcut:` comment), formatted on its own, so a numeric style would always give 1.
- Inserted behind the selection; no selected text is replaced. Refused in headers, footers and text boxes. An insert that fails removes its field.
- `missing` in the search answer follows the rules of the References view; `date`, `journaltitle` and `institution` stand for `year`, `journal` and `school`.
- The pane needs WordApi 1.5, and says so in an older Word.

**Beyond "Files to Touch":** `crates/word/src/library.rs` (shared format, `missing`), `crates/word/src/lib.rs`, `crates/word/src/check.rs` (debug builds only: `--check <folder>`), `dashboard/web/src/word/service.ts`, `main.ts`, `tools/word-live-check.js` (the steps; they press the pane's own buttons and are in no build), `crates/cite/tests/styles.rs`.

**For ticket 10:** `WordDocument.citations()` gives the data in document order, footnotes and endnotes included (few round trips: `merged`). Updating needs the fields and their visible text beside it.

**For ticket 13:** base64 in `w:fldData` must end with a line end, as Word writes it; without one Word cuts the data on loading, down to one byte (tried with lengths of every remainder).

**For tickets 10 and 11, live check:** the pane opens by itself when Word *starts* with the document, not after `Documents.Open`.

**Limits:** citations already inside text boxes or headers are not counted. Not tried live: HTTPS, endnotes, small capitals, track changes with the new way to make the field.

**Acceptance (parent):** Word-facing code and data format read, verification re-run, all pass; live check in Word passed (17 checks), the registry key and Word checked clean by the parent. Not run: ribbon icons (screen locked).

## Blockers / Challenges

None that blocks. Open: the ribbon icons in Word, see above; run `tools/word-live-check.ps1` once with the screen unlocked.

## Commits

- f4b6e3c feat: insert citations from the Word pane (ticket 09)

## Time Spent

34m (ticket-start.js to ticket-complete.js)
