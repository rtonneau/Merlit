# Ticket 01: window-without-console

**Effort:** high

**Acceptance Criteria:**
- [ ] `merlit app` opens the Dashboard of the Data root in a native window titled Merlit, with the Merlit icon, and ends when the window closes (`desktop-app/App opens the Dashboard`)
- [ ] Started from a Windows shortcut, no console window stays open (`desktop-app/Icon start shows no terminal`)
- [ ] `merlit --help` and the other commands still print in a terminal, and `merlit dashboard` behaves as before
- [ ] On other systems `merlit app` exits with an error naming `merlit dashboard` (`desktop-app/System without a window is told`)
- [ ] The result of the console test (Windows version, what was seen) is kept in the ticket's evidence

**Files to Touch:**
- `Cargo.toml`
- `Cargo.lock`
- `crates/app/Cargo.toml`
- `crates/app/src/lib.rs`
- `crates/app/src/window.rs`
- `crates/app/assets/merlit.ico`
- `crates/app/assets/merlit.icns`
- `crates/app/assets/merlit.png`
- `crates/merlit/Cargo.toml`
- `crates/merlit/build.rs`
- `crates/merlit/src/main.rs`
- `crates/merlit/tests/app.rs`
- `dashboard/src/lib.rs`
- `AGENTS.md`

**Verification Step:**

Run:
```bash
cargo test -p merlit-app -p merlit-dashboard && cargo test -p merlit --test app --test cli
```

Expected:
All tests pass, including: the built Windows binary carries the manifest setting, and the message for a system without a window names `merlit dashboard` (a plain function, tested on every system). By hand on Windows: a shortcut to `merlit.exe app` opens a window with no console left, and a paper with math, tables and its PDF displays.

**Notes:**

This result gates the rest of the plan. Try the console question before anything else: an application manifest with `consoleAllocationPolicy` set to `detached`, plus hiding the console on older Windows only when the process owns it alone. If a console stays, stop and ask the user about a second launcher `.exe`.

Split `merlit_dashboard::run` into a start function that returns a `Result` (bound address, server future) and the current command, which keeps its messages and exit codes. The window's event loop needs the main thread, so the server runs on a tokio runtime in another thread. Reuse the dashboard's `Args`; the app's default launchers use the current executable instead of `merlit` from `PATH`.

Set the webview's data folder in the state folder (`dataroot.rs`). `wry` and `tao` are target dependencies for Windows and macOS. Make the icons from `dashboard/web/public/merlit-icon.svg`; `.scratch/` is not tracked. Tests never open a window.
