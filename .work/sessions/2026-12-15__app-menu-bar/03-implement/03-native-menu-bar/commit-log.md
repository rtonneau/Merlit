# Ticket 03: native-menu-bar

**Status:** ✅ Done

## Local Test Result

Ran the Verification Step as one chain; exit 0. Full output: `.scratch/tests/2026-12-15__app-menu-bar/evidence/03-verify.log`.

```bash
cargo build -p merlit && cargo test -p merlit-app && cargo clippy -p merlit-app --all-targets && cd dashboard/web && npm test && npm run typecheck && npm run lint
```

- `cargo test -p merlit-app`: 30 passed, among them the four new `menu::tests` (each id once in the table and in the menus once; the page's `PAGE_COMMANDS` equals the ids the table gives to the page; theme ids; only the Dashboard page's `{state}` message counts).
- `cargo clippy -p merlit-app --all-targets`: no warning in `merlit-app` (the warnings that show are in `merlit-cli`, `merlit-core` and `merlit-dashboard`, files this ticket did not touch).
- `npm test`: 121 passed (new `menuCommands.test.ts`, two new tests in `appWindow.test.ts`); `npm run typecheck`: 0 errors, 0 warnings; `npm run lint`: clean.
- Not done, by the brief: the manual check of each item in the open window (`cargo run -- app --data <copy of tests/fixture>`); the macOS code cannot be compiled here.

## Review Notes

- Base: b876b2fdb2f46ff37965ac81eb52197bc10ff09d; tree clean but for gps's own session files. Recovery passes used: 0.

Against the Acceptance Criteria (no review round yet, so no finding to list):

1. Menus: `crates/app/src/menu.rs` has File (Add papers, Show library in Explorer/Finder, Settings, Exit), Edit (system Undo, Redo, Cut, Copy, Paste, Select all, then Find in library), View (seven views, Theme submenu, Reload) and Tools (the eight items); on macOS a Merlit menu with Settings and Quit comes first (ids shared with the File items, Cmd+Q as before; muda 0.21.2 sends the item's id, so a repeated id is fine). The macOS-only `menu` module of `window.rs` is gone; `muda` is now a `cfg(any(windows, target_os = "macos"))` dependency with its comment corrected. Zoom, Full screen, Help and shortcuts are not here (other tickets).
2. Page commands: `dashboard/web/src/menuCommands.ts` runs each page id through the page's own code (nav button `go`, `makeFromIssues`, Fetch all, the Maintenance Run, the Library search box); `menuCommands.test.ts` runs every id of `PAGE_COMMANDS` and checks what it called.
3. Maintenance items open the Maintenance view and call its `run`, which asks first for vectors and templates (the view's own question); it refuses with a message when another command runs.
4. Unsaved input: a command that leaves a view or reloads asks "What you typed will be lost: ..." in a small dialog of the page (not `window.confirm`: wry 0.58 has no JS confirm panel on macOS); cancelling runs nothing. Tested for the leaving ids and not asked for Theme and the link.
5. Theme and link: `saveTheme` reads `/api/settings` and PUTs it all back with the theme changed (a test checks the other settings and `last_viewer`, `crossref_mailto` are kept); the page sends `{state:{theme,paused}}` (`appWindow.ts` `sendState`, `theme.ts` `watchTheme`), `menu.rs` `page_state` accepts it only from the Dashboard's address, and `Bar` checks the Theme item and sets the link item to Pause/Resume. The Theme items' own toggle is put back by `Bar::sync` after every click.
6. Exit and Quit send `Message::Quit`, the close button's way (the question of running work and unsaved input is kept).

Also: `Message::Command` is dropped while a close is being asked; Show library calls `explorer` with `/` turned into `\\` (Explorer opens Documents for a forward-slash path) or `open`; on Windows the menu bar takes client height, so `install` gives the window back the inner size it had (unless maximised or full screen), or the saved size would shrink by one menu bar at each start. `screen.test.ts` got `focusSearch` in its fake Library controls. Files in the ticket list that I did not need to change: `close.rs` (its `page_answer` already ignores a `{state}` message) and `screen/screen.ts` only for the controls' types.

- Parent acceptance, correction pass 1 of 1 (inline): a failed menu command is now shown in the page, not only in the console; the unsaved-input question is a modal `dialog` with the keyboard in it. Checked in the real window (Windows, a copy of the fixture, port 7899): the menus and labels, all views, Theme with its mark, Find, Check, Templates (asks), Make tasks, Scan, Pause and Resume, Cancel and Discard of unsaved input, Reload, Exit; the window size is the same after two starts. Not tried: Fetch author details (it calls the network), Show library, macOS (compiled by CI only). Web tests 121, app tests 30, typecheck and lint pass. No separate reviewer: diff read in full. Found for ticket 5: the Maintenance tab crowds the header at 1280 px.

## Blockers / Challenges

- The menu bar's `window.confirm` is not an option on macOS (wry has no JS confirm panel there), which is why the unsaved-input question is a dialog of the page.
- Gaps for the parent's manual check: Tools > Scan for new PDFs on an already scanned panel scans a second time (marked `shortcut:` in `menuCommands.ts`; the panel's Scan button has no control to call); a menu command that throws (a failed theme save, a failed link pause) is logged with `console.error` and not shown; the Windows inner-size restore after `init_for_hwnd` and the macOS menu code are unverified on a running window.

## Commits

- 0ef8f28 feat(app): add the native menu bar (ticket 03)

## Time Spent

16m (ticket-start.js to ticket-complete.js)
