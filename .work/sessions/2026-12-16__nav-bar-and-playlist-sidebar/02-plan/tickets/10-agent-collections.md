# Ticket 10: agent-collections

**Model:** heavy
**Effort:** high

**Acceptance Criteria:**
- [ ] `merlit mcp` has tools to list the Collections with their papers (`agent-link/Collections are listed with their papers`) and to open one; the screen read names the open entry, and an unknown Collection is refused with nothing moved (`agent-link/Agent opens a collection`).
- [ ] Tools create and rename a Collection and add or remove papers at once, listed in the activity and announced in every open tab, which loads the Collections again (`agent-link/Agent edits a collection`, `agent-link/Edit is checked, listed and announced`).
- [ ] Moving a Collection and changing saved filters stay closed to the agent, with the reason.
- [ ] Each tool says how it acts, and a name with hidden characters is refused.
- [ ] The agent's filter and search commands act in the open entry, only narrow it, and never change saved filters; while the user edits a Smart collection's filters they are refused with the reason; their answer and the screen read name it; opening All papers leaves it.
- [ ] The other scenarios of small edits still pass: `agent-link/Rename is not a small edit`, `agent-link/PDF opens only in a viewer the user set`.

**Files to Touch:**
- `dashboard/src/link.rs`
- `dashboard/src/dto.rs`
- `dashboard/src/collections.rs`
- `dashboard/web/src/generated/api.d.ts`
- `dashboard/web/src/screen/screen.ts`
- `dashboard/web/src/App.svelte`
- `dashboard/web/src/collections/collections.ts`
- `dashboard/web/src/library/Library.svelte`
- `dashboard/web/test/screen.test.ts`
- `crates/cli/src/mcp/tools.rs`
- `crates/cli/src/mcp/render.rs`
- `crates/merlit/tests/mcp.rs`
- `dashboard/README.md`

**Verification Step:**

Run:
```bash
cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build && cd ../.. && cargo test --workspace
```

Expected:
All tests pass, no type or lint error.

**Notes:**

An agent may create a Smart collection (create takes filters), but not change its filters later. The rename route also moves and sets filters: refuse those fields to an agent from the body, as the tag and author routes do for a rename.
