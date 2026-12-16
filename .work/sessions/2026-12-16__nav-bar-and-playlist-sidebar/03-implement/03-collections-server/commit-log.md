# Ticket 03: collections-server

**Status:** ✅ Done

## Local Test Result

```
cargo test -p merlit-core && cargo test -p merlit-dashboard && cd dashboard/web && npm run typecheck
```

Exit 0: merlit-core 268 passed; merlit-dashboard 205 passed, 1 ignored (`generated_api_types_are_current` and `the_route_table_names_every_registered_route` included); typecheck 0 errors, 0 warnings. Full output: `.scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/evidence/03-verification.txt`.

Also run:

- `cargo check --workspace --all-targets`: passes.
- `npm test` in `dashboard/web`: 130 passed; `npm run lint`: no error.
- `cargo clippy -p merlit-core -p merlit-dashboard --all-targets`: no warning in the code of this ticket.

The types were regenerated with `GENERATE_API_TYPES=1 cargo test -p merlit-dashboard generated_api_types`.

## Review Notes

Base: 9945c2a35bb140298abd8a0b2621a829e151d1ec. Pre-existing changes: only the session files under .work/ (owned by the gps scripts).

Implementer's check of the Acceptance Criteria (tests are in `dashboard/src/collections.rs` unless another file is named):

- List: `every_edit_is_saved_and_listed_and_changes_no_other_file` (every field), `the_fixed_entries_list_their_papers`, `a_removed_tag_is_marked_on_the_smart_collection_that_uses_it` (the tag is removed through its own route).
- Edits, reasons, 404: the first test above, and `a_refusal_gives_its_reason_and_an_unknown_collection_or_paper_is_a_404` (14 refusals, after which no file has changed).
- Write lock and live runs: `edits_at_the_same_time_are_all_kept`, `edits_are_saved_while_an_ingest_run_or_a_batch_is_live`.
- File never lost: `an_unreadable_file_refuses_every_request_and_stays_as_it_was`, `a_save_that_fails_leaves_the_file_as_it_was`. They cover a temporary file that cannot be made and a rename that fails.
- No other file: the first test compares every other file of the Data root before and after all the edits.
- Search: `a_search_is_limited_to_a_collection_or_a_fixed_entry`, and `a_search_in_some_papers_counts_and_returns_only_theirs` in `crates/core/src/search.rs`.
- Closed to agents: the six method and route pairs are in the table of `link.rs`. `agent_rule` needed no change, since it denies what it does not list. `base` there now has a `collections.toml`, so a request let through would change it.

For the next tickets:

- Routes: `GET` and `POST /api/collections`, `PUT` and `DELETE /api/collections/{id}`, `POST /api/collections/{id}/papers/add` and `/remove`. The `PUT` takes `name`, `move` (`{parent, position}`) and `filters`, saved together or not at all. An edit answers `{id}`.
- Ticket 4: `collections::write(root, bytes)` is the temporary-file save, for a write and for putting the old bytes back; `collections::load(root)` refuses an unusable file with the reason.
- Search: `collection=<id>` or `entry=all|recent|uncollected`, two parameters because an id written by hand may be any word. `entry=all` leaves the notes out, as they are of no paper; a search without either parameter still covers them, which is what the Library needs for All papers.
- A limited search counts only the files searched in `indexed_files`, so the Library's "N matches in M files" stays true.

Choices the ticket leaves open:

- A refused edit and an unusable file answer 422, a failed save 500.
- Removing papers accepts one that left the base while a Collection still lists it. Adding takes only papers the Library lists, so one whose card cannot be read is a 404.
- With an empty, missing or malformed `tags.toml` no Collection is marked: the list then says nothing about one tag.
- An edit that changes nothing writes nothing.
- `Filters` of the core now serialises and is exported to TypeScript (`crates/core/src/collections.rs`, not in the ticket's files), instead of a copy of it in `dto.rs`.

No browser check: the ticket has no interface part.

Parent's note to the implementer: a browser driver is available. .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/lib.mjs (playwright-core, Chrome; a sandbox Data root from tests/fixture, its own state and config folders) and the examples .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/*.mjs. Run the ticket's browser check with a script of that folder named 03-*.mjs (build the web front end, then `cargo build -p merlit`, first; stop the servers you start), and save its screenshots in .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/evidence/. Files you write use LF line endings.

Parent: whole diff read against the criteria, no finding. The change of crates/core/src/collections.rs (Filters serialised and exported) is accepted: it avoids a copy in dto.rs. No independent review (risk policy): the routes are local to the Dashboard, behind its existing origin guard, closed to agents and covered by the route table test; verification seen passing. Accepted. Requested model opus, effort high.

## Blockers / Challenges

None. `CHANGELOG.md` has no entry, as for tickets 01 and 02: it is not in the files of this ticket.

## Commits

- 3cc140b feat: server routes for Collections and full-text search limited to one (ticket 03)

## Time Spent

9m (ticket-start.js to ticket-complete.js)
