# Ticket 03: one-window

**Effort:** high

**Acceptance Criteria:**
- [ ] Starting Merlit again brings the open window forward and the second process ends (`desktop-app/Second start brings the window forward`)
- [ ] With `merlit dashboard` serving the same Data root, the window shows that server, and closing the window leaves it running (`desktop-app/Running browser version is joined`)
- [ ] With no Data root set, the folder window of `merlit setup` opens; a choice goes on, a cancel ends the app (`desktop-app/No library folder asks for one`)
- [ ] A port held by another program or by a Dashboard on another Data root gives a message and an error exit (`desktop-app/Port in use is explained`)
- [ ] A missing webview gives a message with how to install it and names `merlit dashboard` (`desktop-app/Missing webview is explained`)

**Files to Touch:**
- `crates/app/Cargo.toml`
- `crates/app/src/lib.rs`
- `crates/app/src/start.rs`
- `crates/app/src/instance.rs`
- `crates/app/src/window.rs`
- `crates/cli/src/setup.rs`
- `crates/merlit/src/main.rs`
- `crates/merlit/tests/app.rs`
- `AGENTS.md`

**Verification Step:**

Run:
```bash
cargo test -p merlit-app -p merlit-cli && cargo test -p merlit --test app --test setup
```

Expected:
All tests pass, including: a stale instance file is taken over, two starts at once leave one owner, and the port probe tells same Data root, other Data root and other program apart, and the webview error gives its message. By hand: start the icon twice, then once beside a running `merlit dashboard`; force the missing-webview error by pointing `WEBVIEW2_BROWSER_EXECUTABLE_FOLDER` at an empty folder.

**Notes:**

The server cannot carry "come forward", since the window may have joined another process's server. Hold an OS file lock in the state folder and write a loopback port with a random token beside it; a second start sends the token there. Keep it separate from the Data root lock.

Probe with `GET /api/health`, which returns `root` and `status`; compare canonical paths. Use `rfd` message dialogs, and update the line of `AGENTS.md` that says `setup` is its one use. An explicit but unusable `--data` is an error message, not the folder question.
