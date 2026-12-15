# Ticket 01: specs-data-and-conversion

**Model:** inherit
**Effort:** inherit

**Acceptance Criteria:**
- [ ] `.work/specs/` holds valid living specs for data-root, paper-conversion, ingest-runs and generated-files, about 4 to 8 requirements each
- [ ] Every requirement is checked against the code; any disagreement with the docs is listed in the commit log
- [ ] Existing tests that prove a scenario carry a `scenario:` comment with its capability and exact name
- [ ] No product code changes and no new tests

**Files to Touch:**
- `.work/specs/data-root/spec.md`
- `.work/specs/paper-conversion/spec.md`
- `.work/specs/ingest-runs/spec.md`
- `.work/specs/generated-files/spec.md`
- `crates/merlit/tests/*.rs, crates/cli/src/**, crates/core/src/** (comments on tests only)`

**Verification Step:**

Run:
```bash
node C:/Users/rtonneau/.claude/plugins/cache/grill-plan-ship/grill-plan-ship/4.3.0/skills/gps/scripts/spec.js validate && node C:/Users/rtonneau/.claude/plugins/cache/grill-plan-ship/grill-plan-ship/4.3.0/skills/gps/scripts/spec.js && cargo test --workspace --no-run && git diff main -- crates dashboard
```

Expected:
The specs are valid (4 capabilities), each new capability is listed with the traced count that its added comments should give (a lower count means a misspelled name), every test target compiles, and the diff holds only `scenario:` comments.

**Notes:**

Write them with `spec.js baseline --from .scratch/spec-baseline.md`; it commits the spec files itself. Use glossary terms. Sources: `dataroot.rs`, `data.rs`, `lock.rs`, `settings.rs`, `ocr/`, `dedup.rs`, `ingest.rs`, `build/`. Leave out `data migrate` beyond one requirement: it is a one-time move. Keep requirement wording free of "the installer never asks", which ticket 06 and 07 change.
