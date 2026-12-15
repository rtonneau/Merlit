# Ticket 07: open-library-folder

**Status:** ✅ Done

## Local Test Result

- `cargo test --workspace --no-fail-fast`: every test binary ok, none failed (merlit-app 46 passed, among them the new
  `reopen` tests and the new Maintenance and reopen question tests of `close`; merlit-cli `setup::tests` 5 passed with
  the new check test). A first run died at the link of `build_lite` (`LNK1104 msvcrt.lib`, not a code error: the same
  target linked and passed on the two reruns).
- `cargo clippy -p merlit-app --all-targets`: no warning in merlit-app (the warnings shown are in other crates and were there before).
- Not done here (the parent's check): the change of library in an open window with a sandbox User config; the macOS code
  is not compiled here (it uses the same rfd/tao/muda calls as `close::ask`, `help::about` and `menu.rs`).

## Review Notes

- Base: 77140a5ac6b1d07e935c590a4eb7ec1f58901636; tree clean but for gps's own session files. Recovery passes used: 0.

- Criterion 1 and 3 (flow, cancel): File > Open library folder… (`menu::OPEN_LIBRARY`, no shortcut) runs a chain of
  messages in `window.rs`: `reopen::pick_folder` (rfd async folder window over the window) -> `Message::Chosen` ->
  `reopen::next` (calls `setup::check`: nothing made or written) -> `check()` with `Purpose::Reopen` (page + server, one
  time limit) -> the question (`close::ask`, button "Restart", last line "Restart Merlit on the other library?") ->
  `Chosen::apply` (make the folder and write the User config) on `spawn_blocking` -> `Message::Applied(Ok)` saves the
  place and exits the loop; `start::run` then stops the server, drops the instance and starts the new process
  (`reopen::start_again`). A cancel (folder window, subfolder question, close question) goes to `busy = false` with
  nothing written. `busy` (formerly `closing`) also holds off other commands, a close and a second flow. A failure of
  the last step is shown (`reopen::tell`, again false) and the window stays open. Choosing the open library
  (`reopen::same_library`) does nothing.
- Criterion 2: `setup.rs` now has `check` / `Chosen::apply` (`adopt` and `interactive` use them, behaviour kept; the
  "inside a library" refusal moved from `make` to `inspect` so it comes before anything is made). A folder with other
  files gets the same `Merlit-data` offer as `merlit setup` (`setup::subfolder_question`, shared with the setup window),
  and a refusal is shown with its reason, then the folder window comes back.
- Criterion 4: `reopen::fixed_library` (--data, then MERLIT_DATA, then a joined server) is computed in `start::run`
  and passed to `show` in `window::Library`; the refusal is a dialog, before any folder window.
- Criterion 5: the new process is `current_exe` with `args_os().skip(1)` (port, launchers kept; tested in
  `reopen::tests`), started after the server is awaited and the instance dropped. `instance.rs` needed no change.
- Criterion 6: `close::question` also reads `GET /api/maintenance` (only when `own_server`) in its own thread under the
  same time limit; "A Maintenance command is running. It will stop." is added; idle apps still ask nothing.
- Added `crates/app/src/reopen.rs` (not in Files to Touch; lib.rs, which is, declares it) so the dialog glue and the
  refusals are not in `window.rs`. README: the app paragraph describes Open library folder.

- Parent acceptance, correction pass 1 of 1 (inline): the place and the zoom of the window are kept per library, so a change of library lost the zoom; both now go to the new library's state. Checked in the real window (Windows, throwaway libraries, sandbox User config): refusal with --data; cancel of the folder window; cancel of the question with unsaved input (nothing made or written, input kept); accept (library made, User config written, new process on the same port, same place and 110 % zoom). The Windows folder window accepts existing folders only, so the README no longer speaks of a missing one. The maintenance warning at close is proved by unit tests, not live. cargo test --workspace: 1267 passed, 0 failed (one earlier run stopped on LNK1104 msvcrt.lib, gone with -j 4). No separate reviewer: diff read in full.

## Blockers / Challenges

- Outside the ticket, not fixed: the window place and zoom are saved per Data root (`state_path(root, "window.json")`),
  so the first window on a new library opens with the default size and zoom 1.0, not the last zoom (the spec says the
  zoom is remembered per machine).
- Open library folder is not tested in the real window by me (parent's step). Dialogs are all rfd async dialogs
  created on the event-loop thread, as `close::ask` does.

## Commits

- 35014ac feat(app): open another library folder from the menu (ticket 07)

## Time Spent

22m (ticket-start.js to ticket-complete.js)
