# Ticket 03: native-menu-bar

**Effort:** high

**Acceptance Criteria:**
- [ ] On Windows and macOS the App window has File (Add papers, Show library in Explorer/Finder, Settings, Exit), Edit (Undo, Redo, Cut, Copy, Paste, Select all, Find in library), View (the seven views other than Settings, Theme, Reload) and Tools (Scan for new PDFs, Make tasks from decided issues, Fetch author details, Check the base, Rebuild generated files, Update semantic vectors, Update library templates, Pause/Resume agent link). macOS also has the Merlit menu with Settings and Quit.
- [ ] A page command does what its control in the page does, with the same question where that control asks one (`desktop-app/Menu command acts on the Dashboard`).
- [ ] The four Maintenance items open the Maintenance view and start their command there; vectors and templates ask first.
- [ ] A menu command that leaves or reloads a view with unsaved input asks first, and cancelling keeps both (`desktop-app/Unsaved input is kept from a menu command`).
- [ ] The Theme item in force is checked, the theme chosen is saved with the other settings kept, and the agent link item reads Pause or Resume as the link is.
- [ ] Exit and Quit take the way of the close button.

**Files to Touch:**
- `crates/app/Cargo.toml`
- `Cargo.lock`
- `crates/app/src/menu.rs`
- `crates/app/src/window.rs`
- `crates/app/src/close.rs`
- `crates/app/src/lib.rs`
- `dashboard/web/src/appWindow.ts`
- `dashboard/web/src/menuCommands.ts`
- `dashboard/web/src/App.svelte`
- `dashboard/web/src/screen/screen.ts`
- `dashboard/web/src/library/Library.svelte`
- `dashboard/web/src/tasks/Tasks.svelte`
- `dashboard/web/src/authors/Authors.svelte`
- `dashboard/web/src/settings/Settings.svelte`
- `dashboard/web/src/maintenance/Maintenance.svelte`
- `dashboard/web/src/maintenance/maintenance.ts`
- `dashboard/web/test/appWindow.test.ts`
- `dashboard/web/test/menuCommands.test.ts`

**Verification Step:**

Run:
```bash
cargo build -p merlit && cargo test -p merlit-app && cargo clippy -p merlit-app --all-targets && cd dashboard/web && npm test && npm run typecheck && npm run lint
```

Expected:
the build and all tests pass with no warning; `menuCommands.test.ts` runs every page command and the unsaved-input question, a test in `menu.rs` checks that each id is in the table once, with one handler, and that the page knows every page id; then each menu item works in `cargo run -- app --data <a copy of tests/fixture>`

**Notes:**

`muda` is a macOS-only dependency in `crates/app/Cargo.toml`: move it under `cfg(any(windows, target_os = "macos"))` and correct its comment. Move the macOS `menu` module of `window.rs` to `menu.rs`. Keep one table there: command id, label, and whether the page or the window handles it. Channel: the app calls `window.merlitCommand?.(id)` with `evaluate_script`, as `merlitUnsaved` does; the page sends `{state}` (theme, link paused) through the IPC, and only messages from the Dashboard's own address count (`links::is_dashboard`). muda's Edit items send the key strokes to the focused control. Find in library opens the Library and puts the cursor in its search field. Show library needs a way to open the Data root in the file manager: the app crate knows the root, so the window handles it. No shortcuts yet except those macOS has today (they come in ticket 4).
