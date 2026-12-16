# Ticket 07: word-enable

**Acceptance Criteria:**
- [ ] `word-citations/Enabling sets everything up`
- [ ] `word-citations/Failed enabling leaves nothing behind`
- [ ] `word-citations/Disabling removes everything`
- [ ] `word-citations/Expiring certificate is renewed`
- [ ] `word-citations/Doctor reports the Word pane`
- [ ] `merlit word enable`, `disable` and `status` and a switch in Settings do the same through one function
- [ ] The certificate is for `localhost` only, cannot sign others, and its key is in the state folder outside the Data root; a Windows test reads the access list of the key file and finds only the user, SYSTEM and Administrators
- [ ] Under `cargo test` only the fake system can be reached: a test proves that the real one refuses to run there
- [ ] `merlit self-update` and the source install stop the service before replacing the program and start it again (the order is tested in `self_update.rs` and with the stub programs of `test-install-scripts.ps1`)
- [ ] On macOS and Linux the commands say the Word pane is for Windows, and Settings hides the switch

**Files to Touch:**
- `crates/cli/Cargo.toml`
- `Cargo.lock`
- `crates/cli/src/word/mod.rs`
- `crates/cli/src/word/setup.rs`
- `crates/cli/src/word/cert.rs`
- `crates/cli/src/word/windows.rs`
- `crates/merlit/src/main.rs`
- `crates/merlit/src/self_update.rs`
- `crates/cli/src/doctor.rs`
- `dashboard/src/settings.rs`
- `dashboard/web/src/settings/Settings.svelte`
- `dashboard/install.ps1`
- `dashboard/update.ps1`
- `dashboard/test-install-scripts.ps1`
- `crates/merlit/tests/self_update.rs`
- `crates/merlit/tests/word.rs`
- `crates/merlit/tests/doctor.rs`

**Verification Step:**

Run:
```bash
cargo test -p merlit-cli word && cargo test -p merlit-word && cargo test -p merlit --test word --test doctor --test self_update && pwsh -NoProfile -File dashboard/test-install-scripts.ps1
```

Expected:
All tests pass; nothing is added to the real certificate store or registry.

**Notes:**

Security-sensitive. The set-up lives in `crates/cli/src/word/` because doctor, Settings, self-update and the command all call it; `rcgen` makes the certificate. As soon as the user is at the machine, and before ticket 8 if possible, enable the pane for real and load it in Word over HTTPS; a refusal by Word stops the work until the user decides on plain HTTP. The certificate store, the registry and the process start go through one trait with a fake that can fail at each step, which tests the undo. Windows itself asks the user to confirm adding and removing a trusted certificate: never bypass that prompt, wait for it with a limit, and treat a refusal as a failed step. Registration: a value under `HKCU\Software\Microsoft\Office\16.0\WEF\Developer` with the manifest path (proven); touch only our own value there. Sign-in start: `HKCU\...\CurrentVersion\Run`. A disable that cannot remove the certificate says so and can be run again.
