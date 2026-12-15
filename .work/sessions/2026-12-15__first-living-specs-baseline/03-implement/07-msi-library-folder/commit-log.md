# Ticket 07: msi-library-folder

**Status:** ✅ Done

## Local Test Result

The Verification Step needs the pushed commit and was NOT run: no MSI has been installed, so the silent installs and the wizard are still unproven. Local checks (evidence in `.scratch/tests/2026-12-15__first-living-specs-baseline/evidence/`):

- `dist build --artifacts=local --target=x86_64-pc-windows-msvc`, dist 0.34.0 (SHA-256 checked) with WiX 3.14.1 portable (no published checksum; the SHA-256 found is pinned in the workflow): exit 0, MSI built (`dist-build.log`). Optimisation and LTO were off for this build only.
- `dist generate --check`: exit 0, `release.yml` unchanged. Without `allow-dirty = ["msi"]` it fails on the edited `main.wxs`.
- MSI tables, read-only (`msi-tables.txt`): `UseGivenLibrary` type 1025 (deferred, impersonated, checked), sequence 6599, just before InstallFinalize, condition `NOT Installed AND MERLITDATA AND NOT MERLITWIZARD`; `AskForLibrary` type 210 (installed exe, no wait, result ignored) on Finish of ExitDialog, condition `NOT Installed AND NOT MERLITDATA`; `MERLITDATA` and `MERLITWIZARD` are in SecureCustomProperties; UpgradeCode kept.
- The command line the MSI writes, started without a console (`msi-command-line.txt`): path with a space, and the same ending in a backslash, exit 0 and saved; folder with other files, exit 1 with the reason.
- `merlit setup` started with a console of its own (`own-console.txt`): the console closes, the folder window stays, cancel exits 0 and writes nothing.
- `cargo test -p merlit --test setup --locked`: 20 passed. `cargo test -p merlit-cli --lib setup --locked`: 3 passed. The full workspace tests were not run.
- The PowerShell of the new `Full` step parses; its read-only helper functions were run here.

## Review Notes

- Base: 72eae0026b23a8805c74e6a7d41d9514dcc5a530. Pre-existing changes: gps session files only (owned by the parent). Recovery passes used: 1 (the pass below).

- **Fallback taken, not a wizard page.** With WiX 3 and no custom DLL a page cannot meet "Current folder is filled in" (it cannot read `config.toml`), nor "Subfolder is accepted/declined" and the refusal message (it cannot look into the chosen folder). Finish on the last page opens plain `merlit setup` instead.
- Finish runs in the wizard's own process, so as the user who started the MSI, after the transaction: nothing there can roll back the install. ExitDialog is shown only with the full UI and on success; `NOT Installed` leaves out repair, change and uninstall. If the MSI is started from an elevated terminal, the window is elevated too.
- Console: `merlit.exe` is a console program, so `setup` now closes a console that belongs to it alone. It still flashes briefly (about a second here, with Windows Terminal). WixQuietExec would hide it fully, but Windows could then open the folder window behind a blocked wizard.
- Silent: `MERLITDATA` goes through CustomActionData to WixQuietExec (WixUtilExtension, which dist passes): no console, reason in the msiexec log. `\.` is added to the path, so a final backslash does not escape the quote. A path that is not a full one is refused by a launch condition before anything is installed.
- Decision: `MERLITDATA` with the wizard does not ask; Finish runs `setup --data`, and a refused folder leaves `merlit` installed. The reason is not shown there, so the last page names `merlit settings`.
- `MERLITWIZARD` is an internal property, set by the client when the full wizard runs: I could not confirm that the server process sees the client's `UILevel`.
- Files outside the ticket's list: `dist-workspace.toml` (`allow-dirty`, else the release build fails), `crates/cli/src/setup.rs` and a comment in its `Cargo.toml` (console), `crates/merlit/tests/setup.rs` (the `\.` path), `CHANGELOG.md`.
- Spec delta for the parent to merge: `.scratch/installation-delta-07.md`.
- Review rounds: self-review only.

**Check by hand** (MSI in the `msi` artifact of the `Full` run; it installs for the whole PC):

1. Run the MSI, keep the choices, click Finish. Expected: the wizard closes and the folder window opens, in front, on the current folder. Cancel: a message says what stays set, and `merlit` is still in Settings > Apps.
2. Uninstall, then install again and choose a folder that holds files: `Merlit-data` is offered. No asks again; Yes sets it (`merlit settings` in a new terminal).
3. Run the same MSI again, choose Repair, then Remove: no folder window.
4. Upgrade: with an older version installed, run the new MSI. The folder window opens on the folder set now.
5. Two accounts: sign in as a standard user, run the MSI, type the administrator's password, choose a folder. Expected: `%APPDATA%\merlit\config.toml` of the standard user names it, and the administrator's profile has no new one.

### Review 1 and the correction pass (parent)

Reviewer scope: base to WIP commit 4f10be0. All findings accepted and fixed in one pass:
- P1 the silent command of the guide failed from PowerShell (it moves the quotes): the guide now gives the `Start-Process` form that `Full` tests.
- P2 the spec delta lacked the MSI requirement (the parent's merge of the two files dropped it): merged again, three requirements, all scenarios named by tickets.
- P2 a folder refused after Finish with MERLITDATA gave no reason: setup shows it in a message box, only when its errors went to a console of its own that it closed (never for the silent MSI, which reads a pipe); unit test.
- P3 the guide was wrong for /qb and /passive: corrected.
- Gaps: `Full` now also tests PATH left out, an upgrade, an upgrade refused for its folder (the older version stays) and a refused downgrade. Still by hand: the wizard, also with MERLITDATA (a good folder, then a refused one: step 6), and /passive.

6. By hand: from a terminal, `msiexec /i <msi> MERLITDATA=D:\\new-folder`, then Finish: the folder is set without a question. Again with a folder that holds files: a message gives the reason and `merlit` stays installed.

### Review 2 and acceptance (parent)

- `Full` run 49576530523 on 3793ea4: msi job green, all 46 assertions ok (`evidence/07-full-msi.log`); Windows tests 1194 passed, 0 failed. The run itself is not green: the macOS job got no GitHub runner twice, and the user then said to stop waiting and go on. So the Expected line (exit code 0) is NOT met for macOS: the macOS tests of this branch have not run. The macOS window code was type-checked alone for aarch64-apple-darwin; the nightly `Full` run on main covers the rest.
- Fresh re-review of 72eae00..3793ea4: no findings. Earlier findings confirmed fixed. The impersonation point is settled by the run (the setting landed in the runner user's own profile).
- Accepted with these checks still open, by hand by the user: the wizard (steps 1 to 4), the two-account case (step 5), the wizard with MERLITDATA (step 6, which also proves that MERLITWIZARD reaches the server), /passive.

## Blockers / Challenges

- Open until the `Full` run: that a deferred impersonated action sees the installing user's `%APPDATA%`. The "folder" case of the workflow checks it. If it fails there, look at that first.
- Only by hand: the wizard and the two-account case (steps above).

## Commits

- 3793ea4 WIP(msi): review fixes, upgrade and downgrade tested in Full (ticket 07)

## Time Spent

55m (ticket-start.js to ticket-complete.js)
