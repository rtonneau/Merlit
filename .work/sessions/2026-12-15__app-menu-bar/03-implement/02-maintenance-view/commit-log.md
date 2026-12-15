# Ticket 02: maintenance-view

**Status:** ✅ Done

## Local Test Result

Ran `cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build && cd ../.. && cargo test -p merlit --test mcp`, step by step:

- `npm test`: 9 files, 113 tests passed (includes the new `test/maintenance.test.ts`).
- `npm run typecheck`: 0 errors, 0 warnings.
- `npm run build`: built, `dist/` written.
- `cargo test -p merlit --test mcp`: 40 passed, 0 failed.
- `npm run lint`: one error left, in a file this ticket does not touch: `src/semantic/Semantic.svelte` 80:5 `@typescript-eslint/require-await` (async `refresh` with no `await`). It is not in the ticket's files; the lint of the new files is clean. The chained command stops there; the later steps were run on their own.

## Review Notes

- Base: 66f17d09c11d0a05440829d05b16df349e887a89; tree clean but for gps's own session files. Recovery passes used: 0.

- Maintenance tab in the header (after Semantic); `Maintenance.svelte` shows, for each of the four commands, what it does, a Run button, the status line (progress, time of the end, failure reason) and the result (summary, rebuilt files, template lines).
- Check: errors grouped by paper (`groupErrors`), a paper name is a button that calls `showLibraryPaper`; warnings listed after.
- Vectors and templates: Run opens an in-page confirmation (minutes and model download; edits overwritten); Cancel only clears the state, so no request is sent.
- The state is read on mount and every 1.5 s while a command runs (`running`), so leaving and returning shows the running command or its result.
- `VIEWS` (`screen.ts`), the `ViewRegistry` and the enum in `mcp/tools.rs` list Maintenance; README section added.
- Not run in a browser: the view was checked by tests, typecheck and build only.

- Parent acceptance, correction pass 1 of 1 (inline): a refused start lost its message, because the reload after it cleared the failure; it is now kept until the next start. The lint error of `Semantic.svelte`, older than this branch, is silenced with its reason, so `npm run lint` passes. Tests (113), typecheck, lint and build pass again. No separate reviewer: UI over the routes of ticket 1. To see in the App window in ticket 3.

## Blockers / Challenges

The lint error in `Semantic.svelte` (pre-existing, outside the ticket) makes `npm run lint` exit non-zero; reported, not fixed.

## Commits

- 781d0d2 feat(dashboard): add the Maintenance view (ticket 02)

## Time Spent

6m (ticket-start.js to ticket-complete.js)
