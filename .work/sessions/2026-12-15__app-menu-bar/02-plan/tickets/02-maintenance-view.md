# Ticket 02: maintenance-view

**Effort:** medium

**Acceptance Criteria:**
- [ ] The header has a Maintenance tab; the view shows the four commands, each with what it does, a Run button, its progress and its last result with the time.
- [ ] The check's errors and warnings are listed, and an error that names a paper opens that paper in the Library (`dashboard/Check lists its problems`).
- [ ] Vectors and templates ask first, in the page, saying how long it may take and that a model may be downloaded, or that edits to the template files are overwritten; cancelling sends no request (`dashboard/Vectors and templates ask first`).
- [ ] Leaving the view and coming back shows the running command or its result (`dashboard/Run goes on while the user works elsewhere`).
- [ ] The agent's `view` command accepts Maintenance, in the page and in the MCP tool's list of views.

**Files to Touch:**
- `dashboard/web/src/maintenance/Maintenance.svelte`
- `dashboard/web/src/maintenance/maintenance.ts`
- `dashboard/web/src/maintenance/index.ts`
- `dashboard/web/src/App.svelte`
- `dashboard/web/src/screen/screen.ts`
- `dashboard/web/test/maintenance.test.ts`
- `dashboard/web/test/screen.test.ts`
- `crates/cli/src/mcp/tools.rs`
- `dashboard/README.md`

**Verification Step:**

Run:
```bash
cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build && cd ../.. && cargo test -p merlit --test mcp
```

Expected:
all tests pass, no type or lint error, the build writes `dist/`, and the MCP tests pass

**Notes:**

Logic (poll while something runs, confirm before start, grouping of the check's errors) goes in `maintenance.ts` so that vitest covers it, as `semantic/semantic.ts` does. Look at `Tags.svelte` for how a view asks before a removal. `VIEWS` in `screen.ts` and the enum in `mcp/tools.rs` are two copies of the same list.
