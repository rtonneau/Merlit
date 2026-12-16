# Session: activity log and collection plus button

**Date:** 2026-12-16T11:24:06.445Z
**Status:** Grill phase complete
**Size:** Standard

## Problem Statement

In the app, "+" next to Collections seems to do nothing, "Add papers" opens a panel that neither a second click nor Library nor the logo closes, and when something seems not to work there is no place that says whether an action was started and whether it failed.

## Context & Constraints

- **Current behavior:** "+" opens a name box whose `<input>` has no `type`, so the base style `input[type='text']` skips it: no border, no background, only a focus outline; no placeholder, no button. A blur discards the typed name silently. Enter does create the collection (reproduced on a fixture copy in Edge and in the App window). `Ingest.svelte` only ever opens on `reveal`; only its own Close button closes it. Nothing is logged: the server prints two start-up errors to stderr and the Dashboard link keeps 50 agent entries in memory.
- **Pain point:** The user cannot see that the name box opened, loses the name on a click elsewhere, cannot dismiss Add papers the natural way, and has no way to tell what happened after a click.
- **Dependencies:** Keep the agent activity list as it is, the agent gate (a new route is closed to agents by default), the menu rule that a menu command does what its control does, the unsaved-input questions, `Tools > Scan` opening the panel, and the one-scan-per-click rule of `oneUse`.
- **Tech stack:** axum server (`dashboard/src`), Svelte 5 + Tailwind front end (`dashboard/web`), tao/wry window with a native menu (`crates/app`), vitest, cargo tests.

## Success Metrics

- "+" shows a bordered box with a placeholder, Add and Cancel; a typed name survives a click elsewhere and a refusal, and an empty box closes on a click elsewhere.
- A second click on Add papers, a click on Library, on the logo or on a side bar entry closes the panel; ticked PDFs stay ticked.
- After any action in the Dashboard, the Log view shows it with its time, who did it, its result and the reason of a failure, also after a restart.
- With Show details on, a press on any button leaves an entry, also when the button sends nothing to the server.
- No API key and no text typed in a box is ever in the log file.

## Architecture & Approach

- **Name box:** one form in `SideBar.svelte` for new, new inside and rename: `type="text"`, placeholder "Name of the collection", Add (Save for a rename) and Cancel. Enter submits, Escape and Cancel close. A click elsewhere closes it only when it is empty (or, for a rename, unchanged). It closes after the server accepted the edit; a refusal shows its reason at the box and keeps the text.
- **Add papers:** the App owns whether the panel is open and gives it to the Library and the panel, instead of a counter that can only open. The Add papers control (nav bar and File menu) closes it when the Library is on screen with the panel open and no paper open, else opens it. Library, logo and side bar entries close it. Closing hides the panel and keeps its state. Tools > Scan and the agent's commands that need it always open it.
- **Log, server:** a new `dashboard/src/log.rs` with the entries in memory and a JSON Lines file under the state folder (`dataroot::state_path`). A layer over every route records each request that changes or starts something (method other than GET) with a plain name per route, its source (user, or agent by the agent header), result and reason, and every failed GET; bookkeeping routes (link focus and result, the log's own) are left out. Request bodies are never recorded. Maintenance commands, Batches and Ingest runs also record their end when this server sees it. A repeated identical error raises the count of its entry. The newest 1,000 actions and errors and, apart, the newest 1,000 details are kept. A log that cannot be written never fails or delays the action. `GET /api/log` reads it, `POST /api/log` takes the page's entries; both closed to agents.
- **Log, page:** a small module sends the page's entries: one click listener on the document records the label of each button pressed, explicit details record a box opened or cancelled, and script errors, unhandled rejections and an unreachable server are errors (held and sent when the server answers again). Never the value of an input.
- **Log view:** `dashboard/web/src/log/`, a `Log` tab after Maintenance, `View > Log` in the native menu, and the `view` screen command. Newest first, All or Errors only, text search, Show details, Copy of the lines shown. A red count on the tab shows the errors since the view was last opened.

## Assumptions & Trade-offs

- The cause of "+" is inferred: the click works in both hosts, so the near-invisible box and the silent discard are taken as the fault. The Log will show it if something else is wrong.
- Not included: `merlit` commands run in a terminal, a tool for agents to read the log, sending the log anywhere, a Clear button.
- A Batch or an Ingest run that ends while Merlit is closed leaves no end entry; its own log has it.
- Two Dashboards serving the same Data root on two ports share one log file; a trim by one may drop recent lines of the other. Accepted.
- The log holds names of papers, tags and collections (from paths and button labels); it stays on the machine.

## Open Questions

None.

## Notes

- Reproduction scripts are in `.scratch/tests/2026-12-16__activity-log-and-collection-plus-button/` (`repro.mjs` for a browser, `app.mjs` for the App window over a WebView2 debugging port).
- The App window needs a rebuild and `dashboard/install.ps1` before the user sees the fixes.
- The glossary has the new term **Log**.
