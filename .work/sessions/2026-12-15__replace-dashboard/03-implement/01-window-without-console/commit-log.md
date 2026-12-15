# Ticket 01: window-without-console

**Status:** ✅ Done

## Local Test Result

`cargo test -p merlit-app -p merlit-dashboard && cargo test -p merlit --test app --test cli`: all pass.
merlit-app 1 passed (the no-window message names `merlit dashboard`); merlit-dashboard 185 passed, 1 ignored
(includes the new `start` tests: default launcher swapped for the executable, port in use reported); merlit `app`
2 passed (help lists the options; on Windows the built exe carries `consoleAllocationPolicy` / `detached`);
merlit `cli` 7 passed. `cargo clippy` shows no warning in the new or changed code.

By hand on Windows 11 10.0.26100.9711 (evidence/console-test.md, with two screenshots): `Start-Process merlit.exe app`
opens a window titled Merlit with the icon, no conhost child, the server answers, closing the window ends the process and
the server. Not tried: a paper with math, tables and its PDF (the fixture has no PDF), Windows before 24H2, macOS.

## Review Notes

Base: 976f8bfac8d761328907c278683e561dc6f22c48. Pre-existing changes: only gps session files under .work/ (parent-owned). Correction passes used: 0.

- Criterion 1 (window, title, icon, ends on close): seen by hand, see above. The icon is the `ICON` resource of merlit.exe (build.rs, `embed-resource`), used by tao `Icon::from_resource`; assets are rendered from dashboard/web/public/merlit-icon.svg with headless Chrome. `merlit.png` and `merlit.icns` are made but unused yet (the macOS Dock icon is for the Merlit.app of a later ticket).
- Criterion 2 (no console from an icon start): proven with a probe and with the real exe; the manifest alone is enough on this Windows. Older Windows: `merlit app` calls the existing `leave_own_console` (re-exported from merlit-cli `setup`), which closes a console only when the process owns it alone.
- Criterion 3: `merlit --help` and `merlit dashboard` unchanged; `run` is now `start` (returns a `Result`) plus `Started::serve`, with its messages and exit codes kept (2 for no Data root or empty launcher, 1 for a bind failure); cli tests pass. A terminal still shares its console with the detached-manifest exe (probe).
- Criterion 4: the non-Windows/macOS path is `no_window_message()` (tested on every system) and a CLI test that runs only on such systems; not executed here (no Linux build available).
- Criterion 5: evidence/console-test.md.
- Webview data folder: `state_path(root, "webview")`. The app's default launchers use the current executable (`start`'s `exe` argument); a launcher the user gave is parsed as before.
- Spec check: desktop-app "App opens the Dashboard", "Icon start shows no terminal" and "System without a window is told" hold; other desktop-app and installation requirements belong to later tickets.

Parent acceptance: diff inspected in full. Run by the parent on the real Data root (port 7891, scratch state folder): a 146-page paper shows its text beside its PDF, an agent's `open_paper` command moves the window, the only child process is the webview, and closing ends the process. Screenshot kept out of git (real paper, public repository). No independent review: not security, migration or public API, and the automated Verification Step was seen passing. Follow-up for ticket 02: the default window size is too small for the header.

## Blockers / Challenges

None blocking. Notes: the manifest is read by Windows 11 24H2 and later only; a console launched from a terminal is shared as before, so no re-attach code was needed. Cargo.lock grows by the wry/tao trees (Linux crates such as gtk appear in the lock but are not built, the dependencies being Windows and macOS only). The macOS build of crates/app was not compiled here.

## Commits

- f144c8a feat(app): open the Dashboard in a native window with merlit app (ticket 01)

## Time Spent

14m (ticket-start.js to ticket-complete.js)
