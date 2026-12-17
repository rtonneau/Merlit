# Ticket 15: docs-and-checks

**Status:** ✅ Done

## Local Test Result

`cargo test --workspace --locked` (with `--no-fail-fast`, `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0`): exit 0, 1478 passed, 0 failed, 4 ignored (a helper process, two that need the Hugging Face model, one doc example), no warning. Then `npm run build && npm test && npm run typecheck && npm run lint` in `dashboard/web`: exit 0, 223 tests. Output: `.scratch/tests/2026-12-16__word-plugin-citations-bibliography/evidence/15-workspace-tests.log`, `15-web.log`. `target` at 6.8 GB after the tests.

**Live check in Word** (`pwsh tools/word-live-check.ps1 -Keep`): exit 0, all 66 checks pass, 1 not run: the ribbon icons, because the screen is locked (`evidence/15-word-live-check.log`, `15-live-check-converted.docx`). It ran before the last text edits; only documentation and the Data root template changed after its build. Afterwards the registry key is gone, no service and no running Word is left (the ended Word 307184 of ticket 11 is still in the process list).

## Review Notes

Base: `35713a3ae90d64080478e9fe8e9405091dd6e93d`; no pre-existing changes but the gps session config. Corrections used: 0.

- **Documentation:** the guide for users is section 8 of `docs/INSTALL.md` (turn on, cite, EndNote, sharing, messages, limits, turn off, "Check the Word pane"); README has a short "References view" and "Cite in Word", `dashboard/README.md` the technical side. "Uninstall" starts with `merlit word disable`; "Update" says to stop the service by hand around an MSI or the installer, which do not do it.
- Commands, button labels and messages were compared with the source. Word's own "cannot load" text is described, not quoted: nobody has seen it here.
- AGENTS.md: `crates/cite`, `crates/word`, the new modules of `crates/cli`, the live check. Template: `references.bib` and `styles/` in the layout, and a section "Listed references": an agent reads them, never edits them, and never cites one as a paper. This follows the refusal of agents by the server.
- No code changed, so no new test. The changelog fragment is left to `/gps finish`, as the ticket says. Existing libraries get the new template text with `merlit data update`.

**Check before merging** (at the machine, in this order)

1. Unlock the screen, close Word, and run `pwsh tools/word-live-check.ps1` once (debug build needed): it then also checks the ribbon icons.
2. Install a release build with `./dashboard/install.ps1`: `merlit word enable` refuses a debug build and anything started by cargo.
3. `merlit word enable`, **Yes** in the window of Windows. Try **No** once too: nothing may stay (`merlit word status` says `off`).
4. Start Word: the Merlit button with its icon on the Home tab, and the pane **over HTTPS**. This is the one open question of the design; all tests used plain HTTP. If Word refuses the certificate, plain HTTP on this computer is the proven fallback: do not merge as it is.
5. In a new document: insert, footnote, **endnote**, bibliography, move a citation, Update, change the style; track changes on; add a CSL file with the file window; look at the pane itself, in light and dark. Not tried: a bibliography in a table cell, two copies of it.
6. Save, and open the document on a computer without Merlit: it must read and print the same.
7. Open in Merlit from the pane, with the window closed and open: does it come to the front of Word?
8. Convert a copy of **one real EndNote document** and compare: texts, pages, list. The format was taken from a public description; not tried either: one with EndNote and Merlit citations mixed, one near 100 MB. Open the pane in the new window with the ribbon button.
9. Import one real BibTeX or RIS export of EndNote or Zotero in the References view (only made-up files were tried).
10. Settings > Word pane: switch off and on there too. `merlit doctor` shows three `ok` lines for Word.
11. Sign out and in, do not start Merlit: the pane works, and no console window stays open.
12. With the pane on, run `./dashboard/install.ps1` again (later `merlit self-update`, and an MSI): the service stops and comes back.
13. `merlit word disable`, **Yes**: `merlit word status` says `off`, the button is gone after a new start of Word, documents are unchanged.
14. macOS and Linux were not built: see that the CI of the pull request is green.

**Good to know** (choices of tickets 01 to 14)
- An update is never marked by Track Changes; a newer or damaged citation blocks the update of that document, with the reason.
- If the question of Windows is not answered in two minutes, the pane is not turned on and one file stays, so that `merlit word disable` can clear a late Yes.
- The registration of the add-in is the route Microsoft intends for development. The certificate lasts two years.
- Agents may not change the references or the Word pane setting.
- Bundled styles are CC BY-SA 3.0 and named in the README.

**Acceptance (parent):** documentation read against the program; the parent ran the full workspace suite (1478 passed, 0 failed) and the front end (223) itself.

## Blockers / Challenges

None that blocks. The ribbon icons need an unlocked screen, as in tickets 09 to 14.

## Commits

- 67b48d5 docs: Word pane, References view and checks (ticket 15)

## Time Spent

15m (ticket-start.js to ticket-complete.js)
