# Ticket 02: workspace-version-0-5-0

**Status:** ✅ Done

## Local Test Result

Ran `cargo run -p merlit -- --version && cargo metadata --no-deps --format-version 1 | grep -o '"version":"[^"]*"' | sort -u && grep -m1 '"version"' dashboard/web/package.json`.

- `merlit --version`: `merlit 0.5.0 (build d8558ef185b7b2e7)` (the build-id suffix is the existing `merlit_cli::VERSION` format).
- `cargo metadata`: only `"version":"0.5.0"` (5 workspace packages).
- `dashboard/web/package.json`: `"version": "0.5.0"`.

Output saved in `.scratch/tests/2026-12-14__merlit-installer/evidence/version.txt` and `.scratch/tests/2026-12-14__merlit-installer/metadata.json`.

## Review Notes

- Root `Cargo.toml` has `[workspace.package]` with `version = "0.5.0"`, `edition = "2021"`, `license = "MIT"`, `repository = "https://github.com/rtonneau/Merlit"`. All five member crates use `version.workspace = true`, `edition.workspace = true`, `license.workspace = true`, `repository.workspace = true`.
- `package.json` and the root entries of `package-lock.json` are at 0.5.0. The remaining `0.1.0` strings in the lock are the `yocto-queue` dependency, not this package.
- `Cargo.lock` was updated by cargo (only the five merlit-* entries changed).
- CHANGELOG not touched, per the ticket notes.
- `assets/branding/merlit-logo.svg` (pre-existing user change) was not touched.

## Blockers / Challenges

None

## Commits

- c1883c1 chore: one workspace version, 0.5.0 (ticket 02)

## Time Spent

1m (ticket-start.js to ticket-complete.js)
