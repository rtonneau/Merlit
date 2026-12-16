# Ticket 02: collections-core

**Model:** heavy
**Effort:** high

**Acceptance Criteria:**
- [ ] `merlit-core` reads and writes `collections.toml`: ordered Collections, each with a stable id, a name, an optional parent id, and either `papers` (folders) or `filters` (tag, author, year, text); a written file reads back the same. The caller gives the new id; an id already in the file is refused.
- [ ] Pure edits: create, rename, move (parent and position), delete with everything inside, add papers (once each), remove papers, set filters. A move into itself, its own child or a Smart collection is refused with a reason (`dashboard/Collection moves with its children`), and so is adding a paper or a Collection to a Smart collection (`dashboard/Papers are not added by hand`).
- [ ] Removing a paper that a Collection shows only through one inside it removes nothing and names the one that holds it (`dashboard/Paper of a child is removed in the child`).
- [ ] The resolved papers of a hand-picked Collection are its own and those of every Collection inside it, once each (`dashboard/Parent shows the papers of its children`); those of a Smart collection match all its filters (`dashboard/Filters become a smart collection`), within the hand-picked papers of its parent and the hand-picked Collections below that parent (`dashboard/Smart collection narrows its parent`).
- [ ] The fixed entries are resolved too, with today's date as a parameter: added in the last 30 days, newest first (`dashboard/Recently added lists the last 30 days`), and papers no hand-picked Collection holds (`dashboard/Papers in no collection are found`).
- [ ] `merlit check` fails on an invalid file, naming the Collection and the reason (`base-check/Invalid collections file is an error`), and warns about a missing paper (`base-check/Missing paper is a warning`); a Data root without the file passes.
- [ ] `collections.toml` is in `DATA_PATHS`, the list that keeps base content out of the public repository.
- [ ] The text filter is tested on a JSON table of cases that ticket 9 also runs against the Library's filter.
- [ ] The Data root template says what `collections.toml` is, and that a content agent reads it and edits it only when the user asks.

**Files to Touch:**
- `crates/core/src/collections.rs` (new)
- `crates/core/src/lib.rs`
- `crates/core/src/check/collections.rs` (new)
- `crates/core/src/check/mod.rs`
- `crates/core/src/check/tests.rs`
- `crates/merlit/tests/check.rs`
- `dashboard/web/test/fixture-extra/smart-filter-cases.json` (new)
- `templates/data-root/AGENTS.md`
- `crates/cli/src/data/paths.rs`

**Verification Step:**

Run:
```bash
cargo test -p merlit-core && cargo test -p merlit --test check --test data --test data_migrate
```

Expected:
All tests pass.

**Notes:**

No file access in the core: it takes and returns text or reads through `FileSource`. Papers that no longer exist are left out of the resolved lists but kept in the file. The Library's text filter looks, ignoring case, in the key, title, folder, tags and authors (`Library.svelte`, `shown`).
