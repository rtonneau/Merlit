# Ticket 01: collection-name-box

**Model:** medium
**Effort:** medium

**Acceptance Criteria:**
- [ ] `dashboard/New collection asks for its name`: "+" opens a bordered box (the input has `type="text"`) with the placeholder "Name of the collection", focused, with Add and Cancel; Enter and Add create the collection.
- [ ] `dashboard/Typed name survives a click elsewhere`: a blur with text in the box keeps the box and the text, and sends nothing.
- [ ] `dashboard/Empty box closes`: a blur of an empty box (for a rename: an unchanged one), Escape and Cancel close it and send nothing.
- [ ] `dashboard/Refused name stays in the box`: on a refusal the box stays with its text and shows the server's reason; it closes only once the server accepted.
- [ ] Rename and New collection inside use the same box; a rename's button reads Save.
- [ ] A second press on "+" with a typed name keeps that name; a double Enter sends one request.

**Files to Touch:**
- `dashboard/web/src/collections/SideBar.svelte`
- `dashboard/web/src/collections/collections.ts`
- `dashboard/web/test/collections.test.ts`
- `.work/changelog/` (the fragment of this session)

**Verification Step:**

Run:
```bash
cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build
# then, with `cargo run -p merlit -- dashboard --data <fixture copy> --port 7899` running:
node .scratch/tests/2026-12-16__activity-log-and-collection-plus-button/repro.mjs <folder with playwright> <output folder>
```

Expected:
All pass; the new tests in `collections.test.ts` carry the `// scenario:` lines of the four scenarios. `repro.mjs` (extended for this ticket) reports the box with a border wider than 0, the placeholder and the focus, the text kept after a click elsewhere, the reason beside the box after a refused name, and one POST per created collection.

**Notes:**

The tests run in node without a DOM: put the box's rules (what a blur, Escape, submit, refusal does) in plain functions of `collections.ts` and test those; check the markup in a browser with `repro.mjs` of the session's scratch folder on a fixture copy (port 7899, its own `MERLIT_STATE_DIR` and `MERLIT_CONFIG_DIR`), never on the user's Data root. Cause: the base style in `app.css` matches `input[type='text']` only. A click on Cancel or Add blurs the input first: the blur must not swallow that click (check `relatedTarget`). `edit()` swallows the error into `editFailure`: the box needs to know whether it was accepted. `ConfirmDialog` and the unsaved question are not involved: the side bar stays mounted in every view.
