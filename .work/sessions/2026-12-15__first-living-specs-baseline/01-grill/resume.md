# Session: first living specs baseline

**Date:** 2026-12-15T13:22:08.702Z
**Status:** Grill phase complete
**Size:** Standard

## Problem Statement

Merlit has no living specs: what it guarantees is spread over code, tests, ADRs and READMEs. The Dashboard will later be replaced by a native app (Slint or egui), which needs a stable description of today's behaviour. Separately, no installer asks which folder holds the library (the Data root); the user must run a command afterwards.

## Context & Constraints

- **Current behavior:** Spec mode is on with no spec. One `merlit` binary includes the Dashboard (`merlit dashboard`). It is installed by a cargo-dist MSI (WiX, `crates/merlit/wix/main.wxs`), by generated one-line PowerShell and shell installers, or from source by `dashboard/install.ps1` and `dashboard/update.ps1`. The Data root is named afterwards with `merlit data init <path>` (missing or empty folder only) or `merlit settings set-data <path>` (writes any path, unchecked).
- **Pain point:** Nothing states the behaviour a Dashboard rewrite must keep. A fresh install has no Data root until the user finds and runs the right command.
- **Dependencies:** ADR 0016 (Data root outside git, User config per user), ADR 0020 (cargo-dist, one unsigned binary), ADR 0008 (the MCP tools go through the Dashboard server). The generated one-line installers cannot be customised. `data init`, `data update` and `settings set-data` keep their behaviour.
- **Tech stack:** Rust workspace (clap, toml), WiX through cargo-dist, PowerShell 7 scripts, GitHub Actions CI on Windows, nightly on Windows and macOS.

## Success Metrics

- `.work/specs/` holds 16 valid living specs of the current behaviour: data-root, paper-conversion, ingest-runs, base-check, generated-files, records, figure-digitisation, issues-and-rulings, task-batches, authors, external-services, search, draft-review, agent-link, dashboard, installation; about 4 to 8 requirements each.
- Existing tests that prove a scenario carry a `scenario: <capability>/<scenario name>` comment, and the scenarios with no test are reported.
- `merlit setup` asks for the library folder on every interactive run and follows every `library-setup` scenario, with tests.
- The MSI wizard asks for the folder; `install.ps1` and `update.ps1` ask through `merlit setup`; `docs/INSTALL.md` and `merlit doctor` name `merlit setup`.
- `cargo test --workspace` passes.

## Architecture & Approach

1. Living specs of the code on `main` after PR #3, written with `spec.js baseline` in groups, each checked against the code. Main guarantees only. The `dashboard` spec is UI-neutral: what the user can see and do and the safety rules, with no Svelte, HTTP, port or layout detail. `installation` covers the MSI, the one-line installers, `doctor`, `self-update` and the source scripts.
2. `scenario:` comments on the existing tests that prove a scenario. No new tests for the existing behaviour.
3. `merlit setup`: opens a folder window starting from the current Data root, falls back to a typed prompt when no window can open, and skips the question with `--data <path>`. A missing or empty folder becomes a Data root, an existing Data root is named as it is, and a folder with other files gets the offer of a `Merlit-data` subfolder. Its decision logic is separate from the window so it can be tested.
4. MSI: a library folder page. A silent install can pass the folder as a property, else keeps the current setting. The choice is written as the installing user, not the elevated account.
5. `install.ps1` and `update.ps1` run `merlit setup` at the end; `-Data <path>` skips the question.
6. The one-line installers cannot ask: `docs/INSTALL.md` and the `merlit doctor` fix lines point to `merlit setup`.

Delivered as one branch and one pull request, specs first.

## Assumptions & Trade-offs

- The choice is stored per user while the MSI installs for the whole machine: other Windows users run `merlit setup` once each.
- Not included: the native Dashboard, the choice between Slint and egui, code signing, publishing a release, new tests for existing behaviour.
- `update.ps1` stops to ask on each run; the user chose this. `-Data <path>` avoids it.

## Open Questions

- MSI pages can do little logic. If the current folder cannot be filled in or the subfolder offer cannot be made inside the page, the wizard opens the `merlit setup` window as its last step instead, with the same questions and results (agreed fallback).
- WiX is not installed on this machine; a local MSI build needs it.

## Notes

- PR #2 had been merged into `docs/graphrag-zero-study` instead of `main`; PR #3 brought it into `main` before this design.
- Most `merlit mcp` tools call the Dashboard server's HTTP API, so the native app's session must keep or replace that link.
- The user reviews the specs in this session's pull request.
