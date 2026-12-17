# Ticket 11: word-edit-styles

**Status:** ✅ Done

## Local Test Result

`cargo test -p merlit-word && cd dashboard/web && npm run build && npm test && npm run typecheck && npm run lint`: exit 0. 25 word and 211 web tests pass; typecheck and lint clean. Output: `.scratch/tests/2026-12-16__word-plugin-citations-bibliography/evidence/11-verify.log`.

Also run, since shared code moved: the tests of `merlit-core` (288), `merlit-cli` (152), `merlit-cite` (16), `merlit-dashboard` (246, 1 ignored) and `cargo test -p merlit --test word` (6), all pass. Clippy: no warning in the new code. Not run: the full workspace tests.

**Live check in Word: run, all 54 checks pass, 1 not run** (`evidence/11-word-live-check.log`, `11-report-styles.jsonl`, `11-report-missing.jsonl`, `11-live-check-styles.docx`). Run from a copy of `tools/word-live-check.ps1` that differs only in its folder, see Challenges. New, in a third document:
- The cursor in a citation fills the form, in a footnote too; a saved change touches that paragraph only; what was typed stays when the cursor leaves.
- APA, Nature, APA, Nature, IEEE, APA: superscript comes and goes, the italic the user gave one citation stays, bibliography and indents are as at the start. The same with an added style that is italic as a whole and has no hanging indent.
- A CSL file added from the pane (given as `../My italic.csl`, stored as `styles/My-italic.csl`), a bad one refused; a style without a bibliography.
- Typing over a citation: asked; kept, told, not asked again, not renumbered; saved in the pane, or replaced.
- A work from elsewhere offered and added to `references.bib`; automatic updating off; the settings after save and opening again; a missing style blocks everything until another is chosen.
- A write that fails behind a note leaves text, notes, bibliography and settings as they were.
- Not run: the ribbon icons (the screen is locked).

Afterwards the registry key, not there before, is gone, and no service was left.

## Review Notes

Base: `5aff824aa505167e275513b92f92ad31d0806cd1`; no pre-existing changes but the gps session config. Corrections used: 1.

**How it works**
- Settings (`MERLIT.DOCUMENT` in Word's document settings): the style, automatic updating, and which bibliography lines the style formats as a whole. They are written with the update itself, so a style that cannot format a work changes nothing. A document without a style takes the one chosen last in the pane, else APA, and names it from then on.
- Formatting of the style or of the user: the data of a citation now has `look` (what the style made of the whole text) and `user_look` (what of that the text had from the user already). Optional fields, so the format stays version 1. After a switch every citation and line is written again, also when its text stays.
- Hand edits: Update writes the rest and asks about each, or all. "Keep" is stored as `kept` in the data of the citation. Saving a kept citation in the pane lets Merlit write it again. Citations with the same data and the same typed text share one answer.
- Editing goes through the normal update, so it is one write with it. The citation is found again by its data and text; when it cannot be told from another, nothing is changed and the pane says so.
- A work only the document has: added with the key its citations use, through `merlit_cli::references::update`. The duplicate rules, the field check and the key check moved from `dashboard/src/references.rs` to `crates/cli/src/references.rs`; both callers use them. Missing details do not stop it, as for an import. Private fields (`note`, `file`) in a document are dropped.
- CSL file: checked first, 2 MB at most, letters, digits and `._-` in its name, written through a temporary file. Another file of that name (case ignored) is never replaced: 409, the user renames his file.

**Choices**
- With automatic updating off, a new citation in a numeric style shows 1 until Update; a changed one gets its right number. The pane says to click Update.
- Adding a style does not switch to it. A kept text also stays through a change of style.
- An unreadable or newer citation blocks editing and switching, as it blocks updating (ticket 10).

**Defect of ticket 10, found live and fixed:** after Office's own `undo`, which takes back a failed write, a further Undo by the user mixed up the footnotes and hung or crashed Word. Merlit now clears Word's undo list after that (only after a failed write), and puts back the notes that Word's undo leaves changed.

**Beyond "Files to Touch":** `crates/word/src/styles.rs`, `library.rs`, `lib.rs`; `crates/cli/src/references.rs`; `crates/core/src/document_citation.rs`, `references/import.rs` (`listed_kind`); `crates/cite/src/styles.rs` (a constant made public); `dashboard/src/references.rs`, `dto.rs` and the generated types; `bibliography.ts`, `document.ts`, `fakeDocument.ts`, `service.ts`, `tools/word-live-check.js`.

**For ticket 13:** a converted document may set `MERLIT.DOCUMENT`; without it, it takes the style chosen last. Nothing else is needed for `look`.

**Limits**
- Ctrl+Z after an update that changed both a bibliography and notes: Word takes back the text and the bibliography but not the notes, and the list of earlier steps ends there. Ctrl+Z after a change of style leaves the new style named. In both cases Update puts the document in order.
- The user's italic on a whole bibliography line is lost by a style that itself makes the whole line italic and then a switch.
- Formatting the user gave to part of a citation is lost when it is written again, as before.
- 300 citations: 9 s for the first update, 10 to 19 s for each full renumbering, about as in ticket 10.
- Not tried live: HTTPS, endnotes, the file window of the CSL button (the file was given by script). The look of the new parts of the pane was not seen by anybody, since the screen is locked.

**Independent review (round 1)**, base 5aff824. Write routes, shared duplicate code, untrusted text, keep and replace: no defect. Four findings accepted, for correction pass 1:

1. P2 `dashboard/web/src/word/update.ts`, `locate()`: with two identical citations in `seen`, one deleted since, Save rewrites the other. When the state differs, refuse also when `seen` itself holds more than one citation equal to `seen[index]`. Test: two twins, one deleted.
2. P2 `dashboard/web/src/word/wordAdapter.ts`, catch in `write` and `takeBack()`: an error before the first change (`open()`, `paragraphOfCursor`, `rewritten`) starts `takeBack`, which can undo and overwrite what the user typed meanwhile and clears the undo list. Set a flag just before the first change is queued; call `takeBack` only when it is set, else rethrow. Test it as near to the adapter as possible (a fake `Word.run` context, or live).
3. P3 `takeBack()`: `putRuns(..., LOOKS)` drops the user's own formatting of note citations. Pass only what the failed write's style added. Extend the live failure step with a note citation the user made italic.
4. P3 `update.ts`, `if (edit?.only) return out;`: an edit with automatic updating off does not store the style it used in a document that names none. Set `changes.settings`.

**Correction pass 1 (done)**
1. `locate()` also refuses when `seen` holds another citation equal to `seen[index]`. Test: two twins, one deleted (`word.test.ts`).
2. `write` is now `writeOrTakeBack` (exported, `wordAdapter.ts`): a flag is set just before the first change is queued; `takeBack` runs only when it is set, else the error is rethrown. Test with a fake `Word.run` context that fails in `open()`: one run, `read` never called, no undo.
3. `takeBack` passes `putRuns` only what the failed write's style added (the `look` of the new data without its `user_look`), not all `LOOKS`; it needs `changes`, so `takeBack` takes them. Not covered by a unit test (needs Word's own undo); the live failure step now makes the first note citation italic first, and checks the fonts are as before and then removes the italic.
4. With `edit.only` and no style named in the document, `changes.settings` now holds the style used. Test: automatic updating off, document without style.

Verification after the pass: `cargo test -p merlit-word` (25) and `npm run build && npm test` (214) `&& npm run typecheck && npm run lint`: exit 0 (`evidence/11-verify-2.log`). Live check in Word: all 54 checks pass, ribbon icons not run (screen locked) (`evidence/11-word-live-check-2.log`, `11-report-styles-2.jsonl`, `11-live-check-styles-2.docx`). Run from a copy of `tools/word-live-check.ps1` that differs only in its folder (`.scratch/word-live-check-b`, since removed), because Word process 307184 (ended) still locks `.scratch/word-live-check/live-check-styles.docx`; the original script failed on that at its first line. Afterwards no registry value, no service and no running Word. `target` is at 6.1 GB.

**Independent review (round 2)**: the four corrections are right; no P0-P2. P3 (the unit test of the flag covers a failure in `open()` only): left, the live check covers the later path.

**Acceptance (parent):** two independent reviews, all findings fixed; verification re-run, all pass; live check in Word 54 of 54. Not run: ribbon icons, and nobody has seen the new parts of the pane on screen (screen locked).

## Blockers / Challenges

None that blocks.

- Word hung or crashed several times while I looked for the undo defect. Only those Word processes, started by the check and holding only its document, were ended, by id. One of them (307184) has ended but Windows still lists it, and it locks `.scratch/word-live-check/live-check-styles.docx`: until it is gone (at the latest after a restart), `tools/word-live-check.ps1` cannot empty its folder. The script now ignores ended Word processes.
- `target` is at 7.7 GB of the 8 GB allowed: clean before the next ticket builds.
- Open: the ribbon icons, as in tickets 09 and 10.

## Commits

- 268a5be feat: edit citations and choose the style per document (ticket 11)

## Time Spent

1h 35m (ticket-start.js to ticket-complete.js)
