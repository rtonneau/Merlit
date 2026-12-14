# Implementation Plan

**Session:** merlit-installer
**Date:** 2026-12-14T13:20:28.501Z

## Strategy

First make Merlit one binary (`merlit dashboard`) at one version, then prove it builds and tests on Windows and macOS (fast Windows PR check, full Windows + macOS run nightly and on tags), then add `merlit doctor`, then wire cargo-dist releases and the install guide, and last add `merlit self-update` on top of the cargo-dist install receipt. Changelog bullets go to the session fragment `.work/changelog/2026-12-14__merlit-installer.md`; `CHANGELOG.md` gets its 0.5.0 section only at release (`/gps release`). Each ticket leaves `cargo test --workspace` green.

## Tickets Overview

- **Ticket 1:** Fold the Dashboard into `merlit dashboard`: dashboard library crate, new top-level `merlit` binary crate, `merlit-dashboard` executable removed, install.ps1/README/tests updated.
- **Ticket 2:** One workspace version, 0.5.0, for every crate (`[workspace.package]`).
- **Ticket 3:** Fast PR check (one cached Windows job, not required) plus a nightly/tag/manual full run on Windows and macOS; fixes for whatever fails on macOS.
- **Ticket 4:** `merlit doctor`: checks claude CLI, API keys (Mistral, OpenAlex, Crossref) and Data root, with a fix hint each.
- **Ticket 5:** cargo-dist release config and generated workflow (msi, powershell, shell; Windows x64, macOS x64 + arm64; npm build step), docs/INSTALL.md.
- **Ticket 6:** `merlit self-update` subcommand using the axoupdater library, with a reinstall hint when there is no install receipt.

## Sequencing Rationale

The binary layout must be final before CI and cargo-dist reference it; the version must be unified before cargo-dist reads it; macOS must build in CI before a release targets it; `self-update` reads cargo-dist's install receipt, so it comes after the release config.

## Risks & Mitigation

- **Risk:** Moving the binary breaks CLI integration tests using `CARGO_BIN_EXE_merlit` → **Mitigation:** move those tests into the new binary crate, or point them at the built binary path; run the full suite in ticket 1.
- **Risk:** macOS-only failures (keyring backend, `%LOCALAPPDATA%` assumptions, `spawn::gui`, path separators) → **Mitigation:** ticket 3 fixes them with `cfg(target_os)` branches and keeps Windows behaviour unchanged.
- **Risk:** axoupdater does not support MSI installs → **Mitigation:** `self-update` detects no receipt and tells the user to rerun the installer.
- **Risk:** The release workflow and the 'installs on a clean machine' metric cannot be proved without a tag → **Mitigation:** `dist plan` and a local `dist build` in the session; the two release metrics are checked only after the user approves a `v0.5.0-rc.1` prerelease tag (release gate, outside these tickets).
- **Risk:** Tests download BGE models or touch the macOS keychain on fresh CI runners → **Mitigation:** ticket 3 sets the existing fake/seam env vars and features so CI makes neither.

## Assumptions

- GitHub Actions minutes are available on the public repo (free).
- `cargo dist` (cargo-dist) can be installed locally for `dist init` / `dist generate`.
- The candle/BGE model files are downloaded at runtime as today, not bundled.
