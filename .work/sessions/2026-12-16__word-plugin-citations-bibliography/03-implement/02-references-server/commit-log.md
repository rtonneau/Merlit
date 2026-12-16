# Ticket 02: references-server

**Status:** ✅ Done

## Local Test Result

`cargo test -p merlit-cli references && cargo test -p merlit-dashboard`: merlit-cli references 3 passed; merlit-dashboard 239 passed, 0 failed, 1 ignored (9 new tests in `dashboard/src/references.rs`, the route table and Log name tests now cover the new routes). Also run: `cargo test -p merlit-core -p merlit` (all pass, 2 new core tests, the check and `build bib` tests included) and `cargo clippy` (nothing in the changed files; other files' warnings are older). `GENERATE_API_TYPES=1 cargo test -p merlit-dashboard generated_api_types` regenerated `dashboard/web/src/generated/api.d.ts`.

## Review Notes

Base: `35ea8db6869ad5d999b30bc54515c6cf6c7163ac`; no pre-existing changes but the gps session config. Corrections used: 0.

Criteria, each with a test in `dashboard/src/references.rs` named by its scenario: Added by DOI (lookup, shown with full given names, saved on confirmation, lookup saves nothing); Found by title (search lists candidates, a hit without DOI dropped); Typed by hand (refused until the type's required details are given, key from first author and year, suffix when a paper has the key); Crossref cannot be reached (502 with the reason, file untouched, hand typing works, GET failure is in the Log as an error); Paper already in the base (422 naming the paper folder; same title and year refused unless `accept_likely`); Change made elsewhere (409 with the current list, nothing written, user comment kept on the retry; edit and remove refused the same way); two writers (cli test: 4 threads x 10 adds under `update` with no version, 40 entries; the OS lock is `references.lock` in the state folder, `File::lock`); agents (the gate closes lookup, search, add, edit and remove with `REFERENCES_REASON`; the list read stays open); Log (`NAMES` has Add, Edit and Remove Listed reference; a refused one is logged too).

Finding of ticket 01 (text between entries dropped by `dump`): settled in the core. `bib::scan` now returns the span of each entry; `References` keeps the text before each entry and after the last, and the raw text of every entry not edited; `add`, `replace` and `remove` change only their own entry (a comment before a removed entry stays). Tests: `a_rewrite_keeps_the_text_between_entries_and_the_entries_it_did_not_touch` (core) and `an_edit_and_a_removal_touch_only_their_entry` (server). A `%` comment line holding an `@` (an e-mail address) is skipped by `scan` outside entries, so it no longer makes the file invalid (this also applies to `library.bib` reading, harmlessly).

Choices made without the user (unattended): required details per type are in `merlit_core::references::TYPES` (article: author, title, journal, year; book: author, title, publisher, year; chapter: author, title, booktitle, publisher, year; thesis: author, title, school, year; report: author, title, institution, year; web page: title, url, year); they are demanded on add, not on edit, so the missing-detail notice of ticket 9 can show a partial entry and the user can complete it. A save with no `version` is not possible over HTTP (it is required); the CLI `update` accepts none for the Word service. Crossref values are stored as is (no `\&` escaping). The edit keeps the key. Lookup is a GET so a failure shows in the Log as an error; it is closed to agents with the other reference routes. The Canned test transport got three Crossref answers (a work, a search, a connection failure). No CHANGELOG line: ticket 01 added none, and the feature is not usable until the view exists; to add with the last ticket. The Import scenario is not in this ticket's criteria and is not done.

**Acceptance (parent):** diff read and verification re-run by the parent, all pass. Version check, OS lock and atomic replace are tested; agents are refused. No independent review: the new file is written by one tested function, no migration.

## Blockers / Challenges

None

## Commits

- caa7cb0 feat: add, edit and remove Listed references through the server (ticket 02)

## Time Spent

16m (ticket-start.js to ticket-complete.js)
