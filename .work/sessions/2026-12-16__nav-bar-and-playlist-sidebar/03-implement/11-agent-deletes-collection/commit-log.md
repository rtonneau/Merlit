# Ticket 11: agent-deletes-collection

**Status:** ✅ Done

## Local Test Result

`cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build && cd ../.. && cargo test --workspace`, with
`CARGO_BUILD_JOBS=4`: exit 0. Front end 154 tests passed, no type or lint error; every Rust test passed (dashboard 215, `merlit mcp` 41).
Output: `.scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/evidence/11-verification.txt`.

Browser check: `node .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/11-agent-deletes-collection.mjs` (the real `merlit mcp` over stdio,
sandbox Data root, server stopped at the end): 18 checks, ALL OK. Output `evidence/11-browser.txt`, screenshots `evidence/11-request.png`,
`11-stale.png`, `11-done.png`. Script 10 run again on this code: ALL OK.

## Review Notes

Base: aa18265472c7dc473face9de460e2bfffb9ad340. Pre-existing changes: only the session files under .work/ (owned by the gps scripts).

- The request: `confirm_collection_remove` (`collection`: an id) asks for the action `collection_remove`. The panel lists the Collection and every one
  inside it, with its own papers or "smart collection" and the one it is in, and says that every paper stays.
- Changed file: the fingerprint is the whole of `collections.toml`, so any change of it (a comment too) ends the request as `stale`. Tested with a
  Collection added inside, papers changed, a comment, the Collection gone and an unusable file: nothing is deleted.
- The rules of the others: three tests of `confirm.rs` run the new kind through accept once (four accepts at the same time), an agent's answer, another
  request, reject, expiry, a closed tab, the hidden characters and the outcome. The existing tests of the dialog are unchanged but for the new kind.
- Accepting runs the code of the side bar's Delete (`collections::delete_locked`).
- Direct delete: `DELETE /api/collections/{id}` answers an agent 403 with `COLLECTION_REMOVAL_REASON`, which names the Confirm request.
- Hidden characters: this summary is the first to hold a name from a file, and the activity list and the notices show a summary as it is. So the server
  writes the codes in it (`confirm.rs` `visible`) and cuts a long name at 60 characters; the panel's list has every name whole.
- Beyond Files to Touch: `crates/cli/src/mcp/mod.rs` (its comment counts the tools). `crates/cli/src/mcp/render.rs` needed no change.
- Not changed, for the parent: `.work/GLOSSARY.md` "Confirm request" lists the kinds without the deletion of a Collection.

Parent's note to the implementer: a browser driver is available. .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/lib.mjs (playwright-core, Chrome; a sandbox Data root from tests/fixture, its own state and config folders) and the examples .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/*.mjs. Run the ticket's browser check with a script of that folder named 11-*.mjs (build the web front end, then `cargo build -p merlit`, first; stop the servers you start), and save its screenshots in .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/evidence/. Files you write use LF line endings.

Parent's note: ticket 10 made confirm::unseen pub(crate) and left DELETE /api/collections/{id} closed with NOT_OPEN_REASON; this ticket gives it a reason naming the Confirm request. README.md and the mcp instructions say what agents cannot do with Collections: keep them true.

Independent review (risk policy: agent permissions and a public tool), base aa18265, the whole diff: no findings, no verification gaps. The parent read the diff too and accepts: all five criteria hold. .work/GLOSSARY.md (Confirm request) updated by the parent. Left alone, older: LinkBadge.svelte shows an activity detail without escaping hidden characters.

## Blockers / Challenges

No blocker.

- The first run of the Verification Step stopped while compiling `merlit-app`: "The paging file is too small for this operation to complete" (os error
  1455), a lack of memory on this machine. The same command passed with `CARGO_BUILD_JOBS=4`.
- Running script 10 again wrote its screenshots in `evidence/` over the earlier ones.

## Commits

- dda1124 feat: agents ask to delete a Collection through a Confirm request (ticket 11)

## Time Spent

13m (ticket-start.js to ticket-complete.js)
