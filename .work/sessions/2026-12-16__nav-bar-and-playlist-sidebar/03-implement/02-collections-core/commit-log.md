# Ticket 02: collections-core

**Status:** ✅ Done

## Local Test Result

```
cargo test -p merlit-core && cargo test -p merlit --test check --test data --test data_migrate
```

Exit 0: merlit-core 267 passed; check 106, data 7, data_migrate 16 passed; 0 failed. Full output: `.scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/evidence/02-verification.txt`.

Also run:

- `cargo test -p merlit-dashboard`: 196 passed, 1 ignored (its golden corpus copies `fixture-extra`, where the new JSON table is).
- `npm test` in `dashboard/web`: 130 passed.
- `cargo check -p merlit-core --target wasm32-unknown-unknown`: passes.
- `cargo clippy -p merlit-core -p merlit-cli -p merlit --all-targets`: no warning in the code of this ticket; five elsewhere, in code it does not touch (`core/src/tasks.rs`, `cli/src/tasks/mod.rs`, `merlit/tests/tasks.rs` twice, and the unused `rpassword` of `cli/Cargo.toml`).

## Review Notes

Base: 6bbc7729864b872b4b512f694ccec47a44b52b02. Pre-existing changes: only the session files under .work/ (owned by the gps scripts).

Implementer's check of the Acceptance Criteria (tests are in `crates/core/src/collections.rs` unless another file is named):

- File format, round trip, refused id: `a_written_file_reads_back_the_same`, `invalid_files_are_refused_with_every_reason`, `create_and_rename`. `parse` and `load` are strict: one bad entry or unknown field refuses the whole file, so a later edit cannot drop it. A missing file gives no Collections; any other read error is an error.
- Edits: one test per edit. Every refusal test also compares the Collections before and after. `EditError` separates an unknown Collection (404 in ticket 3) from a refusal with its reason.
- Removal in the child, parent and smart resolution, fixed entries: tests named after their scenarios.
- `merlit check`: unit tests in `check/tests.rs`, and the command itself (exit 1, then exit 0 with a warning) in `crates/merlit/tests/check.rs`.
- Text filter: `smart-filter-cases.json`, 21 cases, some on tag, author and year too. `year` is a number there, while the Library's control holds it as text.

Choices the ticket leaves open:

- A Smart collection needs at least one filter; `filters = {}` is invalid in the file and refused in an edit.
- `move_to` counts the position among the other Collections of the new parent, without the moved one; past the end is last.
- Removing several papers is all or nothing: one that the Collection does not hold itself refuses them all.
- Recently added takes papers from 0 to 30 days before the given date, so a date after it is left out. Ticket 3 should pass the local date, since cards hold local dates.
- The core does not check that an added folder exists; ticket 3 answers 404 for an unknown paper.

No browser check: the ticket has no interface part.

Parent's note to the implementer: a browser driver is available. .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/lib.mjs (playwright-core, Chrome; a sandbox Data root from tests/fixture, its own state and config folders) and the examples .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/*.mjs. Run the ticket's browser check with a script of that folder named 02-*.mjs (build the web front end, then `cargo build -p merlit`, first; stop the servers you start), and save its screenshots in .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/evidence/. Files you write use LF line endings.

Parent: whole diff read against the criteria; the evidence shows every suite passing. No finding. No independent review (risk policy: no security, migration or external API change, verification seen passing). Accepted. Requested model opus, effort high.

## Blockers / Challenges

None. `CHANGELOG.md` has no entry: it is not in the files of this ticket and has no section after 0.5.0 (ticket 01 added none either).

## Commits

- f3dd978 feat: the Collection model and the check of collections.toml (ticket 02)

## Time Spent

13m (ticket-start.js to ticket-complete.js)
