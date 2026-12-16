# Ticket 03: collections-server

**Model:** heavy
**Effort:** high

**Acceptance Criteria:**
- [ ] `GET /api/collections` gives the Collections in order, each with id, name, parent, kind, filters, its own papers and its resolved papers, plus the resolved papers of the fixed entries; a removed tag is marked on the Smart collection that uses it (`dashboard/Removed tag is said`).
- [ ] Routes create, rename, move, set filters, delete, and add or remove papers; a refusal gives its reason, an unknown Collection or paper gives 404.
- [ ] Edits take the Dashboard's write lock and are saved under a live Ingest run or Batch (`dashboard/Collections change under a live run`).
- [ ] An unreadable file refuses every edit with the reason and stays byte for byte as it was, and so does a save that fails (`dashboard/Collections file is never lost`).
- [ ] No edit of a Collection changes a file other than `collections.toml`.
- [ ] `/api/search` takes a Collection id or a fixed entry, and then counts and returns only hits of its papers, the limit applied after that (`dashboard/Open collection limits the search`).
- [ ] The new routes are closed to agents, and the route table test of `link.rs` names them.

**Files to Touch:**
- `dashboard/src/collections.rs` (new)
- `dashboard/src/lib.rs`
- `dashboard/src/search.rs`
- `crates/core/src/search.rs`
- `dashboard/src/dto.rs`
- `dashboard/src/link.rs`
- `dashboard/web/src/generated/api.d.ts`
- `dashboard/README.md`

**Verification Step:**

Run:
```bash
cargo test -p merlit-core && cargo test -p merlit-dashboard && cd dashboard/web && npm run typecheck
```

Expected:
All tests pass, `generated_api_types_are_current` included.

**Notes:**

Regenerate the types with `GENERATE_API_TYPES=1 cargo test -p merlit-dashboard generated_api_types`. A save writes a temporary file beside `collections.toml` and renames it over the old one; ticket 4 reuses it for the renames.
