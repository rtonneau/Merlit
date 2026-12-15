# Ticket 02: specs-records-and-checks

**Model:** inherit
**Effort:** inherit

**Acceptance Criteria:**
- [ ] `.work/specs/` holds valid living specs for base-check, records, figure-digitisation and draft-review, about 4 to 8 requirements each
- [ ] Every requirement is checked against the code; any disagreement with the docs is listed in the commit log
- [ ] Existing tests that prove a scenario carry a `scenario:` comment with its capability and exact name
- [ ] No product code changes and no new tests

**Files to Touch:**
- `.work/specs/base-check/spec.md`
- `.work/specs/records/spec.md`
- `.work/specs/figure-digitisation/spec.md`
- `.work/specs/draft-review/spec.md`
- `crates/merlit/tests/*.rs, crates/cli/src/**, crates/core/src/** (comments on tests only)`

**Verification Step:**

Run:
```bash
node C:/Users/rtonneau/.claude/plugins/cache/grill-plan-ship/grill-plan-ship/4.3.0/skills/gps/scripts/spec.js validate && node C:/Users/rtonneau/.claude/plugins/cache/grill-plan-ship/grill-plan-ship/4.3.0/skills/gps/scripts/spec.js && cargo test --workspace --no-run && git diff main -- crates dashboard
```

Expected:
The specs are valid (8 capabilities), each new capability is listed with the traced count that its added comments should give (a lower count means a misspelled name), every test target compiles, and the diff holds only `scenario:` comments.

**Notes:**

Sources: `crates/core/src/check/`, `records.rs`, `figures.rs`, `digitise.rs`, `citations.rs`, `crates/cli/src/review.rs`, `figures.rs`. Do not repeat a rule in two specs: `records` owns the schema, `base-check` says the check reports its violations.
