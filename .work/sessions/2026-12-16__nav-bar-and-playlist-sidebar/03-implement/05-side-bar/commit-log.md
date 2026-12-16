# Ticket 05: side-bar

**Status:** ✅ Done

## Local Test Result

```
cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build
```

Exit 0: 139 tests pass (12 files), svelte-check 0 errors and 0 warnings, eslint clean, the build writes dist (chunk-size warning only). Full output: `.scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/evidence/05-verification.txt`.

Browser check: `node .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/05-side-bar.mjs`, 95 checks, all ok (`evidence/05-browser.txt`; screenshots `05-search.png`, `05-side-bar.png`, `05-collapsed.png`, `05-broken.png`, `05-app-layout.png`). Run in headless Chrome against `target/debug/merlit dashboard` and a sandbox Data root.

## Review Notes

Base: 5b31bf6dea9084043324ca4216d9349d5c58379b. Pre-existing changes: only the session files under .work/ (owned by the gps scripts).

Implementer's check of the Acceptance Criteria (browser script, and `test/collections.test.ts` / `test/menuCommands.test.ts` for the rules):

- Entries, tree and counts: without a `collections.toml`, then with a hand-written one that has a nested Collection, whose id is `recent`, and a Smart collection.
- Loading: `onpapers` of the Library (every load of its papers) and `refreshCounts` (the 10 s timer). A new file and a new paper both show without a reload. No edit of a Collection exists yet: ticket 6 calls `loadCollections` of App.svelte after each.
- A click on an entry: four entries, each from the Library, from Issues and from an open paper. Unsaved card input: Cancel keeps the input and the entry, Discard opens the entry.
- Filters, sorting and full text cover the entry; Recently added is newest first also after another sort.
- Entry after a tag (table, paper), an author (paper, Authors view), Find in library, the logo, the Library tab, Add papers and back from a paper.
- Collapse, reload, one click to show.
- Broken file, while a Collection is open and from the start: the reason shows, All papers and its full text work, and the reason goes once the file is repaired.

Choices the ticket leaves open:

- A click on an entry clears the filters, as the Library tab does. An entry is marked only while the Library is on screen.
- With no column sorted, an entry's papers are in the server's order for it. Recently added drops the column sort to open newest first.
- The Library names the open entry beside its count ("2 of 2 papers in “Flash”"), so it is known with the side bar collapsed. Its tag, author and year lists hold those of the entry.
- When the list of `/api/collections` has other papers than the Library shows, the Library loads its papers again. Only a new list starts this, so it cannot loop on an unreadable file.
- When the file becomes unreadable, the last list stays beside the reason. From the start, only All papers is enabled, since the server refuses the whole list.
- An open Collection that is gone gives way to all papers (the rule ticket 6 needs too).

Changed outside the ticket's file list: `dashboard/web/src/shell/NavBar.svelte` gives its height, so that the side bar stays under it when the page scrolls.

Found and fixed with the checks: a failed search of one entry stayed on screen after another was opened.

Noticed, not changed: a click on a tag or an author in a paper, and its Library button, still close it without asking when its card form holds input, as before this ticket. `CHANGELOG.md` has no entry, as for tickets 01 to 04.

Parent's note to the implementer: a browser driver is available. .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/lib.mjs (playwright-core, Chrome; a sandbox Data root from tests/fixture, its own state and config folders) and the examples .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/*.mjs. Run the ticket's browser check with a script of that folder named 05-*.mjs (build the web front end, then `cargo build -p merlit`, first; stop the servers you start), and save its screenshots in .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/evidence/. Files you write use LF line endings.

Parent: whole diff and screenshots read against the criteria, no finding. NavBar.svelte (its height, for the sticky side bar) is accepted as an extra file. No independent review (risk policy: interface only, verification seen passing). Accepted. Requested model opus, effort high.

## Blockers / Challenges

None. Find in library was checked in the App window's layout with a stand-in for `window.ipc` in Chrome, not in the real App window.

## Commits

- 4563e56 feat: side bar with the fixed entries and the tree of Collections (ticket 05)

## Time Spent

12m (ticket-start.js to ticket-complete.js)
