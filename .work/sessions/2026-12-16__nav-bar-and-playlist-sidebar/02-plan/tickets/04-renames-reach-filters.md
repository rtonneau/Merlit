# Ticket 04: renames-reach-filters

**Model:** heavy
**Effort:** high

**Acceptance Criteria:**
- [ ] A tag or author rename or merge rewrites the saved filters that use it, and is put back with the rest when the rename fails (`dashboard/Rename reaches the saved filters`).
- [ ] `collections.toml` is written and put back through the temporary-file save of ticket 3, never in place; a test makes the rename fail after that save and finds the old file byte for byte.
- [ ] A tag or author rename or merge with an unreadable `collections.toml` is refused with the reason before anything is written.
- [ ] The Confirm request for a tag or author rename or merge counts `collections.toml` among the files it changes when a saved filter changes, so a change of it since the request ends the request; a test covers it.
- [ ] Removing a tag leaves the saved filters as they are.

**Files to Touch:**
- `dashboard/src/collections.rs`
- `dashboard/src/cardmeta.rs`
- `dashboard/src/tags.rs`
- `dashboard/src/authors.rs`
- `dashboard/README.md`

**Verification Step:**

Run:
```bash
cargo test -p merlit-core && cargo test -p merlit-dashboard
```

Expected:
All tests pass.

**Notes:**

Renames go through `cardmeta::write_and_run`, which writes and restores with a plain `fs::write`. The Confirm request fingerprints the files of `Planned.files`.
