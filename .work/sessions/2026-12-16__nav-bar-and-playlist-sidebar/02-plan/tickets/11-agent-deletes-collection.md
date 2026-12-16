# Ticket 11: agent-deletes-collection

**Model:** heavy
**Effort:** high

**Acceptance Criteria:**
- [ ] The tool `confirm_collection_remove` of `merlit mcp` asks to delete a Collection through a new Confirm request, which shows every Collection that goes and says that the papers stay (`agent-link/Request shows what will run`).
- [ ] A change of `collections.toml` since the request ends it and nothing is deleted (`agent-link/Changed base ends the request`).
- [ ] The new kind follows the rules of the others, each covered by a test that includes it: `agent-link/Only the user's accept runs it, once`, `agent-link/Request that ends runs nothing`, `agent-link/One request at a time`, `agent-link/Hidden characters cannot mislead`, `agent-link/Agent learns the outcome`.
- [ ] The scenarios of the dialog still pass: `agent-link/Accept takes a deliberate click`, `agent-link/User edits the drafted Ruling`.
- [ ] A direct delete by an agent is refused and names the Confirm request.

**Files to Touch:**
- `dashboard/src/confirm.rs`
- `dashboard/src/collections.rs`
- `dashboard/src/link.rs`
- `dashboard/src/dto.rs`
- `dashboard/web/src/generated/api.d.ts`
- `dashboard/web/src/confirm/confirm.ts`
- `dashboard/web/src/shared/ConfirmDialog.svelte`
- `dashboard/web/test/confirm.test.ts`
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

Names in a Collection come from a file that other programs can edit: the dialog shows hidden characters as their codes, as for the other kinds. The changelog fragment is written by `/gps finish`.
