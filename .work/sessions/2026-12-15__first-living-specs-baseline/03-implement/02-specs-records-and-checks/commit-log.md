# Ticket 02: specs-records-and-checks

**Status:** ✅ Done

## Local Test Result

Per the parent's addendum, `spec.js baseline` and `spec.js validate` are replaced by ticket 01's scripts pointed at the payload `.scratch/spec-baseline-02.md` (nothing written under `.work/specs/`).

- `node .scratch/tests/2026-12-15__first-living-specs-baseline/validate-02.js` (validate + trace; exit 0, output in `evidence/validate-02.txt`):
  - base-check: 8 requirements, 50 scenarios, valid; traced 50 of 50
  - records: 7 requirements, 26 scenarios, valid; traced 26 of 26
  - figure-digitisation: 8 requirements, 43 scenarios, valid; traced 43 of 43
  - draft-review: 5 requirements, 18 scenarios, valid; traced 14 of 18; untraced: Only proposals are inserted, Verification needs the page, One issue for each mismatch, Report is written and checked (rules of the `/review-draft` skill template, no test exists)
  - no MISNAMED comment (a misspelled name would be listed).
- `cargo test --workspace --no-run`: every target compiles, 0 errors (`evidence/cargo-no-run-02.txt`).
- `git diff main -- crates dashboard`: the only added or removed lines are `// scenario:` comments (147 lines in 11 files for this ticket; a grep that drops them leaves 0 lines).
- The traced targets, run: `cargo test -p merlit --test check --test digitise --test figures --test review --test migrate` (104, 17, 21, 6, 12 passed), `--test tasks check_added_since` (2 passed), `-p merlit-core --lib` (250 passed), `-p merlit-cli --lib` (110 passed), 0 failures (`evidence/targeted-tests-02.txt`).

## Review Notes

- Base: e7a448dc3c1c426a471cabe0ca9ccd5007e719d4. Pre-existing changes: gps session files only (owned by the parent). Recovery passes used: 0.

Checked against the criteria:
- Specs: four capabilities, 5 to 8 requirements each, in the format and tone of ticket 01. No rule is in two specs: `records` owns the schema, `base-check` only says the check reports its violations (a record or figure error with file and line), `generated-files` keeps the stale database rule, `figure-digitisation` owns the figure list and the digitise commands. No product change, no new test, nothing under `.work/specs/`; `spec.js baseline` is left to the parent.
- Each requirement was read against the code (`check/*.rs`, `records.rs`, `digitise.rs`, `figures.rs` core and cli, `cli/src/review.rs`, `cli/src/check.rs`) and the tests that assert it.
- Trace comments: one `// scenario:` line above each `#[test]` that asserts the scenario (several lines when a test asserts several scenarios, or several tests assert one).
- Scenario parts the tests do not assert, though the code does it: `extract` needs no Data root (`main.rs`; the test passes `--root`); "writes nothing" for an unknown dataset (the test asserts it only for the two-files case).

Disagreements between docs and code (none fixed):
1. `crates/core/src/check/mod.rs`, the doc of `Failure.kind`, lists the kind `tracked`, which no code emits, and omits `conflict`, which `check/files.rs` emits.
2. The template `AGENTS.md` and the review-draft skill say `merlit check` rejects `, proposed` in `synthesis/` pages. It does, but only through generic messages ("bad location" for `[@Key, proposed]`, "unknown suffix" for a record), and no test has a `, proposed` citation in a page.
3. The template `AGENTS.md` says `merlit records validate` checks "schema and IDs, not pages"; it validates without the card key, so an id with another key passes (only the id form and duplicates are checked).
4. `crates/merlit/tests/review.rs` builds its records with `schema_version: 1`; `review search` reads them unvalidated, so the review commands accept a file that `check` refuses. The `review.rs` module doc does not say it.
5. `crates/core/src/records.rs` says the check "cannot enforce" that an id is never reused; `merlit digitise` and `figures import` do it through `retired:` in `figures.yaml` (`figures.rs` doc), which the records doc does not mention.

Nothing was changed after review.

- Parent acceptance: read every spec and the diff (only `scenario:` comments added); `spec.js baseline` and `validate` pass. No independent review: no product code changed and the verification was seen passing (review rule: risk).

## Blockers / Challenges

None. The Verification Step used the parent's replacement for the two `spec.js` calls (see Local Test Result); `spec.js` was not run.

## Commits

- a0918c9 test: link existing tests to the records and check specs (ticket 02)

## Time Spent

12m (ticket-start.js to ticket-complete.js)
