# Ticket 04: shortcuts-zoom-full-screen

**Effort:** high

**Acceptance Criteria:**
- [ ] The menu shows the shortcuts of the design: Ctrl+O, Ctrl+comma, Ctrl+F, Ctrl+1 to Ctrl+7, F5, F11, Ctrl with plus, minus and 0 (Cmd on macOS).
- [ ] Every shortcut runs its command once, with and without the keyboard focus in the page (`desktop-app/Shortcut runs once`).
- [ ] The View menu has Zoom in, Zoom out, Reset zoom and Full screen; the zoom is saved in the state folder and applied at the next start (`desktop-app/Zoom is remembered`).
- [ ] After a close in full screen, the next start has the place the window had before it.
- [ ] Copy, cut, paste, select all and undo still work by keyboard in a text field.

**Files to Touch:**
- `crates/app/src/menu.rs`
- `crates/app/src/window.rs`
- `crates/app/src/geometry.rs`
- `dashboard/web/src/appWindow.ts`
- `dashboard/web/src/App.svelte`
- `dashboard/web/test/appWindow.test.ts`

**Verification Step:**

Run:
```bash
cargo test -p merlit-app && cargo clippy -p merlit-app --all-targets && cd dashboard/web && npm test && npm run typecheck && npm run lint
```

Expected:
all tests pass with no warning: `appWindow.test.ts` sends one command per key press (a held key and an unknown key send none, macOS sends none), `menu.rs` has no shortcut twice, `geometry.rs` loads a `window.json` without a zoom; then each shortcut works once in the App window, with the focus in the page and after a click on the title bar

**Notes:**

WebView2 runs in other processes, so `TranslateAcceleratorW` (tao's `with_msg_hook`) sees a key only while the window itself has the focus. The page forwards the others on Windows as `{command}` through the IPC; on macOS the menu gets them all and the page forwards none. Set wry's `with_browser_accelerator_keys(false)` so that F5, Ctrl+F and zoom do not also run the browser's own. The shortcut table is in `menu.rs`; give it to the page at load (an initialization script) so there is no second copy. The zoom joins `window.json` as an optional field.
