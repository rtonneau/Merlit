# Ticket 05: merlit-setup-command

**Status:** ✅ Done

## Local Test Result

`cargo test -p merlit --test setup --locked`: 15 passed, 0 failed (one test per scenario, each with its `scenario:` comment, plus typed end of input, newer marker format, existing `Merlit-data` subfolder, `MERLIT_DATA` warning).

`cargo test --workspace --locked`: NOT completed. The C: drive was full (0 bytes free at the start). I deleted `target/debug/incremental` (5.7 GB of regenerable build cache, gitignored) and re-ran with `CARGO_INCREMENTAL=0`; the build then filled the drive again (LNK1180 / LNK1201 insufficient disk space while linking `merlit-dashboard` tests and `merlit`; output in `.scratch/tests/2026-12-15__first-living-specs-baseline/evidence/05-workspace.txt`). No test failed; none of the other test binaries ran to the end. Needs free disk space, then the command run again.

The folder window itself (`rfd`) was not opened: it is checked by hand on a desktop (`merlit setup`, then cancel, pick a folder, a folder with files). The macOS build was not compiled here (no macOS target installed); the `rfd` dependency is limited to `cfg(any(windows, target_os = "macos"))` with no default features, `cargo tree` shows nothing pulled for Linux, and other systems use the typed prompt.

## Review Notes

- Base: 8fa0653c67664b935c2a2d81fb1f316a8eecef15. Pre-existing changes: gps session files only (owned by the parent). Recovery passes used: 1 (the pass below).

Checked each Acceptance Criterion against `crates/merlit/tests/setup.rs`: the 11 scenarios have a test each; typed prompt replaces the window (every interactive test uses the hidden `--typed`; the real choice is `setup::system_ask`, which uses the window only when `window::available()`: on Windows the process window station must be visible (WSF_VISIBLE), on macOS no SSH session, elsewhere never); newer marker format refused (given: error; asked: reason shown, asked again); an existing `Merlit-data` subfolder goes through the same `adopt` rules (Data root used as is, empty made a Data root, other files refused and the folder asked again; it is not offered a second `Merlit-data` inside); `MERLIT_DATA` warning printed at the start. Tests set their own `MERLIT_CONFIG_DIR` and `MERLIT_STATE_DIR`, and use a path with spaces and accents. Decisions: an empty `--data ""` counts as not given; an Enter alone keeps the folder shown (typed mode); surrounding double quotes in a typed path are stripped. `data::marker_format` became `pub(crate)`; `data init` and `settings set-data` are unchanged. Also edited `CHANGELOG.md` (repo convention) and `AGENTS.md`.

### Review 1 and the correction pass (parent)

Reviewer scope: base to working tree, untracked files included. Findings and dispositions, all fixed inline in one pass:
- P1 window mode told the user nothing without a console: `Ask::tell` and `Ask::failed`, shown as message boxes by the window; unit test with a fake `Ask`.
- P2 a library `data::init` could not finish was taken for one the next time: its marker is removed and the user told; unit test.
- P2 Enter on a saved folder that is missing made a new empty library: Enter keeps only a library that is there, and setup says the saved one was not found; test.
- P3 relative or `~` paths: `~` is expanded, a relative path is asked for again; test.
- P3 a library inside another library: refused; test.
- P3 `--data` with an unreadable User config made the folder first: the config is read first; test.
- P3 unreadable typed input counted as a cancel: now an error; test.
- P3 scope: the empty `--data` filter is removed (clap refuses an empty value, so the earlier note here that it "counts as not given" was wrong) and `Typed` is private.
Open for tickets 06 and 07: no trailing backslash in the folder the MSI passes; plain `merlit setup` opens a window, so silent callers must pass `--data` or skip it.

Verification after the pass: `cargo test --workspace --locked` 1192 passed, 0 failed (`evidence/05-workspace-after-fixes.txt`); before it 1185 passed (`evidence/05-workspace-rerun.txt`). The disk blocker is resolved: the user asked for `cargo clean` and a 6 GB limit with `cargo sweep`.

### Review 2 and acceptance (parent)

Fresh re-review: every earlier finding confirmed fixed; one P3 (a records.sqlite cut by a full disk counts as whole) accepted as a known limit and marked with a `shortcut:` comment, since `merlit build db` remakes that file. Only that comment changed afterwards. Accepted: criteria met, 1192 tests pass. By hand, with ticket 07: the folder window. Not compiled: macOS (the nightly Full workflow does it).

## Blockers / Challenges

The C: drive is full on this machine, which stopped the workspace test run (see Local Test Result). `windows-sys` has `WSF_VISIBLE` behind a feature the crate does not use, so setup.rs defines the constant (1) itself instead of adding the feature.

## Commits

- 603d564 feat: merlit setup chooses the library folder (ticket 05)

## Time Spent

23m (ticket-start.js to ticket-complete.js)
