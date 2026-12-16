# Ticket 07: side-bar-settings

**Model:** fast
**Effort:** medium

**Acceptance Criteria:**
- [ ] Settings has one switch for each fixed entry, saved in the Machine settings with the form's own Save; after it the side bar follows without a reload (`dashboard/Fixed entries can be hidden`).
- [ ] All three show when nothing is set, and the setting survives a theme change from the menu and an older settings file.

**Files to Touch:**
- `dashboard/web/src/settings/Settings.svelte`
- `dashboard/web/src/collections/SideBar.svelte`
- `dashboard/web/src/App.svelte`
- `crates/cli/src/settings.rs`
- `dashboard/src/settings.rs`
- `dashboard/web/src/generated/api.d.ts`
- `dashboard/README.md`

**Verification Step:**

Run:
```bash
cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build && cd ../.. && cargo test -p merlit-cli && cargo test -p merlit-dashboard
```

Expected:
All tests pass, no type or lint error.

Browser check (script and screenshots in the session's scratch dir): serve a sandbox Data root made from `tests/fixture/` with `cargo run -p merlit -- dashboard --data <sandbox>`, then switch each entry off and on with Save, leave the form with an unsaved switch (the question shows), change the theme, reload, and see the side bar follow.

**Notes:**

The menu's theme save sends all the machine settings back.
