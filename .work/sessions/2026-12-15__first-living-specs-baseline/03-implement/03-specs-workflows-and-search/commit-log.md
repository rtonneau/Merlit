# Ticket 03: specs-workflows-and-search

**Status:** ✅ Done

## Local Test Result

Payload: `.scratch/spec-baseline-03.md` (the parent runs `spec.js baseline`). The `spec.js` calls of the Verification Step are replaced, per the addendum, by the folder's `validate-03.js` (ticket 01's `validate.js` pointed at the payload); evidence in `.scratch/tests/2026-12-15__first-living-specs-baseline/evidence/`.

- `node .scratch/tests/2026-12-15__first-living-specs-baseline/validate-03.js` (validate-03.txt): issues-and-rulings 5 requirements, 28 scenarios, traced 28 of 28; task-batches 8, 42, 42 of 42; authors 4, 29, 29 of 29; external-services 5, 28, 28 of 28; search 8, 27, 27 of 27; all valid, no MISNAMED comment, no untraced scenario.
- `cargo test --workspace --no-run` (cargo-no-run-03.txt): exit 0, every test target compiles.
- Traced targets run (targeted-tests-03.txt): `cargo test -p merlit --test tasks --test authors_fetch --test crossref --test apikeys --test openalex --test semantic` and `cargo test -p merlit-core -p merlit-cli -p merlit-semantic -p merlit-dashboard --lib`: all `test result: ok`, 0 failed.
- `git diff main -- crates dashboard`: every added line is a `// scenario:` comment (239 added by this ticket, in 21 files; no product code, no new test).

## Review Notes

- Base: 776a76af5fda8538a105e0ebde10f9f3b3f14495. Pre-existing changes: gps session files only (owned by the parent). Recovery passes used: 0.

Checked against the Acceptance Criteria: five valid specs (5, 8, 4, 5 and 8 requirements; counts above); each requirement was read against the code and its tests (issue.rs, core issues.rs, dashboard issues.rs; tasks.rs of cli, core and dashboard, tests/tasks.rs; core and dashboard authors, authors_fetch.rs; crossref.rs, apikeys.rs, openalex.rs; core search.rs, the semantic crate and its CLI tests). Scenario counts exceed the 15 to 30 aim for task-batches (42) and stay under it elsewhere (27 to 29): task-batches holds the whole batch life (run, copy, agent, guardrail, Change sets, accept and reject, generation). Rulings and Mark done are owned here (issues-and-rulings); the `dashboard` spec should only say the user can do them. Model names, weights and cut-offs are kept out of the requirements (search says "at most three" passages and "about 80 characters", nothing on the blend). Ticket 03's scope items left to other specs: figure and records task generation is in task-batches (nothing in figure-digitisation covers it); MCP search tools, `doctor` and the Dashboard views are left to ticket 04.

Disagreements between docs and code (none fixed):
- ADR 0013 says the cross-encoder reorders "the top 30 papers"; the code scores at most 30 candidate texts (each paper offers its best card text and up to 2 passages), so about 10 to 15 papers are reranked (`RERANK_CANDIDATES`, rank.rs; test `only_the_top_candidates_are_scored_and_the_rest_follow`).
- ADR 0011 puts the Vector cache "under `.scratch/`"; the code keeps it in the state folder (`cache/semantic/vectors.sqlite`, `cli/src/semantic.rs`).
- ADR 0004 describes `authors.toml` as tracked at the repository root and read by `build.py db`; since ADR 0016 it lives in the Data root outside git and the Rust `build db` reads it. ADR 0005 and 0006, and the doc of `cli/src/apikeys.rs`, still call the machine settings file "tracked in git (ADR 0002)" and say the Contact e-mail is committed once per machine; the settings file is now in the state/Data root side, outside git.
- Several module docs of cli/core (`authors`, `crossref`, `apikeys`, `issue`, `openalex`) are written as ports of `tools/base/*.py` (authors.py, crossref.py, issues.py); those scripts no longer exist (ADR 0009), so the "what the former script printed" claims cannot be checked.
- Code the docs do not state: the Staging copy also leaves out the Data root `.lock` (README says so; no test asserts it, only the code does, `make_staging`); the default per-task budget is US$2 (README and code agree).
- No test proves the `.lock` exclusion of the Staging copy; it is stated in the task-batches requirement and the scenario "Copy leaves out PDFs and OCR responses" does not cover it.

Untraced scenarios: none. Changed after review: wrote `merlit figures tasks --tag|--digitise` (the README's form) in the spec instead of the test helper's `figures-tag`; dropped 40 scenarios of the first draft that were minor, to keep to the main guarantees.

- Parent acceptance: read every spec and the diff (only `scenario:` comments added); `spec.js baseline` and `validate` pass. No independent review: no product code changed and the verification was seen passing (review rule: risk).

## Blockers / Challenges

None. No permission or sandbox denial. The first run of `validate-03.js` failed only because it was started from its own folder (the script reads `.scratch/spec-baseline-03.md` relative to the repo root); run from the repo root it passes.

## Commits

- 7605e2c test: link existing tests to the workflow and search specs (ticket 03)

## Time Spent

15m (ticket-start.js to ticket-complete.js)
