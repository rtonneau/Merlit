# Ticket 04: safe-close

**Effort:** medium

**Acceptance Criteria:**
- [ ] With nothing running and nothing unsaved the window closes at once and its server ends (`desktop-app/Idle app closes at once`)
- [ ] With a Batch or an Ingest run active, a message says that the run continues without the window, with close and cancel; the run survives the close (`desktop-app/Running work is announced`)
- [ ] With unsaved input the user is asked first, and cancel keeps the window and the input (`desktop-app/Unsaved input is asked about`)
- [ ] A front end that does not answer does not block the close for more than 2 seconds

**Files to Touch:**
- `crates/app/src/lib.rs`
- `crates/app/src/close.rs`
- `crates/app/src/window.rs`
- `dashboard/web/src/App.svelte`
- `dashboard/web/src/screen/screen.ts`
- `dashboard/web/src/appWindow.ts`
- `dashboard/web/test/appWindow.test.ts`

**Verification Step:**

Run:
```bash
cargo test -p merlit-app && cd dashboard/web && npm run build && npm test && npm run typecheck && npm run lint
```

Expected:
All pass, including a `close.rs` test with a front end that never answers. By hand: close with text in a Ruling box (asked, cancel keeps it), and close an idle window (no question).

**Notes:**

The front end already knows its unsaved input: `unsaved()` in `screen.ts`, with a reason per view. The window asks it through the webview's IPC. Read running work from the existing local routes (`/api/tasks`, `/api/ingest/status`), so it also works on a joined server. When both apply, show one question. In a browser the new code does nothing.
