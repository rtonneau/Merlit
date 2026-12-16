# Ticket 06: edit-collections

**Model:** medium
**Effort:** high

**Acceptance Criteria:**
- [ ] The user creates (at the top level or inside a hand-picked Collection) and renames Collections in the side bar.
- [ ] Deleting asks first and names how many Collections inside go too (`dashboard/Deleting asks and keeps the papers`); when the open one goes, the Library shows all papers.
- [ ] Dragging a Collection reorders or nests it, with Move up, Move down and Move into as the keyboard way; a refusal shows its reason.

**Files to Touch:**
- `dashboard/web/src/collections/SideBar.svelte`
- `dashboard/web/src/collections/collections.ts`
- `dashboard/web/src/App.svelte`
- `dashboard/web/test/collections.test.ts`
- `dashboard/README.md`

**Verification Step:**

Run:
```bash
cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build
```

Expected:
All tests pass, no type or lint error.

Browser check (script and screenshots in the session's scratch dir): serve a sandbox Data root made from `tests/fixture/` with `cargo run -p merlit -- dashboard --data <sandbox>`, then create three Collections, nest one, reorder by drag and by keyboard, try to drop a parent into its child, rename one, delete the parent, and compare `collections.toml` after each step.

**Notes:**

What a drop asks of the server (parent and position) is computed in `collections.ts` and tested there.
