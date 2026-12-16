# Ticket 01: nav-bar

**Status:** ✅ Done

## Local Test Result

`cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build`: 130 tests pass (11 files), svelte-check 0 errors 0 warnings, eslint clean, build writes dist (chunk-size warning only). Not run: the browser/App-window click check (no browser driver here).

## Review Notes

Base: 482b0f533e3453e7523a3f9da7cc969141f1a727. Pre-existing changes: only the session files under .work/ (owned by the gps scripts).

Header.svelte renamed NavBar.svelte and shown in both layouts. Logo is a button (aria-label). Logo, tabs and status-bar counts call App `navigate`, which runs the menu command (`viewCommand` in menuCommands.ts), so the existing unsaved-input question applies. `counts` prop: true in a browser (counts, link, Data root), false in the App window (status bar keeps them). shell.test.ts traces renamed to the new scenarios; new test for viewCommand. README section updated; AGENTS.md needed no change.

Parent: the browser check ran with .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/01-nav.mjs, in Chrome and in the real App window over CDP: every tab, the logo from a view, a paper and a filter, Cancel and Discard on unsaved card input, the counts in the right bar: all ok (evidence/01-browser.png, 01-app.png). Fixed in review: the App window's Issues tab repeated the count in its tooltip; line endings back to LF. No independent review (risk policy: no security, API or migration change, verification seen passing). Accepted. Requested model sonnet, effort medium.

## Blockers / Challenges

None. Gap: the manual browser/App-window check of the Verification Step is not done.

Closed by the parent: the check was run afterwards, see Review Notes.

## Commits

- 830b69a feat: nav bar with the logo and the view tabs in the app and the browser (ticket 01)

## Time Spent

5m (ticket-start.js to ticket-complete.js)
