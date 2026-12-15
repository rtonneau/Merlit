# Ticket 07: msi-library-folder

**Model:** inherit
**Effort:** high

**Acceptance Criteria:**
- [ ] The MSI wizard asks for the library folder on every interactive install, with the current folder filled in, in a page or, if a page cannot follow the `library-setup` scenarios, in the `merlit setup` window as its last step
- [ ] Cancelling or skipping the choice leaves Merlit installed
- [ ] `library-setup/Silent install without a folder`
- [ ] A silent install with the folder property set makes or sets that library in the User config of the installing user
- [ ] A silent install with an unusable folder ends with msiexec exit code 1603, is rolled back, and leaves the folder and the setting unchanged; an interactive install is never rolled back by the folder choice
- [ ] By hand, on a PC where the administrator is another account: the setting lands in the profile of the user who started the MSI
- [ ] The `Full` workflow builds the MSI on Windows and tests the three silent installs; the scenario above is traced there
- [ ] `docs/INSTALL.md` describes the folder choice and the silent install property
- [ ] The changed installation spec holds: `installation/MSI install with the defaults`, `installation/PATH can be left out`, `installation/Newer MSI replaces the older`, `installation/Older MSI is refused`, `installation/Uninstall keeps the base`, `installation/Wizard asks for the library folder`, `installation/Folder choice never undoes an interactive install`, `installation/Repair and uninstall do not ask`, `installation/Silent install sets the given folder`, `installation/Silent install with an unusable folder is rolled back`, `installation/Folder given to the wizard is not asked for`

**Files to Touch:**
- `crates/merlit/wix/main.wxs`
- `.github/workflows/full.yml`
- `docs/INSTALL.md`

**Verification Step:**

Run:
```bash
gh run watch --exit-status "$(gh run list --workflow full.yml --branch feat/living-specs-library-setup --limit 1 --json databaseId --jq '.[0].databaseId')"
```

Expected:
Exit code 0: the run of the pushed ticket commit is green, with the MSI built and the three silent installs passing.

**Notes:**

The custom action runs the installed `merlit.exe setup --data`, deferred and impersonated, after the files are in place, so it writes the user's own `%APPDATA%`. The PR check does not build the MSI, hence the `Full` workflow: add a Windows job that installs WiX 3 when the runner lacks it and the `dist` version named in `dist-workspace.toml`, then builds the MSI with `dist build`. Leave `release.yml` alone, `dist` generates it. Push the branch and start the run first (`gh workflow run full.yml --ref <branch>`), and check that the watched run is for the ticket commit. The runner has one administrator account, so it cannot prove the two-account case: that stays a check by hand. Building locally needs WiX 3 (portable binaries in `.scratch/` are enough) and `dist` or `cargo wix`. Do not run the MSI on this PC without asking the user: it installs for the whole machine and needs administrator rights. The user checks the interactive wizard by hand; give them the built MSI and the steps. Keep the `UpgradeCode` and the `Path` component GUID.
