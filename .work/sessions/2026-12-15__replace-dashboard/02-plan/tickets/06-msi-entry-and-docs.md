# Ticket 06: msi-entry-and-docs

**Effort:** medium

**Acceptance Criteria:**
- [ ] The MSI adds a Merlit entry with its icon to the Start menu, which starts `merlit app` (`installation/MSI adds the Start menu entry`)
- [ ] Uninstalling removes it (`installation/MSI uninstall removes its entry`)
- [ ] The MSI job of `full.yml` checks both
- [ ] `full.yml` passes on the branch, its macOS jobs included
- [ ] The MCP "not running" hint names `merlit app` and `merlit dashboard`
- [ ] The install guide and both READMEs present the app first, and the guide tells one-line installer users that `merlit setup` adds the icon
- [ ] The changelog fragment of this session describes the app

**Files to Touch:**
- `crates/merlit/wix/main.wxs`
- `.github/workflows/full.yml`
- `crates/cli/src/mcp/`
- `crates/merlit/tests/mcp.rs`
- `.work/changelog/2026-12-15__replace-dashboard.md`
- `docs/INSTALL.md`
- `README.md`
- `dashboard/README.md`

**Verification Step:**

Run:
```bash
cargo test --workspace
gh workflow run full.yml --ref feat/standalone-app-window
```

Expected:
All tests pass, and the `full.yml` run is green on Windows and macOS. Its MSI job shows that the Start menu entry exists after the install and is gone after the uninstall.

**Notes:**

A non-advertised shortcut for all users, in the component of `merlit.exe`, with `crates/app/assets/merlit.ico`. Keep the existing upgrade, rollback and `MERLITDATA` behaviour. The branch must be pushed before the workflow can run on it. The spec delta is merged into the living specs by `/gps finish`, not here.
