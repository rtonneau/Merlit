# Ticket 03: one-window

**Status:** ✅ Done

## Local Test Result

`cargo test -p merlit-app -p merlit-cli && cargo test -p merlit --test app --test setup`: all pass (merlit-app 21, merlit-cli 114, app 7, setup 20). `cargo clippy -p merlit-app --all-targets`: no warning in the crate.

By hand (debug build, ports 7891 to 7899, two fixture copies, state dir and User config in the scratch dir, starts with `Start-Process` as an icon does; output in `evidence/manual-run.txt`):

- two starts at once: one window, the other process ends with code 0; a later start on another library and port ends within 100 ms and the window, minimised before, is restored (also to maximised);
- closed and started again at once: the next window opens on the same port; killed with `app.json` left behind: the next start takes over;
- beside `merlit dashboard` on the same library (path in another case): the window connects to that server, which still answers after the close;
- message boxes for the port of another library's Dashboard, the port of another program, the missing webview (`WEBVIEW2_BROWSER_EXECUTABLE_FOLDER` at an empty folder) and a library folder that is not there, each with a non-zero exit code;
- no library folder set: the folder window opens; a cancel ends the app (code 0), a choice is saved and its Dashboard opens.

All windows and processes closed.

## Review Notes

Base: 40f206a8e50366be47c6bce596289d445e6a2341. Pre-existing changes: only gps session files under .work/ (parent-owned). Correction passes used: 0.

- Second start: `instance.rs`, an OS lock on `app.lock` and `app.json` (pid, loopback port, random token) in the state dir itself, so one window per user whatever the library. The owner answers from before the indexing on; the event loop keeps the request until the window is there. The later process calls `AllowSetForegroundWindow` first. The port is freed before the lock, so a start during the close takes over cleanly. Tests: two starts at once, stale file, start while the first is ending, wrong token, and the process itself against a stand-in owner.
- Joined server, port messages: `start.rs` binds first and asks `GET /api/health` only when that fails (20 s for a Dashboard still indexing; a program that never answers gets its message after that time). Canonical paths are compared.
- Library folder: the question is `setup::run` itself; asked only when neither `--data`, `MERLIT_DATA` nor the User config names one. A folder that is set but not there is an error message. A folder without the Data root marker is still opened, as `merlit dashboard` does.
- Messages: standard error and exit code always; the message box only when nobody reads standard error (no handle on Windows, `/dev/null` on macOS), so a terminal or a test never waits on a box. The box is shown after the lock is released.
- Outside the ticket's file list: `dashboard/src/lib.rs` (`Args.port` is public, the exit codes of `StartError` are documented) and `Cargo.lock`. `crates/merlit/src/main.rs` needed no change.
- `wry`'s feature `os-webview` is on for `webview_version`; it adds Linux-only GTK crates to `Cargo.lock`, built on no target (`cargo tree` for Linux, Windows and macOS shows none).
- Correction passes used: 0. Found by tests while implementing: the health request was sent in pieces, so a server that answers early could reset the connection; it is now one write.

Parent acceptance: diff read in full and the Verification Step rerun (21 + 114 + 7 + 20 tests pass). The loopback token only brings a window forward, so no security review is needed; no migration or public API change. Args.port made public is accepted. Left for the pull request's manual checks: the window taking the foreground over others in an unlocked session, and macOS.

## Blockers / Challenges

- The Windows session was locked: that the window takes the foreground over other windows was not seen (restoring a minimised window was). To check by hand with an unlocked session.
- macOS was neither compiled nor run here (no target installed, no machine): `errors_unread` for macOS, the folder window before the event loop runs, and the message boxes need `full.yml` and a Mac.
- While the first start shows its folder window, a later start ends without bringing that folder window forward.
- Noticed, not changed: a WM_CLOSE sent to every window of the process, not only the App window, destroys tao's hidden event window and the app then neither closes nor answers a later start, which says so after 10 s. Seen with the first version of the manual script; `taskkill` without `/F` may do the same.

## Commits

- 5bccaf0 feat(app): one window per user, start problems explained (ticket 03)

## Time Spent

16m (ticket-start.js to ticket-complete.js)
