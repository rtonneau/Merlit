# Ticket 02: add-papers-closes

**Status:** ✅ Done

## Local Test Result

`cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build`: 12 files, 159 tests passed (4 new in `menuCommands.test.ts`: open, close without question or reset, open from another view and from an open paper, Scan with the panel open or closed); typecheck 0 errors; lint clean; build ok (chunk-size warning only).
Browser, fixture copy on port 7899 (`.scratch/tests/2026-12-16__activity-log-and-collection-plus-button/panel.mjs`, output in `evidence/panel-browser.txt`): Add papers opens the panel, a PDF ticked, second click closes, third reopens with the PDF still ticked; closed by the Library tab, the logo and the All papers side bar entry; Add papers from Issues opens it; the Library tab from Issues finds it closed.

## Review Notes

- Base: 71a3f1234b9425837a305895f06a7fb6628a5f66. Pre-existing changes: none outside the session record. Recovery passes used: 0.

The App owns `panel` (replacing the `add` counter) and binds it to `Library` (`adding`) and `Ingest` (`open`, bindable). `go()` sets it: true for Add papers, false for any other button, the logo and side bar entries. The toggle is in `menuCommands.ts` (`panelShows`: on the Library, no `paper` controls, panel open): a second Add papers only calls `closePanel`, so no `go`, no reset, no click mark, no question (hiding drops nothing); Add papers that leaves a view or paper still asks through `open`. `tools.scan` refreshes an open panel without a toggle. `Ingest` drops a leftover mark when it opens on an existing scan. An upload or live run is not touched by closing; the badge shows while closed.
Behaviour change: Ingest no longer opens itself when it finds a live run on mount (it would reopen the panel after the Library tab closed it); the badge shows instead. Not changed: `oneUse.ts` and `oneUse.test.ts` (no new way to drop the mark was needed), `screen.ts`.

- Parent: diff and evidence inspected, accepted. The dropped auto-open on a live run is needed by 'Going to the Library closes the panel'; the badge still shows the run. No separate review: UI only, verification seen passing. Implementer: sonnet, medium.

## Blockers / Challenges

First version closed the panel when opening it (Add papers goes through the Library branch of `go`); found in the browser, fixed. The first cargo build could not overwrite the running dev server; I stopped my own server (port 7899) by PID.

## Commits

- 326e6f8 fix: Add papers closes on a second click and on going to the Library (ticket 02)

## Time Spent

6m (ticket-start.js to ticket-complete.js)
