# Ticket 10: word-update

**Status:** ✅ Done

## Local Test Result

`cargo test -p merlit-word && cd dashboard/web && npm run build && npm test && npm run typecheck && npm run lint`: exit 0. 21 word and 200 web tests pass; typecheck and lint clean. Output: `.scratch/tests/2026-12-16__word-plugin-citations-bibliography/evidence/10-verify.log`. Not run: the full workspace tests.

**Live check in Word: run, all 33 checks pass, 1 not run** (`pwsh tools/word-live-check.ps1`; `evidence/10-word-live-check.log`, `10-report-update.jsonl`, `10-live-check-update.docx`). New, in a second document, with the real service:
- Three citations, one in a footnote, and the bibliography; one moved: the numbers (IEEE) and the bibliography follow the document order.
- An update is one step of Word's undo. A write that fails half-way leaves text, data and bibliography as they were, with track changes off and on.
- With track changes on, an update marks nothing, and a tracked insert that is then rejected is gone whole.
- A text changed by hand stays; a deleted bibliography does not come back; spacing and colour the user gave its paragraphs stay; the EndNote citation is as it was.
- 303 citations and 303 entries: reading 0.4 s, nothing to change 1 s, the first update 5 s (all rewritten, the bibliography filled). Moving one so that **every** number changes: 7, 10, 13, 17 s for four in a row.
- Not run: the ribbon icons (the screen is locked).

Afterwards no Word and no service process was left, and the registry key, not there before, is gone.

## Review Notes

Base: `f55546194fee9b3c43078b9ff6b1a9328225d1a5`; no pre-existing changes but the gps session config. Corrections used: 0.

**How it works** (`dashboard/web/src/word/update.ts`): read the document, format all of it, compare, write only what differs. `write` reads again first; if a citation or the bibliography changed meanwhile, nothing is written and it starts over, three times at most. Fields are written by Word's own handle to them, never by position: tried live, a handle stays with its citation when another is deleted, and fails when its own is gone. The pane does one thing at a time.

**What is guaranteed when a write fails:** all changes go in one batch, which Word takes as one undo step. After a failure the document is read; if it changed, that one step is undone and the document read again. Only if that does not give back what was read, the pane says so and advises Undo or closing without saving. When nothing was written, nothing is undone, so no step of the user is lost.

**Choices:**
- A citation of a newer or unreadable format: the whole update is refused with the reason, since no number or list could be right. Inserting still works. One that is marked as deleted is not counted and not in the way.
- An update is never tracked, also with track changes on, and the pane says so. A rejected number would no longer agree with the data of its citation, and deleted entries would pile up in the bibliography. Inserts stay tracked.
- A text changed by hand: left as it is, told in the pane; its works count (ticket 11 asks).
- Bibliography: content control tagged `MERLIT.BIBLIOGRAPHY` (`document.ts`), made below the paragraph of the cursor, in the Normal style. Refused in notes, headers, text boxes, fields, and when there is one. Text typed into it is replaced when an entry changes; the button's tip says so. Copies are all kept up to date and the pane asks to delete those not needed. When no citation is left it becomes empty.
- After an insert whose update fails, the citation stays and the pane says the document was not updated.
- The pane now needs WordApiDesktop 1.4 (for undo), else it says that Word is too old.

**Bibliography as Word's XML** (`bibliography.ts`, not in "Files to Touch"): entry by entry, 300 took 8 s and more each time; written at once it takes 0.5 s. Each paragraph stays with its work, so it keeps its form. This file's XML part is only tested live: the web tests have no XML parser.

**Tests:** `Opened without Merlit`, `Ingested paper takes over` and `Changed details` are in `crates/word/src/library.rs`; the others in `word.test.ts`. `service.rs` needed no change.

**For ticket 11:** switching the style rewrites a citation only when its text changes: `1` to a superscript `1` needs a forced write. The hanging indent is set only when the bibliography is made. A citation that is wholly italic, bold or superscript is taken as the user's formatting and keeps it.

**For ticket 13:** a converted document needs the same tag, with a paragraph behind the control.

**Limits:**
- Word itself gets slower with each text replaced in one session (the same edits sent from outside the pane are as slow). So repeated renumbering of hundreds of citations grows by about 3 s each time; opening the document again helps. Turning automatic updating off (ticket 11) is the way out.
- A citation in a note whose mark is marked as deleted still counts.
- Not tried live: a bibliography in a table cell, two copies of it, endnotes, HTTPS.

**Acceptance (parent):** update logic and XML writing read (built with the DOM, so text cannot become markup), verification re-run, all pass; live check in Word 33 of 33; registry and Word checked clean. Choices accepted: newer or unreadable data blocks an update with its reason; updates are never tracked changes; a recent Microsoft 365 Word is needed.

## Blockers / Challenges

None that blocks. Open: the ribbon icons, as in ticket 09 (screen locked).

## Commits

- e04eb76 feat: bibliography and whole-document update in Word (ticket 10)

## Time Spent

1h 31m (ticket-start.js to ticket-complete.js)
