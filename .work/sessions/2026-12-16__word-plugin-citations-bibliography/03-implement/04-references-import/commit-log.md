# Ticket 04: references-import

**Status:** ✅ Done

## Local Test Result

Verification Step (`cargo test -p merlit-core && cargo test -p merlit-dashboard references && cd dashboard/web && npm test && npm run typecheck && npm run lint`): exit 0. Core 286 passed, dashboard references 12 passed, web 183 passed, typecheck 0 errors, lint clean. Output: `.scratch/tests/2026-12-16__word-plugin-citations-bibliography/evidence/04-verify.log`.

Also run: `cargo test -p merlit-dashboard` (242 passed, 1 ignored helper), `cargo test -p merlit-cli references` (3 passed).

In a real browser (Edge, scratch Data root; `evidence/04-ui.txt`, `evidence/04-import.png`): preview, ticks, other forms held while the preview is open, `references.bib` changed by hand between preview and import (refused, new list shown, the entry that became a duplicate unticked, then imported), and a file of 4000 entries (preview 2 s, import 20 s, debug build).

## Review Notes

Base: `28708c3131480dc55b2388c1213f3474c9341289`; no pre-existing changes but the gps session config. Corrections used: 0.

Per criterion:
- `reference-list/Imported from a file`: server test `a_file_is_shown_first_and_only_the_confirmed_entries_are_saved`. `POST /api/references/import/preview` saves nothing; `POST /api/references/import` adds the confirmed entries in one `update`, all or none. Both are closed to agents and named in the Log.
- Exports: made-up EndNote, Zotero and Crossref style files in `tests/fixture-imports/`, written after the known shape of these exports; no real export was tried.
- Duplicates: same DOI (base, list, or earlier in the file) cannot be ticked; same title and year is shown as likely and not ticked. The server checks both again at the import.
- Encoding: UTF-8, else Windows-1252 with a notice; UTF-16, binary, damaged UTF-8 and bytes Windows-1252 does not define are refused with the reason. Other one-byte encodings cannot be told from Windows-1252, hence the notice to check the accents.

Choices left open by the ticket:
- Keys of the file are not kept: each entry gets `Surname_Year` like the other ways of adding (with a number once the 26 letters are used).
- Only bibliographic fields are taken (`KEPT` in `references/import.rs`); abstract, notes, keywords, attached file paths and month are dropped.
- Accents become Unicode; braces that protect capitals or an organisation, math and unknown commands stay.
- An entry that lacks details of its type is imported and shown as "missing: ..."; one without a title is unreadable. Conference papers become chapters, as for Crossref.
- Limit 5 MB per file.

Outside the files named: new `crates/core/src/references/import.rs` (BibTeX, encoding, TeX), routes in `lib.rs`, `link.rs`, `log.rs`, generated types. `Known.title` is now normalised once, not at each comparison. `valid_value` replaces the server's brace check, which let a value ending in a backslash through to an internal error.

Noticed, not changed: `bib::scan` counts lines from the start of the file for each entry, so a `references.bib` of thousands of entries is slow to read.

**Acceptance (parent):** parser and server code read, verification re-run, all pass. Parent fix: bib::scan counts lines without rescanning the text (slow on thousands of entries). Not tried: a real EndNote or Zotero export.

## Blockers / Challenges

None

## Commits

- 0a77768 feat: import BibTeX and RIS files into the Listed references (ticket 04)

## Time Spent

24m (ticket-start.js to ticket-complete.js)
