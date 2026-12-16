# Ticket 03: references-view

**Status:** ✅ Done

## Local Test Result

`cd dashboard/web && npm run build && npm test && npm run typecheck && npm run lint && cd ../.. && cargo test -p merlit-app`: exit 0 (build, vitest incl. `test/references.test.ts`, svelte-check, eslint; merlit-app 46 passed). Also `cargo test -p merlit-dashboard references`: 10 passed (new test `a_listed_reference_whose_doi_a_paper_has_names_the_paper`). Logs: `.scratch/tests/2026-12-16__word-plugin-citations-bibliography/03-verify.log`, `03-server.log`.

## Review Notes

Base: `33e2fd59b3c9512bf171f2d48acdeb88bbf9706f`; no pre-existing changes but the gps session config. Corrections used: 0.

- References tab (nav bar, View menu `view.references` without a shortcut, `menuCommands.ts`, screen `VIEWS`/registry) lists the Listed references with a filter; the Library is untouched (the server never puts them in `library.bib`).
- Add by DOI, by Crossref title search (candidate then DOI lookup) and by hand; edit through the same form. A failed lookup shows the reason and keeps the by-hand form usable.
- Removal asks inline first and says documents citing it keep their own copy. A 409 replaces the list with `current`, shows the message and keeps the form and the typed input. A 422 same-DOI shows the paper (button to open it); a same title and year offers "Add anyway".
- `unsaved()` covers the open form, typed DOI/search text and a running request; `refresh` keeps them or refuses when the edited reference left the list.
- Links: `url` and DOI only through `safeHref`/`doiHref` (http and https only), tested.
- Deviation, server side (outside the listed Files to Touch): the list gave no way to tell that a paper took a reference over, so `ReferenceView` gained `paper` (folder of the paper that has its DOI, else null) in `dashboard/src/dto.rs` and `dashboard/src/references.rs`, `api.d.ts` regenerated. Needed for `reference-list/Ingested paper takes over`.
- Shortcuts: the form's type list is a hand copy of the core `TYPES` (commented); no Import file UI (no criterion asks for it in this ticket).

**Acceptance (parent):** diff read, verification re-run, and the view driven in a browser on a made-up base (edit, add, refusal, remove). Parent fixes: opening another form no longer drops typed input, mastersthesis/inbook keep their type, a test ties the form's types to the core's, clearer missing-details message.

## Blockers / Challenges

Svelte markup does not support TypeScript constructor parameter properties; the `Refusal` class uses plain fields. No other problem.

## Commits

- 7bedc4b feat: References view in the Dashboard (ticket 03)

## Time Spent

10m (ticket-start.js to ticket-complete.js)
