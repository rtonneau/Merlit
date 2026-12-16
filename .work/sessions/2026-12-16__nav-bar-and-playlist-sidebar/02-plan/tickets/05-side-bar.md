# Ticket 05: side-bar

**Model:** heavy
**Effort:** high

**Acceptance Criteria:**
- [ ] Every view has the side bar at its left: the fixed entries, then the tree of Collections, each with its number of papers.
- [ ] The Collections are loaded again after each edit of one, each time the Library loads its papers again, and with the 10 s count timer, so a paper added or a file synced from another machine shows without a reload.
- [ ] A click on an entry in any view opens the Library on its papers, closes an open paper, marks the entry, and asks first when input would be lost (`dashboard/Entry opens the Library on its papers`).
- [ ] The Library's filters, sorting and full-text search cover the open entry only (`dashboard/Open collection limits the search`); Recently added opens newest first.
- [ ] The logo, the Library tab and Add papers go back to all papers (`dashboard/Logo leads back to the Library`). So does a click on a tag or an author, which shows all its papers. Find in library and opening a paper from another view keep the open entry.
- [ ] One button collapses and shows the side bar, and the state is remembered (`dashboard/Collapsed side bar stays collapsed`).
- [ ] An unreadable collections file shows its reason in the side bar, and the Library goes on working.

**Files to Touch:**
- `dashboard/web/src/collections/SideBar.svelte` (new)
- `dashboard/web/src/collections/collections.ts` (new)
- `dashboard/web/src/collections/index.ts` (new)
- `dashboard/web/src/App.svelte`
- `dashboard/web/src/menuCommands.ts`
- `dashboard/web/src/library/Library.svelte`
- `dashboard/web/test/collections.test.ts` (new)
- `dashboard/web/test/menuCommands.test.ts`
- `dashboard/README.md`

**Verification Step:**

Run:
```bash
cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build
```

Expected:
All tests pass, no type or lint error.

Browser check (script and screenshots in the session's scratch dir): serve a sandbox Data root made from `tests/fixture/` with `cargo run -p merlit -- dashboard --data <sandbox>`, then with a hand-written `collections.toml`: open each entry from the Library, from Issues and from a paper; search the full text in one; click a tag, an author, Find in library and the logo, and see which entry is open after each; collapse and reload; break the file and read the reason.

**Notes:**

Keep the tree logic (order, depth, counts) and the rule for the open entry in `collections.ts`, where the tests reach it.
