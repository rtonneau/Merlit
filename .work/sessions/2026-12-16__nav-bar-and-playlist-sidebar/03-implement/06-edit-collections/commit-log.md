# Ticket 06: edit-collections

**Status:** ✅ Done

## Local Test Result

`cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build`: 12 test files, 145 tests passed (new ones in test/collections.test.ts: drop move, no-op drop, Move up/down, Move into targets, delete question, server reason); svelte-check 0 errors, 0 warnings; eslint clean; build ok.

Browser check: `node .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/06-edit-collections.mjs` (sandbox Data root from tests/fixture, `merlit dashboard` served on port 7936, stopped after): ALL OK, 32 checks. It creates three Collections (file order checked in collections.toml), nests one (New collection inside), reorders by drag (before, into, after, after a nested one) and by keyboard (Move up, Move down, Move down at the end changes nothing, Move into), drops a parent into its child and a Collection onto itself (reason shown in the side bar, file unchanged), tries a blank name (not sent), renames the open one (stays marked under the new name), cancels a delete, then deletes the open parent (question names "The 1 collection inside it goes too"; the Library shows All papers; papers folder unchanged). Output: .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/evidence/06-edit-collections.log; screenshots 06-created, 06-nested, 06-keyboard, 06-refused, 06-renamed, 06-deleted .png in the same folder.

## Review Notes

Base: b536136adf2c1eb5df102ac7dc8d6891abe0a6dc. Pre-existing changes: only the session files under .work/ (owned by the gps scripts).

Criterion 1: the + beside Collections creates at the top level, "New collection inside" in a hand-picked one, Rename in the row's actions; checked in the browser against collections.toml. Criterion 2: Delete asks with `deleteQuestion` (count of Collections inside, papers stay; scenario dashboard/Deleting asks and keeps the papers), and the existing `entryAfterLoad` sends the open one to All papers. Criterion 3: drag (top quarter of a row: before, bottom quarter: after, between: inside) computed by `dropMove` in collections.ts; Move up, Move down and Move into in the row's actions (menu button, keyboard reachable); the server's refusal text is shown in the side bar. The client prefilters only drops that change nothing and the Move into list (no itself, no inside it, no smart collection); the self/child/smart drop is left to the server for its reason (spec: Collection moves with its children). No spec mismatch found. Not done: a drag onto a smart collection is refused by the server only (the client asks for it, `dropMove` is tested; not run in the browser); the new-name field for a nested Collection shows under its parent row although the new one lands last in the parent. No wry (App window) check of `confirm()`; Ingest and Settings already use it there.

Parent's note to the implementer: a browser driver is available. .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/lib.mjs (playwright-core, Chrome; a sandbox Data root from tests/fixture, its own state and config folders) and the examples .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/*.mjs. Run the ticket's browser check with a script of that folder named 06-*.mjs (build the web front end, then `cargo build -p merlit`, first; stop the servers you start), and save its screenshots in .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/evidence/. Files you write use LF line endings.

Parent's review, correction pass 1 (by the parent): (P2) SideBar.svelte, Move into: the change event of a closed select fires at the first arrow key on Windows, so the keyboard could only reach the first target: a Move button now sends the chosen one. (P2) closing the actions dropped the keyboard focus: it goes back to the row's Actions button. (P3) role=menu held a select: now a group of buttons.

Parent: the three findings are fixed and checked in the browser (arrow keys on Move into move nothing until Move; Escape and a move keep the focus on the row); 145 web tests, typecheck, lint, build and all browser checks pass again (evidence/06-edit-collections.log). No independent review (risk policy: interface only). Accepted. Requested model sonnet, effort high.

## Blockers / Challenges

None

## Commits

- 4d52b16 feat: create, rename, move and delete Collections in the side bar (ticket 06)

## Time Spent

10m (ticket-start.js to ticket-complete.js)
