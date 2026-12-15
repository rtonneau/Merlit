# Ticket 06: msi-entry-and-docs

**Status:** ✅ Done

## Local Test Result

`cargo test --workspace`: exit 0, 1236 passed, 0 failed, 4 ignored. Includes the changed `app_icon` test (the copy in the MSI's folder, case and trailing backslash, against other copies) and the changed `mcp` test (every tool names `merlit app`, then `merlit dashboard`).

`gh workflow run full.yml`: not run here (parent pushes and dispatches). The MSI has been installed nowhere yet: install, upgrade, rollback and uninstall are checked first by that run.

MSI, built here with the WiX 3.14.1 binaries around a debug `merlit.exe`, never installed:

- `cargo wix` 0.3.9 (the version in the lock file of dist 0.34.0), validation on: exit 0. Tables: `Shortcut` = `ProgramMenuFolder`, `Merlit`, target `[#exe0]`, arguments `app`, icon `merlit.ico` (same bytes as `crates/app/assets/merlit.ico`); `Registry` = HKLM `SOFTWARE\Merlit`, `InstallDir` = `[APPLICATIONFOLDER]`.
- candle and light as in full.yml (relative source, repository root): candle exit 0. With `-sval`, linked from an absolute source and another current folder: exit 0.
- `dist build` itself was not run.

full.yml: the script of the silent installs parses (0 errors). Its new helpers, run on stand-in Start menu folders: no entry passes, one entry for all users passes, a second entry in the user's menu fails.

## Review Notes

Base: 31f3ac0d7484775112074b5351cba1c4b8d9e2a4. Pre-existing changes: only gps session files under .work/ (parent-owned). Correction passes used: 0.

- Start menu entry: non-advertised `Shortcut` in the component of `merlit.exe`. The icon path starts at the folder of `main.wxs` (`$(sys.SOURCEFILEDIR)`), so it does not depend on the current folder.
- `crates/merlit/Cargo.toml` (not in the ticket's files): `linker-args = ["-sice:ICE43", "-sice:ICE57"]` for cargo wix. Without it the release MSI does not link (light exit 204, reproduced with cargo wix): these two validation rules take any Start menu shortcut for a per-user one and want an HKCU key path, which is wrong for this per-machine MSI. Every other rule stays on.
- Parent's addition: the MSI writes `InstallDir` in HKLM `SOFTWARE\Merlit`; `is_msi_copy` is true only for `<InstallDir>\bin\merlit.exe`. It replaces the Program Files rule, and the `shortcut:` comment is gone. A copy put in Program Files without the MSI now gets its icon from setup. `crates/cli/Cargo.toml`: feature `Win32_System_Registry` of `windows`.
- full.yml, MSI job: one entry with its target, argument and icon after an install, after a silent install with `MERLITDATA` and after the upgrade; none after an uninstall and after a rolled-back install. New install in another folder with `MERLITDATA`, then `merlit setup --data` by hand: exactly one entry over both Start menus; the registry key is gone after the uninstall.
- MCP hint: `merlit app`, then `merlit dashboard`, with the Data root when one is set. The checkout path is dropped (and `built_repo` with it): in a release build it named a folder of the build machine, and its `cargo run` in `dashboard/` cannot work, that crate being a library. Nothing in `templates/` says how to start the Dashboard.
- Docs: app first in `docs/INSTALL.md`, `README.md`, `dashboard/README.md`; the guide says that the one-line installers make no icon and that `merlit setup` does. `MERLIT_ICON_DIR` is only in `dashboard/README.md`, Test.
- Open, for the parent: the full.yml run and the changelog fragment.
- Seen, not changed: `dashboard/src/link.rs` still says "the user must open the Dashboard in a browser" when no tab is connected, although the App window counts as one.

Parent acceptance: diff read in full. full.yml run 49608461868 on 210d0ef is green: Windows tests, macOS tests (first macOS build of the window, menu and bundle) and the MSI job, whose log shows one Start menu entry after install, chosen-folder install and upgrade, and none after uninstall and rollback. The refusal text of dashboard/src/link.rs now names `merlit app`. The changelog fragment is written by the finish step.

## Blockers / Challenges

The MSI failed validation with the plain shortcut (ICE43, ICE57); solved as above. No open blocker.

## Commits

- 210d0ef WIP(msi): Start menu entry, docs and start hint (ticket 06)

## Time Spent

33m (ticket-start.js to ticket-complete.js)
