# Session: server-refusal-test-gaps

**Date:** 2026-12-16T07:13:07.341Z
**Status:** Grill phase complete
**Size:** Small

## Problem Statement

Four scenarios that guard against lost edits, clashing runs or a paid request for an unusable file have no trace to a test.

## Context & Constraints

- **Current behavior:** the code has each guard; only the Data root lock refusal has a test, without its trace comment.
- **Pain point:** a guard could be removed and every test would still pass.
- **Dependencies:** no change to the program; stubs only, never a real launcher or Mistral request.
- **Tech stack:** Rust unit tests of `merlit-dashboard` and `merlit-cli`.

## Success Metrics

- `spec.js` lists the four scenarios as traced.
- Each new test fails when its guard is removed.
- The test suites of both crates pass.

## Architecture & Approach

- `dashboard/src/ingest.rs`: trace comment on the existing lock test (`ingest-runs`).
- `dashboard/src/lib.rs`: a Batch is refused while an Ingest run is live; two saves at the same time are both kept, one rebuild at a time.
- `crates/cli/src/ocr/tests.rs`: empty, non-PDF and oversized files are refused with no upload, as a paper and with `--si`.

## Assumptions & Trade-offs

Not done here: the Dashboard view scenarios, `self-update`, the update script, the MSI wizard, the one-line installers and the draft-review rules.

## Open Questions

None.

## Notes

`ingest::tests::duplicate_moves_out` fails, before this change too, when the temp folder and the checkout are on different drives: the move is a rename. It passes with the temp folder on the checkout's drive, as in CI.
