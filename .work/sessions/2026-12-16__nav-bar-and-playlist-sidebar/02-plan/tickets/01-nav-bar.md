# Ticket 01: nav-bar

**Model:** medium
**Effort:** medium

**Acceptance Criteria:**
- [ ] The App window and a browser tab both show the nav bar at the top: logo, Library, Issues, Tasks, Tags, Authors, Semantic, Maintenance, Add papers, Settings; the open view's tab is marked (`dashboard/Tab opens its view`).
- [ ] The logo is a button with an accessible name; it opens the full Library from any view or paper, with no paper and no filter (`dashboard/Logo leads back to the Library`).
- [ ] The logo and the tabs ask the existing unsaved-input question first, through the same code as the menu commands (`dashboard/Unsaved input is kept from the nav bar`).
- [ ] The App window keeps its status bar with the Data root, counts and agent link, and its nav bar does not repeat them (`desktop-app/Status bar keeps the counts`).
- [ ] A browser tab has no status bar; its nav bar shows the Data root, the counts and the agent link (`desktop-app/Browser shows the counts in the nav bar`).
- [ ] The old scenario traces in `shell.test.ts` name the new scenarios.

**Files to Touch:**
- `dashboard/web/src/shell/Header.svelte` (renamed `NavBar.svelte`)
- `dashboard/web/src/shell/shell.ts`
- `dashboard/web/src/shell/index.ts`
- `dashboard/web/src/App.svelte`
- `dashboard/web/src/menuCommands.ts`
- `dashboard/web/test/shell.test.ts`
- `dashboard/web/test/menuCommands.test.ts`
- `dashboard/README.md`
- `AGENTS.md`

**Verification Step:**

Run:
```bash
cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build
```

Expected:
All tests pass, no type or lint error, and the build writes `dist`.

Browser check (script and screenshots in the session's scratch dir): serve a sandbox Data root made from `tests/fixture/` with `cargo run -p merlit -- dashboard --data <sandbox>`, then click each tab and the logo from a view, from an open paper and with a filter set, and once with unsaved card input (the question shows, Cancel keeps the input). Open `cargo run -p merlit -- app --data <sandbox>` too: the nav bar is under the menu bar, the status bar is at the bottom, and no count shows twice.

**Notes:**

`createMenuCommands` already has an `open(view)` that asks before it leaves; reuse it for the bar instead of a second check. The status bar's counts and the notices must go on working. The logo is `public/merlit-icon.svg`.
