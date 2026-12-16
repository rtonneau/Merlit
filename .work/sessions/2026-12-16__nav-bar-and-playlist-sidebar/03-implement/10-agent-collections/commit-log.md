# Ticket 10: agent-collections

**Status:** ✅ Done

## Local Test Result

`cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build && cd ../.. && cargo test --workspace`: exit 0.
Front end 154 tests passed, no type or lint error; every Rust test passed (dashboard 212, `merlit mcp` 41 and its smoke test against a real server).
Output: `.scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/evidence/10-verification.txt`.

Browser check: `node .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/10-agent-collections.mjs` (two tabs, the real `merlit mcp` over stdio, sandbox Data root; servers stopped
at the end): 28 checks, ALL OK. Output `evidence/10-browser.txt`, screenshots `evidence/10-*.png`.

Earlier browser scripts run again on this code: 05, 06, 07 and 09 ALL OK. 08 failed one check ("a click opens the paper") in 1 of 4 runs; see
Blockers / Challenges.

After the corrections, on the final tree: 154 web tests, typecheck, lint, build; browser 05 (95), 06 (33), 08 (66), 09 (38) and 10 (36 checks) ALL OK; cargo test --workspace exit 0 (evidence/10-cargo-test.txt). Script 08 now waits for the paper to load before its check, which had failed once.

## Review Notes

Base: 3f2d2b88cb2f959d553bf0aa9bb458eaa61d3d0c. Pre-existing changes: only the session files under .work/ (owned by the gps scripts).

- List, open, unknown refused: `list_collections` (all, or one with its papers paged), `screen_open_collection`; `screen_read` and the answers of
  the screen tools have `entry` (`{collection, name}` or `{entry: all|recent|uncollected, name}`, null outside the Library).
- Edits at once: `create_collection` (with optional filters), `rename_collection`, `add_to_collection`, `remove_from_collection` (folders or card
  keys). Listed with the Collection's name and the papers, and announced in both tabs of the browser check.
- Closed: `move` and `filters` of the rename route are 403 for an agent with the reason, read from the parsed body (the array form too); the
  user's own requests are unchanged. DELETE stays closed (ticket 11).
- Hidden characters: refused (403, listed as refused) in a name and in the texts of the filters of a new Smart collection, with the rule of the
  Confirm requests (`confirm::unseen`).
- Filter and search: refused during any edit of a Smart collection's filters, also one with nothing changed. The two `stopEditing` lines of
  Library.svelte are replaced by `editing()` of the Library's controls.
- Opening a Collection uses the list it was checked in and drops a load already on its way, which could be older than a Collection just made.
- `render.rs`: a page whose own cut note was set hid the note on a row that was itself cut (a Collection with very many papers). Both are said now.
- Beyond Files to Touch: `dashboard/src/confirm.rs` (visibility of `unseen`), `crates/cli/src/mcp/mod.rs` (its comment), `dashboard/web/test/menuCommands.test.ts`
  (stand-in), `crates/merlit/tests/mcp_smoke.rs`, and `templates/data-root/AGENTS.md` (Collections added to the sections that writes over the link
  follow). `api.d.ts` and `collections.ts` needed no change.
- CHANGELOG.md has no entry for this ticket, as for the sibling tickets.

Parent's note to the implementer: a browser driver is available. .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/lib.mjs (playwright-core, Chrome; a sandbox Data root from tests/fixture, its own state and config folders) and the examples .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/*.mjs. Run the ticket's browser check with a script of that folder named 10-*.mjs (build the web front end, then `cargo build -p merlit`, first; stop the servers you start), and save its screenshots in .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/evidence/. Files you write use LF line endings.

Parent's note: Library.svelte setFilters and search now end an edit with nothing changed (stopEditing), because refused unsaved input is the only guard so far. This ticket refuses them during any edit, so replace those two lines rather than adding beside them. The smart rows of the side bar have the title '<name> (smart collection)'.

Independent review (risk policy: agent permissions and the public tools), base 3f2d2b8, the whole diff: P2 1, no P0, P1 or P3. P2: an agent's screen command could close the open 'Save as smart collection' form, or change the filters it saves (Library.svelte unsaved()). Accepted; one correction pass, inline by the parent: unsaved() now also covers the open form.

Re-review of the corrected diff: the P2 is closed; P3 1 (the guard went on reporting the form after the user opened a paper over it). Fixed in the same pass: opening a paper ends the form; assessed by the parent directly, with a browser check. Accepted: all six criteria hold.

## Blockers / Challenges

No blocker.

- `08-add-papers.mjs` failed "a click opens the paper" once, then passed three times in a row. The script counts the key right after the Library
  button of the paper view shows, without waiting for the paper to load, so a race in the script is the likely cause; not proven. No test or code was
  changed for it.
- Running the scripts 05 to 09 again wrote their screenshots in `evidence/` over the earlier ones; their text outputs were not touched.

## Commits

- dafbf03 feat: agents list, open, create, rename and fill Collections (ticket 10)

## Time Spent

29m (ticket-start.js to ticket-complete.js)
