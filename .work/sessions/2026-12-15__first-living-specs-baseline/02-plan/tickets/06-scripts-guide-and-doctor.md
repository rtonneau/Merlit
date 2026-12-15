# Ticket 06: scripts-guide-and-doctor

**Model:** inherit
**Effort:** inherit

**Acceptance Criteria:**
- [ ] `install.ps1` runs `merlit setup` after installing; `-Data <path>` passes the folder and skips the question
- [ ] `update.ps1` asks once per run, not twice, and refreshes the templates of the folder chosen; `-Data <path>` skips the question
- [ ] Cancelling in either script does not make it fail, and `update.ps1` says the template refresh was skipped when no library is set
- [ ] The `merlit doctor` fix lines for a missing or unmarked Data root name `merlit setup`
- [ ] `docs/INSTALL.md`, `README.md` and `dashboard/README.md` tell users of the one-line installers to run `merlit setup`
- [ ] The changed installation spec holds: `installation/Source install`, `installation/Missing tool stops the script`, `installation/Program that is not on PATH is warned about`, `installation/Pull before and start after`, `installation/Install asks for the library folder`, `installation/Given folder skips the question`, `installation/Setup can be left out`, `installation/Running merlit refuses the update`, `installation/Running merlit is stopped on request`, `installation/Templates are refreshed`, `installation/Failed refresh only warns`, `installation/Summary compares the builds`

**Files to Touch:**
- `dashboard/install.ps1`
- `dashboard/update.ps1`
- `dashboard/test-install-scripts.ps1`
- `crates/cli/src/doctor.rs`
- `crates/merlit/tests/doctor.rs`
- `docs/INSTALL.md`
- `README.md`
- `dashboard/README.md`

**Verification Step:**

Run:
```bash
cargo test -p merlit --test doctor && cargo test -p merlit-cli doctor && pwsh -NoProfile -File dashboard/test-install-scripts.ps1
```

Expected:
The doctor tests pass; the script test reports every case passed: one question per run, `-Data` skips it, a cancel does not fail, and the skipped refresh is reported.

**Notes:**

`test-install-scripts.ps1` runs both scripts with stub `npm`, `cargo` and `merlit` programs first on `PATH` that log their calls, so nothing is built or installed. `update.ps1` calls `install.ps1`, so only one of them may ask. `update.ps1 -Data` today names the folder for this run only; it now also saves it as the library folder, so say so in its help. `-SkipData` keeps skipping the template refresh and also skips the question. Do not run either script for real on this machine without isolating `CARGO_HOME`, `MERLIT_CONFIG_DIR` and `MERLIT_STATE_DIR`: they replace the installed `merlit`. If the installation living spec states something this changes, add the change with `spec.js amend installation`.
