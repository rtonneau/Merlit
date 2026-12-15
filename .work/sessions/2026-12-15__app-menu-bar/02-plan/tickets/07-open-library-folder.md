# Ticket 07: open-library-folder

**Effort:** high

**Acceptance Criteria:**
- [ ] File > Open library folder shows the folder window, then the question of a close when there is one, then sets the folder in the User config and starts Merlit again on it (`desktop-app/Merlit reopens on the chosen library`).
- [ ] The folder follows the rules of `merlit setup`: an empty or missing one becomes a Data root, one with other files is refused with the reason.
- [ ] A cancel at any step changes nothing: no folder made, no setting written, the window as it was (`desktop-app/Cancel keeps the library`).
- [ ] With `--data`, with `MERLIT_DATA`, or in a window that joined a running Dashboard, the command says why it cannot and writes nothing (`desktop-app/Fixed library cannot be changed`).
- [ ] The new process keeps the other options of the first one (port, launchers) and finds the port and the instance free.
- [ ] A close during a Maintenance command of the window's own server says that the command will stop (`desktop-app/Running maintenance is announced`); without one, an idle app still closes at once (`desktop-app/Idle app closes at once`), and the messages about a run and unsaved input are unchanged (`desktop-app/Running work is announced`, `desktop-app/Unsaved input is asked about`).

**Files to Touch:**
- `crates/app/src/start.rs`
- `crates/app/src/window.rs`
- `crates/app/src/menu.rs`
- `crates/app/src/close.rs`
- `crates/app/src/instance.rs`
- `crates/app/src/lib.rs`
- `crates/cli/src/setup.rs`
- `README.md`

**Verification Step:**

Run:
```bash
cargo test --workspace
```

Expected:
every test passes, among them one on the arguments the restart passes (port and launchers kept) and one per refusal; then, in a window started with a sandbox User config, the change of library reopens Merlit on the second folder

**Notes:**

Split `setup::run` if needed, so that the choice is checked first and written only after the close question. Start the new process after the server has ended and the instance is dropped (the end of `start::run`), with `current_exe` and the original arguments; `--data` cannot be among them, since the command is refused then. Maintenance of a joined server goes on after the close, so nothing is said about it. Never write the real User config in a test: `.cargo/config.toml` points `MERLIT_CONFIG_DIR` at `.scratch/dev-env/`.
