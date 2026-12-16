# Ticket 05: page-log-entries

**Status:** ✅ Done

## Local Test Result

`cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build`: 14 files, 175 tests pass (record.test.ts: 9 tests, label rule, held queue and its bound, send after a failure, a failed send adds nothing); svelte-check 0 errors; eslint clean; build ok. `cargo build -p merlit` ok.
Browser (fixture copy, port 7899, own state and config folders): pressed "+", Cancel, a tab by keyboard (Enter), "+" then Escape, Add papers twice, then Log with Show details on: the Log reads `Clicked: New collection`, `Name box opened`, `Clicked: Cancel`, `Name box cancelled`, `Clicked: Tasks 1`, `Name box cancelled` (typed text `secret-typed-name` is in no POST body), `Add papers panel opened` / `closed` (evidence/log-details.png). Server stopped by PID, a button pressed, 22 s of polls failing, server started again: one entry `Server unreachable  Failed to fetch  x12` (evidence/log-outage.png), the `Clicked: Library` pressed during the outage arrived with it. A fake `ipc` and `window.merlitCommand('view.log')` gave `Menu: view.log`.

## Review Notes

- Base: d33e2674463894e781f6ce0a74fb8ee0d24792fa. Pre-existing changes: none outside the session record. Recovery passes used: 0.

- Details: click listener (trusted clicks only) on button, role=button and input buttons; menu commands, name box (opened, cancelled, closed) and the Add papers panel (watched in App.svelte, so an opening from another view counts too; Ingest.svelte is unchanged: it has no cancel). Errors: script error, unhandled rejection, failed fetch of the App's `json()` helper; held bounded, sent in batches, retried when any answer comes. Secrets: label from aria-label, text or title only; the test's element-like object throws if `value` is read.
- Decisions: the repeat of an identical held error is counted, up to 20 sends (shortcut: a longer outage shows 20, not the true number). A 4xx answer to a send drops the batch (a refusal would never change); a 5xx or no answer holds it. The ResizeObserver loop note of Chrome is not reported. `Menu:` carries the command id: the labels live in crates/app/src/menu.rs, not in the page.
- No changelog fragment written (the parent does at finish).

- Parent: diff and screenshot inspected, checks re-run (175 passed, typecheck, lint, build). The whole change tried in the App window on a fixture copy over a WebView2 debugging port: name box, Add papers (second click, Library, logo), Menu: view.log and the details all as specified. Known: details are sent once a second, so an action can stand just below the click that caused it. No separate review: UI only, no secret read (tested), verification seen passing. Implementer: sonnet, high.

## Blockers / Challenges

None

## Commits

- 38a907f feat: the page logs its buttons, boxes and errors (ticket 05)

## Time Spent

10m (ticket-start.js to ticket-complete.js)
