# Ticket 05: status-bar

**Status:** ✅ Done

## Local Test Result

`cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build`: all passed (new test/shell.test.ts: layout choice, Issues colour). Not checked here: the open window and browser (parent), 1280 px header fit.

## Review Notes

- Base: d2a5026dd272aec6faba6fea4d4e565314e7ae56; tree clean but for gps's own session files. Recovery passes used: 0.

Code reading only. Layout decided once by `layoutOf()` (window.ipc) at App init. Status bar is `sticky bottom-0` as last child of a flex column, so it takes space and hides no content; LinkBadge `up` opens its panel upwards. Notices (menu failure, agent notes, out-of-date) are in `Notices.svelte`, shown inside the header in a tab and above main in the App window. Header: gap/padding reduced, logo shrink-0, tabs whitespace-nowrap, nav flex-wrap, root path only from 2xl. Authors aside max-height lowered by 2rem for the bar. Paper.svelte needed no change (no header-derived heights).

- Parent acceptance, correction pass 1 of 1 (inline): notices scrolled away in the App window, where the header used to hold them; they are now pinned at the top. Seen in the App window: status bar at 1280 px, at 640 px with 200 % and at 400 px, link panel upwards, failed-command notice, paper view; in headless Edge: the header on one line at 1280 px, on two at 900 px, no status bar, no overflow. Seen in the dark theme only; the light one uses the same classes as the header had. No separate reviewer: layout only, diff read.

## Blockers / Challenges

None

## Commits

- 233a90f feat(app): replace the header with a status bar (ticket 05)

## Time Spent

7m (ticket-start.js to ticket-complete.js)
