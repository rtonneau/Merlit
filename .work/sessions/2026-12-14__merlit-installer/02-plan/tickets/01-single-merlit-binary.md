# Ticket 01: single-merlit-binary

**Model:** heavy
**Effort:** high

**Acceptance Criteria:**
- [ ] `dashboard/` is a library crate exposing a run entry point; it has no `[[bin]]`.
- [ ] A new binary crate (package `merlit`, e.g. `crates/merlit/`) owns `main.rs` (moved from `crates/cli/src/main.rs`) and adds a `dashboard` subcommand taking the old `merlit-dashboard` flags (port, data, ...).
- [ ] `merlit-cli` stays a library; no dependency cycle.
- [ ] `merlit-dashboard` executable no longer exists; every reference (install.ps1, README.md, dashboard/README.md, AGENTS.md, MERLIT_BIN handling, batch spawn paths, mcp_smoke test) uses `merlit dashboard`.
- [ ] CLI integration tests run against the new binary and pass.
- [ ] The changelog fragment `.work/changelog/2026-12-14__merlit-installer.md` notes the change (not `CHANGELOG.md`).

**Files to Touch:**
- `Cargo.toml`
- `Cargo.lock`
- `crates/merlit/Cargo.toml`
- `crates/merlit/src/main.rs`
- `crates/merlit/tests/` (moved from `crates/cli/tests/`: every test using `CARGO_BIN_EXE_merlit`, plus `mock_http/` and `mcp_urls.json`)
- `crates/cli/Cargo.toml` (dev-dependencies move with the tests)
- `crates/cli/src/main.rs`
- `crates/cli/tests/`
- `dashboard/src/dto.rs`
- `dashboard/web/src/generated/api.d.ts`
- `dashboard/Cargo.toml`
- `dashboard/src/main.rs`
- `dashboard/src/lib.rs`
- `dashboard/tests/mcp_smoke.rs`
- `dashboard/install.ps1`
- `dashboard/README.md`
- `README.md`
- `AGENTS.md` (also the `cargo test -p merlit-cli --test data` example)
- `.work/changelog/2026-12-14__merlit-installer.md`

**Verification Step:**

Run:
```bash
cd dashboard/web && npm run build && cd ../.. && cargo test --workspace && cargo run -p merlit -- dashboard --help
```

Expected:
All tests pass; `dashboard --help` prints the Dashboard options.

**Notes:**

Integration tests that need `CARGO_BIN_EXE_merlit` must live in the crate that owns the binary; move them there; the fixture path (`CARGO_MANIFEST_DIR` parent.parent) still resolves from `crates/merlit`. Keep the batch agent permission rules in `crates/core/src/tasks.rs` unchanged unless the binary path in them must change; say why in the commit.
