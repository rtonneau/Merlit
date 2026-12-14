# Ticket 05: cargo-dist-release

**Model:** heavy
**Effort:** high

**Acceptance Criteria:**
- [ ] cargo-dist config (`dist-workspace.toml`) releases only the `merlit` package: installers msi, powershell, shell; targets x86_64-pc-windows-msvc, x86_64-apple-darwin, aarch64-apple-darwin; GitHub Releases host; `install-updater = false` (self-update is a subcommand, ticket 6).
- [ ] The generated `.github/workflows/release.yml` builds the web front end (`npm ci && npm run build` in dashboard/web) before cargo, via dist's build-setup hook.
- [ ] `dist plan` succeeds and lists the expected artifacts; `dist build` for the host target produces an archive containing `merlit`.
- [ ] `docs/INSTALL.md` gives the one-line installers for Windows and macOS, the MSI alternative with the SmartScreen "Run anyway" note, the Gatekeeper note, `merlit doctor`, Claude Code and key setup, `merlit self-update`; README links it.
- [ ] The changelog fragment notes the installers.

**Files to Touch:**
- `dist-workspace.toml`
- `.github/workflows/release.yml`
- `.github/build-setup.yml`
- `crates/merlit/Cargo.toml`
- `crates/merlit/wix/main.wxs`
- `docs/INSTALL.md`
- `README.md`
- `.work/changelog/2026-12-14__merlit-installer.md`

**Verification Step:**

Run:
```bash
dist plan && dist build --artifacts=local && grep -n "npm run build" .github/workflows/release.yml .github/build-setup.yml
```

Expected:
Plan lists merlit msi + powershell for x86_64-pc-windows-msvc and shell for both macOS targets; the local build writes a `merlit` archive under target/distrib; the grep finds the npm step.

**Notes:**

Do not push a release tag: tagging is the user's call (`/gps release`). The two release metrics (tag publishes a Release; clean-machine install serves `merlit dashboard`) are checked after the user approves a `v0.5.0-rc.1` tag, outside this ticket.
