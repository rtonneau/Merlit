# Ticket 04: merlit-doctor

**Model:** medium
**Effort:** medium

**Acceptance Criteria:**
- [ ] `merlit doctor` prints one line per check with ok/warn/fail: merlit version and install path, Data root found and marked (`.merlit-data.toml`), state dir writable, `claude` CLI on PATH (version), Mistral key (`MISTRAL_API_KEY` or the python-keyring entry `mistral`/`api_key`, via `Keys::mistral`), OpenAlex key, Crossref token (set or not, never the value).
- [ ] Each non-ok line gives the command or link that fixes it.
- [ ] Exit code is non-zero only for failures that block use (no Data root), not for missing optional keys.
- [ ] An integration test with `MERLIT_CONFIG_DIR` and `MERLIT_STATE_DIR` in temp folders covers: no Data root → fail line and non-zero exit; a Data root made by `merlit data init` in a temp folder → ok line.

**Files to Touch:**
- `crates/cli/src/doctor.rs`
- `crates/cli/src/lib.rs`
- `crates/merlit/src/main.rs`
- `crates/merlit/tests/doctor.rs`
- `.work/changelog/2026-12-14__merlit-installer.md`

**Verification Step:**

Run:
```bash
cargo test -p merlit --test doctor && cargo run -p merlit -- doctor
```

Expected:
Tests pass; the run prints the check lines.

**Notes:**

Reuse `apikeys` (Mistral fix hint: `MISTRAL_API_KEY` or `python -m keyring set mistral api_key`, not `merlit apikeys set`) and `dataroot` lookups; the checks are a pure function over gathered facts so they test without the real keyring.
