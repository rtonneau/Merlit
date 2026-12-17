# Ticket 01: references-core

**Acceptance Criteria:**
- [ ] `references.bib` is parsed into Listed references (key, type, fields) and written back with the same entries; a missing file is an empty list
- [ ] Adding makes a key in the `Surname_Year` form that no card or Listed reference uses (suffix a, b, ...)
- [ ] Matching finds a paper or Listed reference by cleaned DOI, and reports same title and year as a likely duplicate
- [ ] `base-check/Invalid references file is an error`
- [ ] `base-check/Reference that became a paper is a warning`
- [ ] `references.bib` and `styles/` are in the data path list, and `merlit build bib` leaves `references.bib` as it is and takes no entry from it (tested)

**Files to Touch:**
- `crates/core/src/references.rs`
- `crates/core/src/lib.rs`
- `crates/core/src/bib.rs`
- `crates/core/src/check/references.rs`
- `crates/core/src/check/mod.rs`
- `crates/core/src/check/tests.rs`
- `crates/cli/src/data/paths.rs`
- `crates/merlit/tests/check.rs`
- `crates/merlit/tests/build_bib_index.rs`
- `crates/merlit/tests/data.rs`

**Verification Step:**

Run:
```bash
cargo test -p merlit-core && cargo test -p merlit --test check --test data --test data_migrate --test build_bib_index
```

Expected:
All tests pass.

**Notes:**

Follow `collections.rs` (model, parse, dump, edit errors) and `check/collections.rs`. `bib::parse` keeps only the last entry of a repeated key and drops what it cannot read: the check needs both, with line numbers, so the parser must report them without changing what `library.bib` gives. The core stays pure (no file access, builds for wasm32). `dedup::clean_doi` and `dedup::normalise` exist.

**Running without the user:** this run is unattended (`02-plan/plan.md`, "Running without stops"). Never wait for an answer or a click. For a choice left open, follow `01-grill/resume.md` and the specs, else take the simplest option that keeps the user's data safe, and write it in Review Notes. Stop only for a permission denial, a danger to the user's real files, or a needed change to the agreed specs. Never report failing work as done.
