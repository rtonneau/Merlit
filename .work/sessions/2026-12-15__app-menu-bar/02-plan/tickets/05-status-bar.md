# Ticket 05: status-bar

**Effort:** medium

**Acceptance Criteria:**
- [ ] In the App window the header is gone and a bar at the bottom shows the Data root, the open Issues (red when one is an error), the queued Tasks and the agent link with its panel, which opens upwards.
- [ ] The counts follow the base as the header's do, and a click on one opens its view (`desktop-app/Counts stay visible`).
- [ ] The agent's notices and the out-of-date message show at the top only when there is one.
- [ ] A browser tab keeps the header with its tabs and has no status bar (`desktop-app/Browser keeps its header`).
- [ ] No content is hidden behind the bar, in light and dark theme, at the smallest window size and at 200 % zoom.

**Files to Touch:**
- `dashboard/web/src/App.svelte`
- `dashboard/web/src/shell/Header.svelte`
- `dashboard/web/src/shell/StatusBar.svelte`
- `dashboard/web/src/shell/Notices.svelte`
- `dashboard/web/src/shell/shell.ts`
- `dashboard/web/src/shell/index.ts`
- `dashboard/web/src/shared/LinkBadge.svelte`
- `dashboard/web/src/appWindow.ts`
- `dashboard/web/src/paper/Paper.svelte`
- `dashboard/web/test/shell.test.ts`
- `dashboard/README.md`

**Verification Step:**

Run:
```bash
cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build
```

Expected:
all tests pass, no type or lint error; the App window shows the bar and a browser tab on the same server shows the header

**Notes:**

The page knows that it is in the App window by `window.ipc`, as `appWindow.ts` already tests; decide it once, before the first paint, so the header does not flash. Extract the header and the notices, now inline in `App.svelte`, into the new folder `shell/`. Search for heights computed from the header (`sticky`, `top-`, `100vh`), above all in `Paper.svelte` and its panes. Put the choice of layout and the count colours in `shell.ts` for vitest.
