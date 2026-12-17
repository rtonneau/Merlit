# Ticket 12: open-in-merlit

**Acceptance Criteria:**
- [ ] `word-citations/Pane opens the paper in Merlit`: with the window closed, the app starts on the paper; with it open, the window comes forward on the paper
- [ ] A Listed reference opens in the References view
- [ ] Unsaved input in the window is kept: the user is asked first, as for any other move
- [ ] An unknown or malformed target brings the window forward and changes nothing

**Files to Touch:**
- `crates/app/src/instance.rs`
- `crates/app/src/start.rs`
- `crates/app/src/window.rs`
- `crates/app/src/lib.rs`
- `crates/merlit/src/main.rs`
- `crates/word/src/service.rs`
- `dashboard/web/src/appWindow.ts`
- `dashboard/web/src/word/Pane.svelte`
- `dashboard/web/test/appWindow.test.ts`
- `crates/merlit/tests/app.rs`
- `crates/word/tests/`

**Verification Step:**

Run:
```bash
cargo test -p merlit-app && cargo test -p merlit-word && cargo test -p merlit --test app && cd dashboard/web && npm run build && npm test && npm run typecheck
```

Expected:
All pass.

**Notes:**

Today a second start sends a token over loopback and the first window comes forward (`instance.rs`). Add an optional target to that message and to `merlit app`, checked on arrival; a start without a target behaves as before. Start the app with `merlit_cli::spawn::gui`.

**Running without the user:** this run is unattended (`02-plan/plan.md`, "Running without stops"). Never wait for an answer or a click. For a choice left open, follow `01-grill/resume.md` and the specs, else take the simplest option that keeps the user's data safe, and write it in Review Notes. Stop only for a permission denial, a danger to the user's real files, or a needed change to the agreed specs. Never report failing work as done.
