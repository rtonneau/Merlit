# Ticket 08: word-setup-surfaces

**Acceptance Criteria:**
- [ ] `word-citations/Doctor reports the Word pane`
- [ ] `word-citations/Expiring certificate is renewed`
- [ ] A switch in Settings turns the Word pane on and off through the function of ticket 7, shows its state and any failure, and is hidden on macOS and Linux
- [ ] `merlit self-update` and the source install stop the service before replacing the program and start it again (the order is tested in `self_update.rs` and with the stub programs of `test-install-scripts.ps1`)
- [ ] With the Word pane off, updates and doctor behave as before

**Files to Touch:**
- `crates/cli/src/doctor.rs`
- `crates/cli/src/word/setup.rs`
- `crates/merlit/src/self_update.rs`
- `dashboard/src/settings.rs`
- `dashboard/src/dto.rs`
- `dashboard/web/src/generated/`
- `dashboard/web/src/settings/Settings.svelte`
- `dashboard/install.ps1`
- `dashboard/update.ps1`
- `dashboard/test-install-scripts.ps1`
- `crates/merlit/tests/self_update.rs`
- `crates/merlit/tests/doctor.rs`

**Verification Step:**

Run:
```bash
cargo test -p merlit-cli && cargo test -p merlit-dashboard && cargo test -p merlit --test doctor --test self_update && pwsh -NoProfile -File dashboard/test-install-scripts.ps1 && cd dashboard/web && npm run build && npm test && npm run typecheck && npm run lint
```

Expected:
All pass, with no Windows prompt.

**Notes:**

All of it runs on the fake system of ticket 7 and the stub programs.

**Running without the user:** this run is unattended (`02-plan/plan.md`, "Running without stops"). Never wait for an answer or a click. For a choice left open, follow `01-grill/resume.md` and the specs, else take the simplest option that keeps the user's data safe, and write it in Review Notes. Stop only for a permission denial, a danger to the user's real files, or a needed change to the agreed specs. Never report failing work as done.
