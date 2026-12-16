# Ticket 02: add-papers-closes

**Model:** medium
**Effort:** medium

**Acceptance Criteria:**
- [ ] `dashboard/Second click closes the panel`: with the Library on screen, no paper open and the panel open, Add papers (nav bar or File menu) closes it without a question and without resetting the Library; ticked PDFs are ticked when it opens again.
- [ ] `dashboard/Going to the Library closes the panel`: the Library tab, the logo and an entry of the side bar close it; `dashboard/Logo leads back to the Library` covers the panel too.
- [ ] `dashboard/Add papers opens from elsewhere`: from another view or an open paper, Add papers shows the Library with the panel open.
- [ ] `dashboard/Closed panel stops nothing`: closing does not cancel an upload or stop following a live run; the live-run badge still shows.
- [ ] `dashboard/Unsaved input is kept from the nav bar`: closing the panel with Library, the logo, a side bar entry or Add papers never drops unsaved input without the question; a toggle that only hides the panel asks nothing.
- [ ] Tools > Scan for new PDFs opens the panel, or keeps it open, and scans.
- [ ] The Close button of the panel still works, and the next Add papers click then opens it.
- [ ] Old uploads are removed only by the scan of a click that opens the panel; a click that closes it leaves no mark behind.

**Files to Touch:**
- `dashboard/web/src/App.svelte`
- `dashboard/web/src/library/Library.svelte`
- `dashboard/web/src/ingest/Ingest.svelte`
- `dashboard/web/src/menuCommands.ts`
- `dashboard/web/src/screen/screen.ts`
- `dashboard/web/src/oneUse.ts` (only if the mark needs a way to be dropped)
- `dashboard/web/test/menuCommands.test.ts`
- `dashboard/web/test/oneUse.test.ts`
- `.work/changelog/` (the fragment of this session)

**Verification Step:**

Run:
```bash
cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build
```

Expected:
All pass; `menuCommands.test.ts` covers open, close, open from a paper, Scan with the panel already open, and no click mark left by a close, with the `// scenario:` lines. In a browser on a fixture copy, the panel closes on a second Add papers, on Library, on the logo and on a side bar entry, and a ticked PDF is still ticked when it opens again.

**Notes:**

Today `add` is a counter that `Ingest.svelte` reacts to (`reveal`) by setting its own `open` to true; a Library that mounts again with `add > 0` opens the panel again. Replace the counter by a state the App owns and binds down to the panel, so leaving to another view and coming back by the Library tab finds it closed. `Ingest` is unmounted with the Library view: what is ticked is kept while the Library stays mounted, as today. The decision to toggle belongs in `menuCommands.ts` (nav bar and menu share it); it needs to know whether the panel is open and whether a paper is open (the `paper` controls are registered in `views` while one is). `tools.scan` uses `open('Add papers')`: keep it on the always-open path. `NavBar.svelte` and `SideBar.svelte` need no change: both go through `App.svelte`. The agent's `refresh` of an open panel stays as it is.
