# Ticket 03: specs-workflows-and-search

**Model:** inherit
**Effort:** inherit

**Acceptance Criteria:**
- [ ] `.work/specs/` holds valid living specs for issues-and-rulings, task-batches, authors, external-services and search, about 4 to 8 requirements each
- [ ] Every requirement is checked against the code; any disagreement with the docs is listed in the commit log
- [ ] Existing tests that prove a scenario carry a `scenario:` comment with its capability and exact name
- [ ] No product code changes and no new tests

**Files to Touch:**
- `.work/specs/issues-and-rulings/spec.md`
- `.work/specs/task-batches/spec.md`
- `.work/specs/authors/spec.md`
- `.work/specs/external-services/spec.md`
- `.work/specs/search/spec.md`
- `crates/merlit/tests/*.rs, crates/cli/src/**, crates/core/src/**, crates/semantic/** (comments on tests only)`

**Verification Step:**

Run:
```bash
node C:/Users/rtonneau/.claude/plugins/cache/grill-plan-ship/grill-plan-ship/4.3.0/skills/gps/scripts/spec.js validate && node C:/Users/rtonneau/.claude/plugins/cache/grill-plan-ship/grill-plan-ship/4.3.0/skills/gps/scripts/spec.js && cargo test --workspace --no-run && git diff main -- crates dashboard
```

Expected:
The specs are valid (13 capabilities), each new capability is listed with the traced count that its added comments should give (a lower count means a misspelled name), every test target compiles, and the diff holds only `scenario:` comments.

**Notes:**

ADR 0017 (Staging copy, Change sets), ADR 0005 and 0006 (keys, Contact e-mail), ADR 0013 (search) give the intent; the code decides. Model names and score weights stay in the glossary and ADRs, not in requirements.
