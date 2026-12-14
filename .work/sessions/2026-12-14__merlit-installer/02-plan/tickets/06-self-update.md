# Ticket 06: self-update

**Model:** medium
**Effort:** medium

**Acceptance Criteria:**
- [ ] `merlit self-update` uses the axoupdater library (dependency of `crates/merlit`) to check GitHub Releases and replace an installer-installed binary; `--check` only reports whether a newer version exists.
- [ ] With no cargo-dist install receipt (MSI or `cargo install`), it prints how to update (rerun the installer, link to the Releases page) and exits 0.
- [ ] An integration test with an empty temp receipt dir covers the no-receipt path, without network.
- [ ] docs/INSTALL.md and the changelog fragment mention it.

**Files to Touch:**
- `crates/merlit/Cargo.toml`
- `crates/merlit/src/main.rs`
- `crates/merlit/src/self_update.rs`
- `crates/merlit/tests/self_update.rs`
- `docs/INSTALL.md`
- `.work/changelog/2026-12-14__merlit-installer.md`

**Verification Step:**

Run:
```bash
cargo test -p merlit --test self_update && cargo run -p merlit -- self-update --check
```

Expected:
Test passes; the dev run prints the no-receipt hint.

**Notes:**

Settle the MSI question from the resume: check whether the MSI writes a receipt; if not, the hint path covers it.
