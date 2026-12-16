# Session: installation-test-gap

**Date:** 2026-12-16T07:04:47.272Z
**Status:** Grill phase complete
**Size:** Small

## Problem Statement

Two `merlit doctor` scenarios of the installation spec have no test, and the tests of `dashboard/install.ps1` and `dashboard/update.ps1` are run by no workflow.

## Context & Constraints

- **Current behavior:** `dashboard/test-install-scripts.ps1` traces 8 scenarios but runs only by hand; "Folder that is no Data root fails" and "Missing claude or state folder only warns" are untraced.
- **Pain point:** a regression in the install scripts or in those doctor lines would reach `main` unseen.
- **Dependencies:** no change to the program or the scripts; tests never touch the real User config, state folder or keyring.
- **Tech stack:** Rust integration tests, PowerShell 7, GitHub Actions (Windows job of `ci.yml`).

## Success Metrics

- `cargo test -p merlit --test doctor` passes with a test for each of the two scenarios.
- The CI workflow runs `dashboard/test-install-scripts.ps1` and fails when a case fails.
- `spec.js` lists both doctor scenarios as traced.

## Architecture & Approach

Add two end-to-end tests to `crates/merlit/tests/doctor.rs`, and one step to `ci.yml`, after the web front end and before the Rust toolchain.

## Assumptions & Trade-offs

Not done here: `self-update` (needs a fake release server), the one-line installers (need a published release), the MSI wizard (checked by hand), and the untraced script scenarios (`-Pull` and `-Run`, a running `merlit`, `-StopRunning`, the build summary).

## Open Questions

None.

## Notes

N/A
