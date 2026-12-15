# Session: merlit-installer

**Date:** 2026-12-14T13:13:35.037Z
**Status:** Grill phase complete
**Size:** Standard

## Problem Statement

Merlit can only be installed by building from source (`dashboard/install.ps1`: Node, npm, Rust, cargo). Close colleagues need a prebuilt installer for Windows and macOS, and a way to update it.

## Context & Constraints

- **Current behavior:** `install.ps1` runs npm build, `cargo build --release -p merlit-dashboard` and `cargo install --path crates/cli`; two executables (`merlit`, `merlit-dashboard`). No CI. The repo is public on GitHub. Built and tested on Windows only.
- **Pain point:** Colleagues have no Rust/Node toolchain; there is no release artifact, no update path and no macOS build.
- **Dependencies:** `merlit-dashboard` depends on the `merlit-cli` library (so the CLI crate cannot own a `dashboard` subcommand without a cycle). The Dashboard embeds `dashboard/web/dist` (npm build before cargo). Batches need the `claude` CLI; OCR needs a Mistral key; OpenAlex/Crossref keys live in the OS keyring. CLI tests use `CARGO_BIN_EXE_merlit`.
- **Tech stack:** Rust workspace (axum, candle, keyring), Svelte + Vite, cargo-dist (MSI via WiX, PowerShell and shell installers, axoupdater), GitHub Actions.

## Success Metrics

- Pushing a `v0.5.0` tag builds Windows (MSI + PowerShell installer) and macOS (shell installer, x86_64 and aarch64) artifacts on GitHub Actions and publishes them to a GitHub Release.
- On a machine with no Rust or Node, the one-line installer puts `merlit` on PATH, and `merlit dashboard` serves the Dashboard.
- `merlit self-update` replaces the installed binary with the latest release.
- `merlit doctor` reports the claude CLI, API keys and Data root, each with a fix hint.
- A fast pull-request check (one cached Windows job, not required to merge) and a full Windows + macOS run (nightly, manual, and on `v*` tags) build and test the workspace, including the npm build, and pass.

## Architecture & Approach

ADR 0020. (1) The Dashboard becomes a library crate (`run(args)`); a thin top-level binary crate named `merlit` depends on `merlit-cli` and the dashboard library and owns `main.rs`, which adds a `dashboard` subcommand; the `merlit-dashboard` executable is removed and install.ps1, README, MERLIT_BIN/batch paths and the CLI tests follow. (2) One workspace version, 0.5.0, for all crates. (3) cargo-dist config and its generated release workflow, with an npm build step before cargo; installers: msi, powershell, shell; targets: x86_64-pc-windows-msvc, x86_64-apple-darwin, aarch64-apple-darwin; unsigned. (4) `merlit self-update` via cargo-dist's updater (axoupdater). (5) `merlit doctor` command plus an install guide (docs/INSTALL.md) leading with the one-line installers and the SmartScreen/Gatekeeper notes. (6) CI kept light for daily work: a fast Windows PR check, and a full windows-latest + macos-latest run nightly, on demand and on release tags; fix macOS failures (paths, keyring, spawn).

## Assumptions & Trade-offs

Releases are unsigned (no Apple Developer or Windows certificate); signing can be added later. No Linux target. No winget/scoop. The installer does not install Claude Code or prompt for keys; `merlit doctor` points to them. No manual macOS UX pass beyond CI tests.

## Open Questions

Whether cargo-dist's updater works with the MSI install (it is documented for the shell/PowerShell installers); if not, `self-update` tells MSI users to rerun the installer.

## Notes

Signing options were explained: Apple Developer $99/yr plus notarization; Windows OV certificate (hardware token) or Azure Trusted Signing (~$10/month, eligibility varies). The one-line installers avoid the Mark-of-the-Web, so the warnings do not appear.
