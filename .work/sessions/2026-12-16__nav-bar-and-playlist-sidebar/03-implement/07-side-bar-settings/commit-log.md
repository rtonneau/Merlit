# Ticket 07: side-bar-settings

**Status:** ✅ Done

## Local Test Result

Verification Step, run from the repo root after the last code change (web front end first, then the Rust crates):

- `cd dashboard/web && npm test`: 12 files, 145 tests passed.
- `npm run typecheck`: svelte-check 540 files, 0 errors, 0 warnings.
- `npm run lint`: clean (after typing the `onsettings` handler parameter in App.svelte, which eslint had read as `any`).
- `npm run build`: built.
- `cargo test -p merlit-cli`: 121 passed, 0 failed.
- `cargo test -p merlit-dashboard`: 210 passed, 0 failed, 1 ignored.
- `GENERATE_API_TYPES=1 cargo test -p merlit-dashboard generated_api_types`: regenerated `api.d.ts` (one new `side_bar_hidden?: string[]` field), then `generated_api_types_are_current` passed.

Browser check: `.scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/07-side-bar-settings.mjs` against a sandbox Data root made from `tests/fixture/` (`sb07`), served by `target/debug/merlit.exe dashboard`, Chrome headless. Output in `evidence/07-browser.txt`: 21 checks, ALL OK, no page errors. It covers: nothing set shows all three; a switch changes the side bar only after Save, without a reload; each entry switched off and on with Save; the file gets `side_bar_hidden = ["recent", ...]` and no key when all are on; leaving with an unsaved switch asks ("Unsaved input" dialog), Cancel keeps the view and the input, Discard keeps the saved state; a theme change keeps the hidden entries after reload; an older file with only `theme = "light"` shows all three. Screenshots in `evidence/`: `07-settings-recent-off.png`, `07-all-off.png`, `07-unsaved-question.png`, `07-theme-kept.png`, `07-side-bar-all.png`.

Scenario `dashboard/Fixed entries can be hidden`: tagged test `side_bar_hides_only_the_fixed_entries_it_names` in `dashboard/src/settings.rs`; the round trip is in `crates/cli/src/settings.rs` and `dashboard/src/settings.rs` (`missing_file_is_empty_and_save_round_trips`).

Remaining gaps: the theme change in the browser check mirrors what the App window menu does (GET /api/settings, then PUT with the theme replaced) because a browser has no menu. The menu's own `themed()` call on the form is not exercised. The App window (`merlit app`) itself was not run.

## Review Notes

Base: aa8523d4437f9ff0fe340d34e22c6f852626f0f6. Pre-existing changes: only the session files under .work/ (owned by the gps scripts).

Acceptance Criteria:
1. Settings has one switch per fixed entry (`Side bar` in the Settings form), saved with the form's own Save as `side_bar_hidden` in the machine settings. The side bar follows after Save without a reload: `fill()` calls `onsettings`, which sets App's `hidden`, passed to `SideBar`. Unsaved switches do not change the side bar. Covered by the browser check and the `dashboard/Fixed entries can be hidden` test. Server validation refuses any value other than `all`, `recent`, `uncollected` (422, nothing written).
2. All three show when nothing is set (empty default, field omitted from the file when empty). The setting survives the menu's theme change: `saveTheme` sends `{...settings, theme}` from GET, which carries `side_bar_hidden`; checked in the browser run. An older file without the key shows all three (serde default; checked).

Scope: the Files to Touch list plus `crates/cli/src/settings.rs` for the field. `dashboard/README.md` is updated for the new key and the switches. `api.d.ts` was regenerated, not hand-edited.

Notes for review:
- `side_bar_hidden` holds the names of hidden entries, not three booleans, so an absent key means all shown.
- When the open Library entry is a fixed entry that gets hidden, the Library keeps showing it; only the side bar entry disappears. The spec says only "the side bar no longer shows it", so I left the Library alone.
- No review round has run on this ticket yet; this is the first implementation pass.

Parent's note to the implementer: a browser driver is available. .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/lib.mjs (playwright-core, Chrome; a sandbox Data root from tests/fixture, its own state and config folders) and the examples .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/*.mjs. Run the ticket's browser check with a script of that folder named 07-*.mjs (build the web front end, then `cargo build -p merlit`, first; stop the servers you start), and save its screenshots in .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/evidence/. Files you write use LF line endings.

Parent: whole diff read. Fixed two P3 (correction pass 1): misleading help text, and a switch turned off and on again counted as unsaved when the order of the list changed. Web checks and the browser check pass again. No independent review (risk policy). Accepted. Requested model haiku, effort medium.

Parent, correction: the ticket was completed while one browser check failed after the sort fix (it expected the click order in the file, which is sorted now: the product was right). The check was corrected and all pass (evidence/07-browser.txt).

## Blockers / Challenges

None.

## Commits

- a0c2c69 feat: Settings switches for the fixed entries of the side bar (ticket 07)

## Time Spent

7m (ticket-start.js to ticket-complete.js)
