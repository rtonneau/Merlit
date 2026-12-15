# Ticket 04: specs-interfaces-and-install

**Model:** inherit
**Effort:** high

**Acceptance Criteria:**
- [ ] `.work/specs/` holds valid living specs for agent-link, dashboard and installation
- [ ] The dashboard spec names no Svelte, HTTP, port, browser or layout detail, and can serve as the acceptance list of a native app
- [ ] The installation spec covers the MSI, the one-line installers, `doctor`, `self-update` and the source scripts as they are before tickets 06 and 07
- [ ] Existing Rust and web tests that prove a scenario carry a `scenario:` comment with its capability and exact name
- [ ] The commit log lists the scenarios of all 16 capabilities that no test proves
- [ ] No product code changes and no new tests

**Files to Touch:**
- `.work/specs/agent-link/spec.md`
- `.work/specs/dashboard/spec.md`
- `.work/specs/installation/spec.md`
- `crates/merlit/tests/*.rs, crates/cli/src/**, dashboard/src/**, dashboard/web/** (comments on tests only)`

**Verification Step:**

Run:
```bash
node C:/Users/rtonneau/.claude/plugins/cache/grill-plan-ship/grill-plan-ship/4.3.0/skills/gps/scripts/spec.js validate && node C:/Users/rtonneau/.claude/plugins/cache/grill-plan-ship/grill-plan-ship/4.3.0/skills/gps/scripts/spec.js && cargo test --workspace && cd dashboard/web && npm ci && npm run build && npm test
```

Expected:
16 valid capabilities listed with traced counts; all Rust and web tests pass.

**Notes:**

If `dashboard/web/dist` is missing, build the web front end before `cargo test`. The agent link relies on the Dashboard server today (ADR 0008): state what the user and agent can rely on, not the transport. The installation spec must not state that installing never asks for the library folder.
