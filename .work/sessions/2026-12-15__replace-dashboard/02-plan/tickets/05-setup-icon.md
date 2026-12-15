# Ticket 05: setup-icon

**Effort:** medium

**Acceptance Criteria:**
- [ ] On Windows `merlit setup` creates the user's Start menu entry Merlit, which starts this copy with `app`, unless the MSI installed it (`installation/Setup adds the Windows entry`)
- [ ] On macOS it creates `~/Applications/Merlit.app`, which starts this copy (`installation/Setup adds the macOS app`)
- [ ] Running it again leaves one icon, pointing at the current copy (`installation/Setup again makes no duplicate`)
- [ ] A failure prints a warning, and the exit code and the library folder are as without it (`installation/Icon failure keeps the install`)
- [ ] The icon is also created when the folder choice is cancelled
- [ ] Tests never write the real Start menu or `~/Applications`

**Files to Touch:**
- `Cargo.lock`
- `crates/cli/Cargo.toml`
- `crates/cli/src/lib.rs`
- `crates/cli/src/setup.rs`
- `crates/cli/src/app_icon.rs`
- `crates/merlit/src/main.rs`
- `crates/merlit/tests/setup.rs`
- `dashboard/test-install-scripts.ps1`
- `.cargo/config.toml`

**Verification Step:**

Run:
```bash
cargo test -p merlit-cli && cargo test -p merlit --test setup && pwsh -File dashboard/test-install-scripts.ps1
```

Expected:
All pass. By hand on Windows: `merlit setup` twice leaves one Merlit entry in the Start menu, and it starts the app. The macOS app is on the list of manual checks in the pull request.

**Notes:**

Write the `.lnk` through the Windows shell API, not a PowerShell process. An MSI copy is one whose executable is in the install folder the MSI registered, or in `Program Files`. `Merlit.app` is a folder with `Info.plist`, the icon (`crates/app/assets/merlit.icns`) and a small script that starts the binary through the user's login shell, so `claude` is on `PATH`; made on the machine, it carries no download mark. Build its contents in a plain function tested on every system. The script test runs the real install scripts, which call setup: it must use the override too. Give the target folder an environment override for the tests, set in `.cargo/config.toml` like the User config. The one-line installers do not run setup themselves: the install guide tells the user to (ticket 6).
