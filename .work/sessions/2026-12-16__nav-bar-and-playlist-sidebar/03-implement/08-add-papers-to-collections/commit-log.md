# Ticket 08: add-papers-to-collections

**Status:** ✅ Done

## Local Test Result

`cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build`: exit 0. 12 test files, 149 tests passed (5 new in
`test/collections.test.ts`: `actedOn`, `pickedTree`, `holdsAll`, `changePapers`); svelte-check 0 errors, 0 warnings; eslint clean; build ok. Output:
`.scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/evidence/08-verification.txt`.

Browser check: `node .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/08-add-papers.mjs` (front end built, `cargo build -p merlit`, sandbox Data root
from tests/fixture plus three papers and four Collections; server stopped at the end): 61 checks, ALL OK. Output `evidence/08-browser.txt`, screenshots
`evidence/08-ticked-menu.png`, `08-dragged.png`, `08-right-click.png`, `08-remove-refused.png`, `08-paper-menu.png`, `08-final.png`. It covers ticked rows (header box, indeterminate,
a filter-hidden ticked row not added, ticks cleared on another entry), drag of one row and of ticked rows, a drop on a Smart collection and on fixed entries (file unchanged),
right-click, Remove from this collection (refusal names 'Inner'), the paper view menu, a click and Enter on a row, and each menu by keyboard only (Enter/Space, arrows, Home/End, Escape, Shift+F10).

## Review Notes

Base: 5327aef1ad48fbd36abdeb4664a6798086c6462d. Pre-existing changes: only the session files under .work/ (owned by the gps scripts).

Criteria: ticks, header box and "Add to collection" (Library.svelte, CollectionMenu.svelte); drag (rows set `application/x-merlit-papers`, SideBar.svelte takes it only on hand-picked
rows); right-click with Add and Remove from this collection (only in an open hand-picked Collection); none added twice and other Collections untouched (the server's add/remove routes, checked in the file);
paper view "Collections" button (toggle mode, checks = the Collection holds the paper itself); removal through a child shows the server's reason naming the holder; row click still opens, menus keyboard-operable and closed by Escape
(the menu stops the key so the paper view does not close). Spec scenarios `dashboard/Papers are added from the list`, `Paper view shows and changes its collections`, `Paper of a child is removed in the child` hold.
Choices: a right-click on a ticked row acts on all ticked rows (as a drag does) and says "N papers"; rows became focusable (tabindex, Enter opens) so the row menu is reachable by keyboard.
No backend change. No spec mismatch.

Parent's note to the implementer: a browser driver is available. .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/lib.mjs (playwright-core, Chrome; a sandbox Data root from tests/fixture, its own state and config folders) and the examples .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/*.mjs. Run the ticket's browser check with a script of that folder named 08-*.mjs (build the web front end, then `cargo build -p merlit`, first; stop the servers you start), and save its screenshots in .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/evidence/. Files you write use LF line endings.

Parent: whole diff read; correction pass 1 by the parent. (P2) closing the right-click menu by a click elsewhere took the focus back to the row: only the keyboard and an action do now. (P2) with many Collections the menus left the screen: they scroll now. Both have a browser check. The scripts of tickets 05, 06 and 08 pass together (95, 33 and 66 checks), with 149 web tests, typecheck, lint and build. index.ts and App.svelte are accepted as extra files. No independent review (risk policy: interface only). Accepted. Requested model sonnet, effort high.

## Blockers / Challenges

None

## Commits

- 0f975f0 feat: add papers to Collections and remove them from the Library and the paper view (ticket 08)

## Time Spent

13m (ticket-start.js to ticket-complete.js)
