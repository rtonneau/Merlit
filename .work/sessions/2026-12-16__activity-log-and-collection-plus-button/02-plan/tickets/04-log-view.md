# Ticket 04: log-view

**Model:** medium
**Effort:** medium

**Acceptance Criteria:**
- [ ] `dashboard/Tab opens its view`: a Log tab after Maintenance opens the Log view and is marked; View > Log in the native menu and the agent's `view` command open it too.
- [ ] The view lists the entries newest first with time, action, source, result, reason and count, and refreshes while it is open.
- [ ] Details are hidden until Show details is on; the choice is remembered.
- [ ] `dashboard/Log is narrowed and copied`: All or Errors only, a text search, and Copy, which copies the lines shown as text.
- [ ] `dashboard/New errors are counted on the tab`: a red count of the errors since the view was last opened, cleared by opening it, in the App window and in a browser, and right after old entries were dropped.
- [ ] When the Log cannot be read, the view says why.

**Files to Touch:**
- `dashboard/web/src/log/Log.svelte` (new)
- `dashboard/web/src/log/log.ts` (new)
- `dashboard/web/src/log/index.ts` (new)
- `dashboard/web/src/App.svelte`
- `dashboard/web/src/shell/NavBar.svelte`
- `dashboard/web/src/menuCommands.ts`
- `dashboard/web/src/screen/screen.ts`
- `dashboard/web/test/log.test.ts` (new)
- `dashboard/web/test/menuCommands.test.ts`
- `dashboard/web/test/screen.test.ts`
- `crates/app/src/menu.rs`
- `crates/cli/src/mcp/tools.rs`
- `dashboard/README.md`
- `README.md`
- `.work/changelog/` (the fragment of this session)

**Verification Step:**

Run:
```bash
cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build && cd ../.. && cargo test --workspace
```

Expected:
All pass; `log.test.ts` tests the filter, the copied text and the error count with the `// scenario:` lines. In a browser on a fixture copy: create a collection, create one with a refused name, and read both in the Log, the second with its reason; the tab shows 1 in red before the view is opened and nothing after.

**Notes:**

The menu tests of `crates/app` read `PAGE_COMMANDS` from `menuCommands.ts`: add `view.log` on both sides and to the View menu. The view list is in three places: `VIEWS` in `screen.ts`, the enum in `crates/cli/src/mcp/tools.rs` and `NavBar.svelte`. Keep the rules (filter, copied text, count) in `log.ts` as plain functions, tested in node like the other modules. The mark of the last seen error can live in `localStorage`, like the side bar's state, and compares entry ids, so a trimmed Log does not break it. The poll of `refreshCounts` (10 s) can carry the count.
