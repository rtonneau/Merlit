# Ticket 05: setup-icon

**Status:** ✅ Done

## Local Test Result

`cargo test -p merlit-cli`: 117 passed (3 new `app_icon` tests: bundle contents for a path with spaces and quotes, the MSI test, the `.lnk` written twice gives one file). `cargo test -p merlit --test setup`: 24 passed (5 new: one icon with and without a question, icon on cancel, none when the folder is refused, warning-only failure with exit 0 and folder kept; the existing tests needed no change, since the new `Merlit icon:` line is on top of what they match). `pwsh -File dashboard/test-install-scripts.ps1`: 11 passed (now also sets `MERLIT_ICON_DIR`). `cargo test -p merlit-app`: 26 passed. By hand (Windows, all three variables in `.scratch/tests/2026-12-15__replace-dashboard/ev05`): `merlit setup --data` twice, exit 0, one `Merlit.lnk`; read back through WScript.Shell: target = this `merlit.exe`, arguments `app`, icon `merlit.exe,0`. The real Start menu and `~/Applications` have no Merlit entry afterwards.
macOS launcher script, text taken from the source, run with git bash in a folder with spaces, an apostrophe and `$`, with `SHELL` = bash, sh and unset: starts `merlit-bin app`, no output on stdout or stderr, exit 0, no wait on input. fish and the Dock were not tried.

## Review Notes

Base: 04fe3ba6b3931916f287fbcbecdb8da5120abec0. Pre-existing changes: only gps session files under .work/ (parent-owned). Correction passes used: 0.

- Windows entry, macOS app, no duplicate, failure, cancel, tests: see the results above; each has a test, except macOS for which only the bundle contents (all systems) and the writer (unix test) are tested, never run on a Mac.
- `crates/cli/src/app_icon.rs`: `MERLIT_ICON_DIR` overrides the folder (set in `.cargo/config.toml` and in every test and the script test). `.lnk` through `IShellLinkW` (crate `windows` 0.61, already in the lock). `Merlit.app`: `Info.plist`, `Contents/MacOS/Merlit` (constant script), `Contents/MacOS/merlit-bin` (symlink to this copy), `merlit.icns`. The path is a symlink, not text in the script, so spaces and quotes never go through a shell; the script hands the shell `$MERLIT_BIN` in the environment (works in zsh, bash, fish), uses `exec` so the process the Finder started is the app, runs the binary from inside the bundle (so the Dock and menu bar say Merlit, with its icon) and sends its output to /dev/null (which `errors_unread` takes for the Finder). Not verified on a Mac.
- `setup::run` now chooses, then makes the icon (also on cancel, never when the choice failed); a failure is a warning on the output (`ask.tell` when asking, plain output with `--data` so a silent MSI never meets a message box). Prints `Merlit icon: <path>`.
- MSI: a copy under `Program Files` (any of the three variables) gets no icon from setup, so the MSI's silent `merlit setup --data` makes no second entry; the wizard's `merlit setup` the same. `crates/merlit/wix/main.wxs` has no Start menu entry yet and is not in this ticket's files: the "MSI adds the entry" scenarios are open elsewhere. shortcut (commented in code): an MSI copy in a folder the user chose gets a setup entry too.
- Parent's addition, macOS menu (`crates/app/src/window.rs`, `crates/app/Cargo.toml`, `Cargo.lock`): `muda` 0.21 (no default features, macOS only). App menu with Quit Merlit (Cmd+Q) and an Edit menu with predefined undo, redo, cut, copy, paste, select all. Quit is a custom item that sends `Message::Quit` to the loop, handled by the same arm as `CloseRequested`, so the close check of ticket 04 runs. It cannot be compiled here (no macOS target): the API was checked against `muda-0.21.2` and `tao-0.38.0` sources in the cargo registry (`Menu::with_items`, `Submenu::with_items`, `MenuItem::new`, `Accelerator::new(Modifiers::META, Code::KeyQ)`, `PredefinedMenuItem::*`, `MenuEvent::set_event_handler`, `Menu::init_for_nsapp`); tao 0.38 sets no main menu of its own. The Windows build of `merlit-app` compiles and its tests pass. Needs a manual check on a Mac.
- Not changed: `crates/merlit/src/main.rs` (setup is called as before).

Parent acceptance: diff read in full, checks rerun and pass; the icon warning reworded (it was wrong after a cancel). The real Start menu holds no Merlit entry after the tests. Open limit handed to ticket 06: an MSI copy in a folder the user chose is not recognised yet. The macOS bundle and menu are compiled first by full.yml in ticket 06 and need a manual check on a Mac. No independent review: automated checks pass, no security, migration or public API change.

## Blockers / Challenges

None. (The Windows file system forbids `"` in names, so the launcher test used spaces, an apostrophe and `$` only.)

## Commits

- fcd40a1 feat(setup): make the app icon on Windows and macOS (ticket 05)

## Time Spent

10m (ticket-start.js to ticket-complete.js)
