# Ticket 04: shortcuts-zoom-full-screen

**Status:** ✅ Done

## Local Test Result

Ran `cargo test -p merlit-app && cargo clippy -p merlit-app --all-targets && cd dashboard/web && npm test && npm run typecheck && npm run lint` (output kept in `.scratch/tests/2026-12-15__app-menu-bar/evidence/ticket04-verify.txt`), exit 0:

- `cargo test -p merlit-app`: 37 passed, 0 failed. New: `menu::tests` (no shortcut or key twice, each shortcut is a command with an accelerator that parses, the design's keys; the table given to the page and `page_command` accepting only a command with a shortcut, from the Dashboard only), `menu::keys::tests` (Windows virtual keys: US, French and Belgian digit row with and without Shift, numeric pad, plus with and without Shift, AltGr, Shift+F5, copy and undo untouched), `geometry::tests` (a `window.json` without a zoom loads, a saved zoom comes back, a damaged zoom is dropped, the zoom levels, a close in full screen keeps the earlier place and maximised flag).
- `cargo clippy -p merlit-app --all-targets`: no warning in `merlit-app` (the output shows warnings of `merlit-core`, `merlit-cli` and `merlit-dashboard`, not touched here).
- `npm test`: 127 passed (10 files); `appWindow.test.ts` has one command per key press, none for a held key, an unknown key, AltGr, Ctrl+Insert (Num Lock off) or copy/cut/paste/select all/undo, none on macOS (`forward: false`) or in a browser.
- `npm run typecheck`: 0 errors, 0 warnings. `npm run lint`: no output (clean).

Not done: the manual check in the open window (the parent does it). The macOS code cannot be compiled here.

## Review Notes

- Base: e46179a4843c41f684a15dcd5b912e9cf6b15b5b; tree clean but for gps's own session files. Recovery passes used: 0.

Recovery passes used: 0 (no review round yet). Checked against the criteria:

1. Menu shows the shortcuts: `SHORTCUTS` in `menu.rs` is the one table (Ctrl+O, Ctrl+comma, Ctrl+F, Ctrl+1 to 7, F5, F11, Ctrl with plus, minus, 0; `CmdOrCtrl`, so Cmd on macOS); `fill` attaches each as a muda accelerator (physical for the letters, digits, comma and F keys; logical `KeyAccelerator` for plus and minus, since they move with the layout). On macOS Settings shows its shortcut in the Merlit menu only, not twice.
2. Once, in the page or not: on Windows the window handles the keys it gets itself with `with_msg_hook` (`menu::msg_hook`, matching on virtual keys, a held key sends nothing) and the page, which gets the table at load through `with_initialization_script`, sends the others as `{command}` (`forwardShortcuts`, a held key sends nothing but is kept from the page); the window takes `{command}` only for a command that has a shortcut and from the Dashboard. The two paths see different keys (WebView2 is another process), so one stroke runs once. `with_browser_accelerator_keys(false)` stops F5, Ctrl+F and zoom of the browser. On macOS the menu takes all keys and `forward` is false.
3. View menu has Zoom in, Zoom out, Reset zoom and Full screen. Zoom goes by browser levels (50 % to 300 %), is applied with `webview.zoom`, saved as the optional `zoom` of `window.json` at close, and applied at the next start; an old file without it loads.
4. Close in full screen: new `geometry::Kept::see` (the old code updated the maximised flag while in full screen); it keeps the place and the flag from before the full screen. Unit test.
5. Edit keys: the page's handler touches only the table's keys (tested: Ctrl+C, X, V, A, Z, Y and Ctrl+Insert are left alone), the Windows hook does the same, and WebView2's own editing keys are not among those `AreBrowserAcceleratorKeysEnabled(false)` turns off.

Design choice against the ticket's note: the window side does its own matching on virtual keys instead of `TranslateAcceleratorW` with muda's table, since that table wants the exact Shift state (Ctrl+Shift+= on a US keyboard, Ctrl+Shift+digit on a French one), runs again for a held key and has no numeric pad. The muda accelerators only show the shortcut in the menu.

Known limits (left, with the reason): on a French keyboard the key of the 6 types the minus: in the page Ctrl with it zooms out (the typed key is read first), in the window path (title bar clicked) it is the Semantic view, and the pad's minus zooms out in both (`shortcut:` comment in `menu.rs`). On macOS plus is Cmd+Shift+= (menu key equivalent `+`). The Windows menu bar stays visible in full screen. The zoom is saved at close only, so a crash loses it; it is not saved when the window has no place to save (no screen information). Nothing here could be tried on a French or Belgian keyboard or in the open window.

- Parent acceptance, correction pass 1 of 1 (inline): `appWindow.ts` and its test held an é as one Latin-1 byte, so `npm run build` failed while the tests passed; both are UTF-8 now and the build passes. Checked in the real window (Windows, page rebuilt): Ctrl+2, AZERTY Ctrl+1 and Ctrl+3, Ctrl+F and Ctrl+comma each send one command, AltGr+2 none; pad plus twice gives 125 %, kept after a restart; F5 reloads from the page and from the window; a close in full screen comes back at the earlier place. The page keys were sent through the DevTools protocol, not a real keyboard. Not tried live: Ctrl+C, V, X, A, Z in a text field (WebView2 documents that they stay on without the browser keys); macOS. No separate reviewer: diff read in full.

## Blockers / Challenges

None

## Commits

- 8b6b777 feat(app): add shortcuts, zoom and full screen (ticket 04)

## Time Spent

14m (ticket-start.js to ticket-complete.js)
