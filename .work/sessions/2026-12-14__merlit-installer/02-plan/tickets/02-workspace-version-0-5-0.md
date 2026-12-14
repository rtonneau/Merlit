# Ticket 02: workspace-version-0-5-0

**Model:** fast
**Effort:** low

**Acceptance Criteria:**
- [ ] Root `Cargo.toml` has `[workspace.package] version = "0.5.0"` (plus shared edition/license/repository); every crate uses `version.workspace = true`.
- [ ] `merlit --version` prints 0.5.0.
- [ ] `dashboard/web/package.json` and `package-lock.json` versions are 0.5.0.

**Files to Touch:**
- `Cargo.toml`
- `crates/merlit/Cargo.toml`
- `crates/cli/Cargo.toml`
- `crates/core/Cargo.toml`
- `crates/semantic/Cargo.toml`
- `dashboard/Cargo.toml`
- `dashboard/web/package.json`
- `dashboard/web/package-lock.json`
- `Cargo.lock`

**Verification Step:**

Run:
```bash
cargo run -p merlit -- --version && cargo metadata --no-deps --format-version 1 | grep -o '"version":"[^"]*"' | sort -u && grep -m1 '"version"' dashboard/web/package.json
```

Expected:
`merlit 0.5.0`; only `"version":"0.5.0"` in the metadata; package.json at 0.5.0.

**Notes:**

Do not cut the CHANGELOG release section here; the release ticket does.
