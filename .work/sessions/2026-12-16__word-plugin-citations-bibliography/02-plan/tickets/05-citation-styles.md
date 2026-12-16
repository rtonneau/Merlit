# Ticket 05: citation-styles

**Acceptance Criteria:**
- [ ] A document (ordered citations, each with its works, page, prefix, suffix and hidden author) is formatted into the text of each citation and the bibliography, as runs with italic, bold, superscript and small capitals
- [ ] Numeric ranges such as [1-3], author-year suffixes such as 2020a and 2020b, pages, prefix and suffix are right in the stored expected output of every bundled style
- [ ] Names stored as `Surname I.` and as `Surname, Given` both come out with the surname as the surname
- [ ] Bundled: Vancouver, IEEE, APA, Chicago author-date, Harvard, Elsevier numeric, Elsevier Harvard, Nature, ACS and Springer basic ; a style whose output is wrong is left out and named in Review Notes, and Vancouver, IEEE, APA and Elsevier numeric at least are right
- [ ] User styles are read from `styles/` of the Data root
- [ ] `word-citations/Unusable style file is refused`
- [ ] A test fixes the list of bundled styles, so none is dropped unnoticed
- [ ] The style list returns the name and the licence credit of each bundled style (CC-BY-SA 3.0), and the README credits them

**Files to Touch:**
- `crates/cite/Cargo.toml`
- `crates/cite/src/lib.rs`
- `crates/cite/src/entry.rs`
- `crates/cite/src/styles.rs`
- `crates/cite/tests/`
- `Cargo.toml`
- `Cargo.lock`
- `README.md`

**Verification Step:**

Run:
```bash
cargo test -p merlit-cite && cargo build --workspace --locked
```

Expected:
All tests pass and the workspace builds.

**Notes:**

New crate with `hayagriva` 0.10.1, so the core stays free of it. Use `BibliographyDriver` over the whole document: `standalone_citation` does no year suffixes. Trap: the cards and `library.bib` hold `Champion C.`, which BibTeX rules read as given name Champion; convert to `Champion, C.` first, with care for `Tran H. N.`, `Germond J.-F.`, particles and organisations. Hidden author maps to a `CitePurpose`; it has no effect in numeric styles. The expected output must not come from `hayagriva` itself: take it from a reference CSL processor (citeproc-js) run in the scratch folder on the same made-up works, store only its text in the tests, and do not add that program to the repository. Dependent CSL styles (only a link to a parent) must be refused with a reason that names the parent.

**Running without the user:** this run is unattended (`02-plan/plan.md`, "Running without stops"). Never wait for an answer or a click. For a choice left open, follow `01-grill/resume.md` and the specs, else take the simplest option that keeps the user's data safe, and write it in Review Notes. Stop only for a permission denial, a danger to the user's real files, or a needed change to the agreed specs. Never report failing work as done.
