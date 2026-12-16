# Ticket 03: references-view

**Acceptance Criteria:**
- [ ] A References tab lists the Listed references, with a filter, and the Library never shows them
- [ ] The user adds by DOI, by title search and by hand, and edits an entry
- [ ] `reference-list/Removal asks first`
- [ ] `reference-list/Change made elsewhere is not overwritten`: the view shows the new content and keeps the input
- [ ] `reference-list/Ingested paper takes over`: the view marks such an entry and offers to remove it
- [ ] Unsaved input is kept when a tab is clicked, as in the other views

**Files to Touch:**
- `dashboard/web/src/references/`
- `dashboard/web/src/App.svelte`
- `dashboard/web/src/shell/NavBar.svelte`
- `dashboard/web/src/screen/`
- `dashboard/web/src/menuCommands.ts`
- `dashboard/web/test/references.test.ts`
- `crates/app/src/menu.rs`

**Verification Step:**

Run:
```bash
cd dashboard/web && npm run build && npm test && npm run typecheck && npm run lint && cd ../.. && cargo test -p merlit-app
```

Expected:
Build, tests, type check and lint pass; the app tests pass.

**Notes:**

Use the Tags view as the model for layout, dialogs and unsaved input. The View menu of the App window lists the views, with its page side in `menuCommands.ts`; keep both in step.

**Running without the user:** this run is unattended (`02-plan/plan.md`, "Running without stops"). Never wait for an answer or a click. For a choice left open, follow `01-grill/resume.md` and the specs, else take the simplest option that keeps the user's data safe, and write it in Review Notes. Stop only for a permission denial, a danger to the user's real files, or a needed change to the agreed specs. Never report failing work as done.
