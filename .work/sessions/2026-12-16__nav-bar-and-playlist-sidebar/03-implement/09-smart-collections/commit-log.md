# Ticket 09: smart-collections

**Status:** ✅ Done

## Local Test Result

`cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build`: 12 test files, 152 tests passed (3 new in `test/collections.test.ts`, one runs `smart-filter-cases.json`); svelte-check 0 errors, 0 warnings; eslint clean; build ok.

Browser check: `.scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/09-smart-collections.mjs` (after `npm run build` and `cargo build -p merlit`): 34 checks, ALL OK; screenshots `evidence/09-*.png`. Covers save inside a hand-picked Collection (place defaults to the open one) and at the top level, narrowing an open Smart collection (file unchanged), edit filters (matching within the parent, Save off with no filter, full text off), cancel, leaving with unsaved filters (question; cancel keeps the edit), Save to it, Save as new, side bar marks.

After the parent's corrections: 152 web tests, typecheck, lint and build pass; browser 05 (95), 06 (33), 08 (66) and 09 (38 checks) ALL OK. The selectors of 05 and 08 were updated for the new 'smart' mark and title of the rows, the only cause of their first failures.

## Review Notes

Base: dd58730f1f3dbc6d70df8fb1c3a27d87e9d9609a. Pre-existing changes: only the session files under .work/ (owned by the gps scripts).

All six criteria checked in the browser and by tests. Beyond the ticket's file list, `src/screen/screen.ts` `unsaved()` now also asks the Library's controls (it only asked the paper view), so the nav bar, the side bar and the App window's close ask before dropping edited filters. The "tag no longer exists" mark was checked with a Smart collection saved on a tag absent from the tag list (written into `collections.toml`), not by deleting the tag in the Tags view; the server computes `tag_missing` the same way for both.

Parent's note to the implementer: a browser driver is available. .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/lib.mjs (playwright-core, Chrome; a sandbox Data root from tests/fixture, its own state and config folders) and the examples .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/*.mjs. Run the ticket's browser check with a script of that folder named 09-*.mjs (build the web front end, then `cargo build -p merlit`, first; stop the servers you start), and save its screenshots in .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/evidence/. Files you write use LF line endings.

Parent's review, one correction pass: (1) the place chosen in the save form was reset by the 10 s reload of the Collections; (2) a click on a tag or an author dropped edited filters without asking, so App.svelte showLibraryFiltered now asks, which also covers an open paper with unsaved card input; (3) an agent's search or filters end an unchanged edit instead of failing with a misleading error; (4) saved text with outer spaces no longer counts as edited; (5) an edited Collection deleted elsewhere no longer leaves the full-text search off. The tag is now really removed in the Tags view in the browser check. Accepted: all six criteria hold.

## Blockers / Challenges

None

## Commits

- 1077d7c feat: Smart collections saved and edited from the Library (ticket 09)

## Time Spent

20m (ticket-start.js to ticket-complete.js)
