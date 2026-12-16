# Ticket 09: smart-collections

**Model:** medium
**Effort:** medium

**Acceptance Criteria:**
- [ ] With at least one filter set, the Library offers "Save as smart collection", with a name and a place (top level or a hand-picked Collection, the open one by default).
- [ ] Opening a Smart collection shows its saved filters as a line of text and leaves the Library's own filter controls empty; these and the full-text search then only narrow its papers, and never change what is saved (`dashboard/Open collection limits the search`).
- [ ] "Edit filters" loads the saved filters into the Library's controls; while editing, the Library shows what they match within the parent (the whole base at the top level), full-text search is off, and the user saves them to it, saves them as a new one, or cancels.
- [ ] Leaving while the edited filters are not saved asks first, as for other unsaved input.
- [ ] The side bar marks a Smart collection apart from a hand-picked one, and says when its tag no longer exists.
- [ ] The Library's text filter passes the same table of cases as the core's.

**Files to Touch:**
- `dashboard/web/src/collections/SmartForm.svelte` (new)
- `dashboard/web/src/collections/SideBar.svelte`
- `dashboard/web/src/collections/collections.ts`
- `dashboard/web/src/library/Library.svelte`
- `dashboard/web/test/collections.test.ts`
- `dashboard/README.md`

**Verification Step:**

Run:
```bash
cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build
```

Expected:
All tests pass, no type or lint error.

Browser check (script and screenshots in the session's scratch dir): serve a sandbox Data root made from `tests/fixture/` with `cargo run -p merlit -- dashboard --data <sandbox>`, then set filters, save them inside a hand-picked Collection and at the top level, narrow the open Smart collection and see that nothing is saved, edit and save its filters, cancel an edit, leave an unsaved one, then remove the tag in the Tags view and read the mark.

**Notes:**

Move the Library's filter expression into a plain `.ts` function so the test can run the table `test/fixture-extra/smart-filter-cases.json` of ticket 2 against it. The matching rule of the edit mode belongs there too, tested with a parent. The text box is also the full-text query: only its text filter is ever saved.
