# Ticket 04: safe-close

**Status:** ✅ Done

## Local Test Result

`cargo test -p merlit-app && cd dashboard/web && npm run build && npm test && npm run typecheck && npm run lint`: merlit-app 26 tests pass, the build is done, 107 front-end tests pass, typecheck has 0 errors. **`npm run lint` fails with one error that this ticket did not add**: `src/semantic/Semantic.svelte` 80:5, `@typescript-eslint/require-await`. The same error shows on an export of the base commit. The files of this ticket have no lint error. Also `cargo test -p merlit --test app` passes, and `cargo clippy -p merlit-app --all-targets` gives no warning in the crate.

By hand (debug build, ports 7891, 7892 and 7899, a fixture copy, state dir and User config in the scratch dir, a stand-in launcher that holds the Data root lock; output in `evidence/manual-run.txt`):

- idle: no question, the process ends within 100 ms of the close and its server is gone; the window place is saved;
- text in a Ruling box: one question, owned by the window, which takes no input meanwhile; three more clicks on the close button add none; a later start restores the minimised window while the question is shown; Cancel keeps the window, the server and the text; a second close asks again, and OK ends it;
- a Batch: announced, Cancel keeps the window; with text in a Ruling box too, one question names both; after OK the app ends and the run goes on to its end;
- an Ingest run: the same; once it has ended, a close asks nothing;
- a page in an endless loop: closed after 2.06 s, without a question;
- beside `merlit dashboard` with a Batch: announced, and after the close that server still answers and the run goes on.

All windows and processes closed.

## Review Notes

Base: 9623b1d6d3f29d6564cf6a25e30707ac29295e2c. Pre-existing changes: only gps session files under .work/ (parent-owned). Correction passes used: 0.

- `close.rs`: on a close request the event loop starts the check and goes on. A thread waits for the page's answer and for the server, with one limit of 2 s for both, then sends the question (or none) back to the loop. Until the window closes or the user cancels, further close requests do nothing. The place of the window is saved on the actual close only.
- Page: the window calls `merlitUnsaved()`, set by `appWindow.ts` only where the webview's IPC exists; it answers with `unsaved()` of `screen.ts`. Messages are taken only from the Dashboard's own address (`links::is_dashboard`; `about:`, `data:` and `blob:` pages are refused) and only in the expected form. Tested.
- Server: only `GET /api/ingest/status` is read, not `/api/tasks` too as the ticket notes say: its `lock` is the same Data root lock, which a Batch holds. A lock or an Ingest run whose process is gone is not active, nor is a run of another desktop on the same library, so neither asks at each close.
- Question: an `rfd` message dialog owned by the window, not blocking the event loop. On Windows its buttons are OK and Cancel (other labels need the version 6 common controls in the manifest); on macOS Close and Cancel.
- Outside the ticket's file list: `crates/app/src/links.rs` and `start.rs` (the address test and the HTTP request are shared with `close.rs`), `crates/app/Cargo.toml` and `Cargo.lock` (`rfd`, already built for `merlit-cli`), `AGENTS.md`.
- Nothing changed after review.

Correction pass 1 (parent, inline): the Ruling text edited in the Confirm panel counts as unsaved input; remaining work: expose it from ConfirmDialog.svelte, use it in App.svelte, rerun the web checks.

Parent acceptance: diff read in full; correction pass 1 done (a Ruling edited in an agent's Confirm panel is asked about, seen in the running app). Rerun: merlit-app 26 tests, web build, 107 web tests, typecheck clean. npm run lint has one error, in Semantic.svelte line 80, untouched by this branch; no new one. No independent review: no security, migration or public API change. macOS Cmd+Q and the Edit shortcuts need a menu: carried to ticket 05.

## Blockers / Challenges

- `npm run lint` is red on the base commit (see Local Test Result). Not fixed here: outside the ticket.
- The Windows session was locked: that the question takes the keyboard when a later start brings the window forward was not seen (the window was restored, the foreground could not change). To check by hand with an unlocked session.
- macOS was neither compiled nor run here. `tao` 0.38 has no hook for the application's own quit (no `applicationShouldTerminate`) and Merlit has no application menu, so Cmd+Q should do nothing, and Quit from the Dock should end the app without the question and without saving the window place. Read from the source of `tao`, to check on a Mac.
- Not covered by `unsaved()`: a Ruling text edited in the panel of an agent's Confirm request is lost without a question. The views' own input is covered.
- A Batch is announced from the moment its process takes the Data root lock, shortly after Start; a close in between asks nothing, and the run continues all the same.

## Commits

- eabe8a6 feat(app): ask before closing on running work or unsaved input (ticket 04)

## Time Spent

11m (ticket-start.js to ticket-complete.js)
