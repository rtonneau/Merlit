# Ticket 01: references-core

**Status:** ✅ Done

## Local Test Result

Ran `cargo test -p merlit-core && cargo test -p merlit --test check --test data --test data_migrate --test build_bib_index`: all pass (merlit-core 275; build_bib_index 14, check 108, data 7, data_migrate 16 tests, 0 failed). `cargo clippy` adds no warning of mine.

## Review Notes

Base: `9814a4dd35360330ad2f5d9477ea62c9d17a0c4a`; no pre-existing changes but the gps session config. Corrections used: 0.

- Parse and write back, missing file empty, key suffixes, DOI and likely-duplicate matching: `crates/core/src/references.rs` (unit tests there). `bib::scan` is new (line numbers, repeated keys and unreadable text); `bib::parse` is now built on it and gives what it gave.
- `base-check/Invalid references file is an error` and `.../Reference that became a paper is a warning`: `crates/core/src/check/references.rs`, wired in `check/mod.rs` (failure kind `references`); tests in `check/tests.rs` and `crates/merlit/tests/check.rs`, named by scenario.
- Data paths: `references.bib` and `styles/` added (16 entries); `merlit build bib` test in `build_bib_index.rs` shows `references.bib` untouched and no entry taken from it.
- Choices made without the user: a hand-typed DOI is matched by its first word, lower case, without `https://doi.org/` or `doi:` (not `dedup::first_doi`, which refuses a malformed DOI); the check of a card key used by a reference only runs when the file parses; `@comment`/`@string` text counts as unreadable (a rewrite would drop it); `new_key` drops accents and non-letters from the surname, uses `Anon` for none, and returns None after suffix z.
- Not done, outside the ticket: the templates (`templates/data-root/AGENTS.md`) do not yet describe `references.bib`.

**Acceptance (parent):** diff read and verification re-run by the parent, all pass; every criterion has a test. No independent review: no security, migration or public API. Text outside entries is lost by a rewrite: handed to ticket 02.

## Blockers / Challenges

None

## Commits

- d0e58e0 feat: keep Listed references in references.bib and check them (ticket 01)

## Time Spent

7m (ticket-start.js to ticket-complete.js)
