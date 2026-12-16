# Ticket 08: add-papers-to-collections

**Model:** medium
**Effort:** high

**Acceptance Criteria:**
- [ ] Library rows can be ticked, with one box for all the shown rows, and "Add to collection" adds the ticked ones.
- [ ] Dragging a row onto a hand-picked Collection adds it, or all the ticked rows when it is one of them; a Smart collection or a fixed entry does not take the drop.
- [ ] A right-click on a row offers Add to collection and, in an open hand-picked Collection, Remove from this collection.
- [ ] Each way leaves the papers in their other Collections and adds none twice (`dashboard/Papers are added from the list`).
- [ ] The paper view has a button that shows which hand-picked Collections hold the paper, and adds or removes it there (`dashboard/Paper view shows and changes its collections`).
- [ ] Removing a paper that is shown through a Collection inside says which one holds it.
- [ ] A click on a row still opens its paper, and the menus work from the keyboard and close with Escape.

**Files to Touch:**
- `dashboard/web/src/collections/CollectionMenu.svelte` (new)
- `dashboard/web/src/collections/SideBar.svelte`
- `dashboard/web/src/collections/collections.ts`
- `dashboard/web/src/library/Library.svelte`
- `dashboard/web/src/paper/Paper.svelte`
- `dashboard/web/test/collections.test.ts`
- `dashboard/README.md`

**Verification Step:**

Run:
```bash
cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build
```

Expected:
All tests pass, no type or lint error.

Browser check (script and screenshots in the session's scratch dir): serve a sandbox Data root made from `tests/fixture/` with `cargo run -p merlit -- dashboard --data <sandbox>`, then add papers by ticked rows, by dragging one row and several, by right-click and from a paper; drop on a Smart collection; remove a paper shown through a Collection inside; click a row to open it; use each menu with the keyboard only.

**Notes:**

One menu component serves the ticked rows, the right-click and the paper view. Ticks are cleared when the open entry changes, and a ticked row that a filter hides is not added.
