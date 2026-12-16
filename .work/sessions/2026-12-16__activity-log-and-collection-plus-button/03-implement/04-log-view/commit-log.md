# Ticket 04: log-view

**Status:** ✅ Done

## Local Test Result

Ran `cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build`, then `cargo build -p merlit` and `cargo test --workspace` (PowerShell: Git Bash lacks the MSVC LIB path, so the test link failed there with LNK1104 msvcrt.lib; not a code fault).
- npm test: 13 files, 165 tests passed (`log.test.ts`: filter, details, search, copied text, error count, with `// scenario:` lines; `menuCommands.test.ts` has `view.log`). typecheck: 0 errors. lint: clean. build: ok.
- cargo test --workspace: every test result ok, 0 failed (the menu test of `crates/app` reads `view.log` from `PAGE_COMMANDS`).
- Browser (fixture copy in `base4`, port 7899, light theme): created collection Thesis, sent a refused one (empty name) and a failed GET. The tab showed `Log` with a red 2 before opening, `Log` with nothing after, and nothing after leaving. The view lists the three entries newest first, the refused one with its reason `a collection needs a name`; Errors only gives 2 rows, the search `refused` gives 1, Copy puts that line on the clipboard as tab-separated text, Show details is remembered after a reload. Screenshots: `.scratch/tests/2026-12-16__activity-log-and-collection-plus-button/evidence/log-view.png`, `log-tab-count.png`. Server stopped by PID.

## Review Notes

- Base: d9307fc27cdc0ce65433e835a7a4380eeb62b81a. Pre-existing changes: none outside the session record. Recovery passes used: 0.

Criteria: tab after Maintenance, View > Log (`menu.rs`, `PAGE_COMMANDS`, `viewCommand`) and the agent's `view` (`VIEWS`, `tools.rs` enum) open the view; newest first with time, action, source (You/Agent), result, reason, count; polled every 3 s while open; details hidden until Show details (kept in `localStorage`); All/Errors only, search, Copy; the red count of errors above the last seen id (`localStorage`, carried by the 10 s `refreshCounts`, cleared at once on opening, shown in both layouts since it lives in the nav bar); a read failure shows `The Log cannot be read: <reason>`. Not tested in a native window (the nav bar is the same component). The Log view registers `log` in the view registry, needed by the typed `VIEWS` lookups in `screen.ts`. No keyboard shortcut was added for View > Log (no criterion asks). Docs: `README.md`, `dashboard/README.md`. The changelog fragment is left to the parent.

- Parent: diff and screenshot inspected. Correction pass 1 of 1, inline: the first entry had id 0, which the page takes for nothing seen, so a first error was never counted (ids start at 1 now, tested); the column Reason reads Note, since it also says what a done action did. All checks re-run. No separate review: UI only, verification seen passing. Implementer: sonnet, medium.

- Parent: diff and screenshot inspected. Correction pass 1 of 1, inline: the first entry had id 0, which the page takes for nothing seen, so a first error was never counted (ids start at 1 now, tested); the column Reason reads Note, since it also says what a done action did. All checks re-run and green; cargo test failed once at linking (LNK1104 msvcrt.lib, the file is there) and passed on an unchanged retry. No separate review: UI only, verification seen passing. Implementer: sonnet, medium.

## Blockers / Challenges

None

## Commits

- fba840f feat: the Log view, with its tab, menu item and error count (ticket 04)

## Time Spent

14m (ticket-start.js to ticket-complete.js)
