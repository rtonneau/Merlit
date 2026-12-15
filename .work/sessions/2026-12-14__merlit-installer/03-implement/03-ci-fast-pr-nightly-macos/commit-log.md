# Ticket 03: ci-fast-pr-nightly-macos

**Status:** ✅ Done

## Local Test Result

Verification (adapted, as the brief allows): WIP commits pushed to `feat/installer-cargo-dist` with a temporary
`push: branches: [feat/installer-cargo-dist]` trigger on full.yml (and, in the last cycle, on ci.yml), then
`gh run list --branch feat/installer-cargo-dist` and waiting on each run until it completed.

Final, green (commit fe5e833):
- Full: https://github.com/rtonneau/Merlit/actions/runs/49309568155 (success). test (windows-latest) success:
  35 test binaries ok, 0 failed, 1165 tests passed, vitest 105 passed. test (macos-latest) success: 35 ok,
  0 failed, 1164 tests passed (the Windows-only Credential Manager test is not built on macOS), vitest 105 passed.
- CI: https://github.com/rtonneau/Merlit/actions/runs/49309568405 (success): test (windows-latest), 35 ok, 0 failed.
- `ingest::tests::duplicate_moves_out` passes on both runners (with TMP/TEMP on the checkout's drive, see Review Notes).

Earlier runs (failures fixed in the next WIP commit):
- https://github.com/rtonneau/Merlit/actions/runs/49300679966 (6ef5df0): both jobs failed `refuses_overlapping_folders_also_through_a_link` (temp dir named in an unresolved form: /var vs /private/var, RUNNER~1 vs runneradmin).
- https://github.com/rtonneau/Merlit/actions/runs/49302274904 (32736e2): Windows: stale `merlit 0.1.0` assertion (left by ticket 02's 0.5.0 bump), a connection reset in the MCP fake server; macOS: also `/bin/true` missing, `__pycache__\m.pyc` under sh, a case-sensitive glob, watcher removals.
- https://github.com/rtonneau/Merlit/actions/runs/49304381594 (b1ea0c4): Windows success; macOS (after one rerun, the first attempt was never given a runner): only `watcher_picks_up_folders_that_did_not_exist_at_startup`.

Locally (Windows): `cargo test -p merlit --test data_migrate --test mcp --test tasks`, `cargo test -p merlit-cli --lib ocr::`,
`cargo test -p merlit-dashboard --lib`: all pass. Logs: `.scratch/tests/2026-12-14__merlit-installer/evidence/run{1..4}-*.log`.

## Review Notes

Acceptance Criteria:
- ci.yml: pull_request and push to main, one windows-latest job: `npm ci && npm run build && npm test` in dashboard/web, then
  `cargo test --workspace --locked --no-fail-fast` (`--no-fail-fast` added so one run shows every failing test binary);
  npm cache (setup-node, keyed on dashboard/web/package-lock.json) and Rust cache (Swatinem/rust-cache). No branch protection change.
- full.yml: nightly cron (03:00 UTC), workflow_dispatch, push of `v*` tags; same steps on windows-latest and macos-latest
  (fail-fast off).
- No model download, no keychain: both files set `MERLIT_SEMANTIC_FAKE=1` (the fake embedder and reranker, crates/cli/src/semantic.rs;
  merlit-semantic's `fake` feature) and `MERLIT_TEST_KEYRING` (a JSON file instead of the OS keyring for a debug `merlit`,
  crates/cli/src/apikeys.rs), each named with its file in a comment. The model tests stay #[ignore]d. Note: the unit test
  `os_keyring_reads_the_python_layout_and_writes_its_own` is `cfg(windows)` and uses the Windows Credential Manager of the
  runner under throw-away names (unchanged; it never builds on macOS).
- Rust test step sets TMP/TEMP to `runner.temp` (D:\a\_temp on Windows): the tests' Data roots are in the temp dir and the
  state dir is in the checkout (.cargo/config.toml), and `ingest duplicate` moves a folder between them by rename, which
  cannot cross drives (C: temp vs D: checkout on the Windows runner).
- macOS fixes (Windows behaviour unchanged):
  - dashboard/src/search.rs: the watcher's `rel` tries a path against the resolved root before resolving the path (a removed
    path cannot be resolved; FSEvents reports /private/var/... for a root under /var/...), and a late `papers/` or `notes/`
    is recognised through `rel` instead of `parent == root`. Real macOS bug for a Data root reached through a symlink;
    on Windows the first `strip_prefix` matches as before.
  - Tests only: dashboard lib.rs and link.rs use `/usr/bin/true` (macOS has no /bin/true); tasks.rs pycache done command uses
    `/` off Windows; ocr test uses `*.*` off Windows (the glob is case-sensitive there, as Python's); data_migrate Fixture
    starts from `check::resolved_root` of the temp dir; the MCP fake server closes gracefully (shutdown write, drain input) to
    avoid a Windows connection reset.
  - Not a macOS fix: dashboard/src/tasks.rs test asserted `merlit 0.1.0 (build `, stale since ticket 02's 0.5.0; now uses
    `CARGO_PKG_VERSION`.
- dataroot.rs and spawn.rs, named in the ticket, needed no change: config/state defaults fall back to `$HOME/.config/merlit`
  and `$HOME/.local/state/merlit` off Windows, spawn has a non-Windows branch, and every test passes on macOS.
- Temporary `push: branches: [feat/installer-cargo-dist]` triggers removed from full.yml and ci.yml in the working tree
  (uncommitted); the pushed WIP commits still carry them.
- WIP commits pushed to origin/feat/installer-cargo-dist (to squash into the ticket commit): 6ef5df0, 32736e2, b1ea0c4, fe5e833.
- CHANGELOG.md not touched (left to the session's changelog fragment).

## Blockers / Challenges

- Cargo stops at the first failing test binary; `--no-fail-fast` was added after run 1 to see all failures per cycle.
- Two macOS jobs were cancelled with "The job was not acquired by Runner of type hosted even after multiple attempts"
  (macOS arm64 capacity); rerun with `gh run rerun --failed`, not a code problem. 4 push cycles and 2 reruns in total.
- Found, not fixed (out of scope): `merlit ingest duplicate` moves a paper folder with `rename`, which fails when the Data
  root and the state dir are on different drives (e.g. a Data root on D: with %LOCALAPPDATA% on C:); the CI works around it
  with TMP/TEMP, the product would need a copy-and-delete fallback.
- Found, not changed: `data migrate` compares a target that does not exist yet in the form given, so with a symlinked or
  8.3-named path the first overlap check misses and the post-create check refuses instead (safe, other message).

## Commits

- a443e4d ci: drop the temporary branch triggers (ticket 03)

## Time Spent

1h 19m (ticket-start.js to ticket-complete.js)
