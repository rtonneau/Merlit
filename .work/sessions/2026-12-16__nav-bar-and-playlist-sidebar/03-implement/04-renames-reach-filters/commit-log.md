# Ticket 04: renames-reach-filters

**Status:** ✅ Done

## Local Test Result

```
cargo test -p merlit-core && cargo test -p merlit-dashboard
```

Exit 0: merlit-core 268 passed; merlit-dashboard 209 passed, 1 ignored. Full output: `.scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/evidence/04-verification.txt`.

Also run: `cargo clippy -p merlit-dashboard --all-targets`, no warning in the code of this ticket.

## Review Notes

Base: 24050446f453697d97a7c51054a981807fd236eb. Pre-existing changes: only the session files under .work/ (owned by the gps scripts).

Implementer's check of the Acceptance Criteria (tests are in `dashboard/src/collections.rs` unless another file is named):

- Rename or merge rewrites the saved filters: `a_rename_or_merge_rewrites_the_saved_filters_that_use_the_name` (tag rename, author rename, author merge; the other filters and Collections stay the same).
- Temporary-file save, for the write and for putting back: `a_rename_that_fails_puts_the_file_back_and_never_writes_it_in_place`. The rebuild fails after the save, and the old file is found byte for byte. Hard links to the old and the new file show that neither was written in place. A second case makes the save itself fail: every file is as before.
- Unreadable file: `an_unreadable_file_refuses_a_rename_or_merge_but_no_other_edit` (422 with the reason, no file changed). A tag description, an author detail and a tag removal still work with such a file.
- Confirm request: `a_rename_that_changes_a_saved_filter_rests_on_the_collections_file` in `dashboard/src/confirm.rs`. A change of the file ends the request as stale, also when the first saved filter that uses the name is added after it was asked. When no saved filter changes, a change of the file does not end it.
- Removal leaves the filters: `a_removed_tag_is_marked_on_the_smart_collection_that_uses_it` now compares the bytes of the file.

Choices the ticket leaves open:

- An unusable `collections.toml` answers 422, as for an unusable `tags.toml` or `authors.toml`. For an author merge this comes before the merge preview.
- Only the `tag` and `author` filters follow a rename. A `text` filter that holds the old name stays, so it may match fewer papers afterwards.
- The Confirm request's preview still lists only the cards, not the Smart collections that change: no criterion asks for it.

Noticed, not changed: `cardmeta::write_and_run` takes a file that it cannot read before the write as missing, so a failure after that removes the file instead of putting it back. It was so before for the cards and `tags.toml`. For `collections.toml` it would need the read to fail just after `rename_in_filters` read the file.

No browser check: the ticket has no interface part.

Parent's note to the implementer: a browser driver is available. .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/lib.mjs (playwright-core, Chrome; a sandbox Data root from tests/fixture, its own state and config folders) and the examples .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/*.mjs. Run the ticket's browser check with a script of that folder named 04-*.mjs (build the web front end, then `cargo build -p merlit`, first; stop the servers you start), and save its screenshots in .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/evidence/. Files you write use LF line endings.

Parent: whole diff read against the criteria, no finding; confirm.rs only gains the test the criterion asks for. The reported weakness of write_and_run (a file that cannot be read before the write counts as missing) is older than this ticket and left alone. No independent review (risk policy: verification seen passing, no security, migration or API change). Accepted. Requested model opus, effort high.

## Blockers / Challenges

None.

## Commits

- 2580b93 feat: tag and author renames reach the saved filters of Smart collections (ticket 04)

## Time Spent

5m (ticket-start.js to ticket-complete.js)
