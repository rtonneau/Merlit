# Ticket 14: endnote-pane

**Status:** ✅ Done

## Local Test Result

`cargo test -p merlit-word && cargo test -p merlit-dashboard && cd dashboard/web && npm run build && npm test && npm run typecheck && npm run lint`: exit 0. 30 unit and 19 converter tests of `merlit-word`, 246 of `merlit-dashboard` (1 ignored), 223 web tests pass; typecheck and lint clean. Output: `.scratch/tests/2026-12-16__word-plugin-citations-bibliography/evidence/14-verify.log`.

**Live check in Word: run with the committed script, all 66 checks pass, 1 not run** (`evidence/14-word-live-check.log`, `14-report-convert.jsonl`, `14-report-converted.jsonl`, `14-live-check-converted.docx`). New, with a made-up EndNote document (three citations, EndNote's list, a picture that makes the file 7.7 MB, so it comes in two slices), and EndNote's own Word add-in loaded, which did not stand in the way:
- The preview names the matched work, the new one with every detail, and the text Update will ask about; cancelling adds nothing.
- A library that changed since the preview stops the conversion, with nothing added.
- Confirming adds the new work once and opens the copy, not saved, with three Merlit citations that look as before and the picture; the original is unchanged.
- The copy saved and opened again: its pane says to click Update; Update writes the citations with page and prefix, asks about `New (2011)`, and turns EndNote's list into the bibliography at its place.
- Not run: the ribbon icons (the screen is locked).

Afterwards the registry key, not there before, is gone, and no service or running Word is left. The pane was also looked at in Edge with a stub for Office (`evidence/14-pane-preview.png`, `14-pane-done.png`). Not run: the full workspace tests.

## Review Notes

Base: `e6635475e0270673d203a5a74894cd9f5b45b843`; no pre-existing changes but the gps session config. Corrections used: 0.

**How it works**
- `POST /api/convert/preview` and `POST /api/convert?preview=<id>` (`crates/word/src/convert.rs`) both get the Word file itself as their body, 100 MB at most as in the converter (the pane checks the same limit first; a test keeps the two in step). Nothing is kept in the service between them.
- The id of a preview is a hash of the file and of all it tells. Confirming converts again and compares: when anything of it differs, 409, nothing done, and the pane asks for a new preview. A change of the library that does not touch the conversion does not stop it.
- Order when confirmed: the copy is built, then all works are added in one `references::update` (lock, and the version read for the conversion), then the pane opens the copy. No write when there is no new work.
- The pane keeps the file of the preview and sends it again, so what was previewed is converted; it says that later changes do not come into the copy.
- When Word does not open the copy, or the answer is lost, the pane says that the works are, or may be, in the library and that a new preview adds none twice.
- Word leaves the add-in parts, where it also keeps document settings, out of the copy (seen live). So a converted document names no style, which any other document with Merlit citations does: by that the pane knows it, and says to choose the style and click Update. The texts in `asks` are shown there as "changed by hand", and Update asks about each.

**Acceptance Criteria**
- Preview before converting: `a_preview_writes_nothing_...` (Rust), `a conversion sends the previewed document...` (web), live.
- Confirmed conversion: the same tests, the route test with a file larger than other requests may be, live.
- Cancelled conversion: the same tests, live.
- A failure opens nothing and adds nothing: `what_was_not_previewed_or_fails_adds_nothing` (Rust), `a conversion that fails opens nothing...` (web). One exception, as the order in the ticket has it: when Word itself refuses to open the finished copy, the works are added already, and the pane says so.
- Which details are added: every field with its value and what is missing, checked against what is written to `references.bib`.

**Choices**
- The pane of the new window does not open by itself: the first window says to open it there (Home tab).
- The preview button is always shown; a document without EndNote citations is refused with the reason.
- `tools/word-live-check.ps1` works in a new folder for each run, removed when all passes (`-Keep` keeps it), so the file that the ended Word 307184 locks no longer stops it. To check the pane of the copy it puts the pane into the saved copy, since nobody can click the ribbon.

**Beyond "Files to Touch":** new `crates/word/src/convert.rs`, `dashboard/web/src/word/conversion.ts`; `docx.rs` and `endnote.rs` (a constant public, `Left` serialized), `lib.rs`, `library.rs` (one message shared), `document.ts` (the notice), `service.ts`, `tools/word-live-check.js`. `dto.rs` and the generated types did not need a change: the answers of the Word service are typed in `service.ts`, as before. The tests of the routes are in `service.rs`, not in `crates/word/tests/`.

**Limits**
- Opening the pane of the copy by its ribbon button was not tried (screen locked), nor a real EndNote document (on the list before merging), nor a document that mixes EndNote and Merlit citations: if its style did come along, the notice would not show in the copy, and only the first window says to click Update, nor a document near 100 MB in Word.

**Acceptance (parent):** conversion route read (nothing is added unless the confirmed preview still holds), verification re-run, all pass; live check in Word 66 of 66 with EndNote's add-in loaded. The parent rendered the pane in a browser with a stand-in for Word, light and dark: readable, no errors.

## Blockers / Challenges

None that blocks. The first run of the live check waited for a pane in the converted copy that never came: Word leaves add-in panes out of the copy (see Review Notes); the check now puts it in.

## Commits

- 43a2a86 feat: EndNote conversion in the Word pane (ticket 14)

## Time Spent

34m (ticket-start.js to ticket-complete.js)
