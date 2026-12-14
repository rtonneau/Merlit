# Ticket 01: single-merlit-binary

**Status:** ✅ Done

## Local Test Result

Evidence in `.scratch/tests/2026-12-14__merlit-installer/evidence/`.

- `cd dashboard/web && npm run build`: exit 0 (`01-npm-build.txt`; only Vite's chunk-size warning).
- `cargo test --workspace`: exit 101 (`01-cargo-test-workspace.txt`); rerun with `--no-fail-fast` so every
  crate runs (`02-cargo-test-workspace-no-fail-fast.txt`). Every test passes except one, which was already
  failing on this machine:
  - `merlit` (new crate): 26 integration test files, 0 failures (apikeys 3, authors_fetch 43, build_bib_index 13,
    build_lite 43, check 104, cli 7 (one new), crossref 48, data 7, data_migrate 16, dedup 4, digitise 17, figures 21,
    lock 7, mcp 40, mcp_smoke 1 (runs `merlit dashboard`), migrate 6, ocr 12, openalex 7, page 8, records_db 15,
    review 12, semantic 6, tasks 132, tasks_interrupt 1).
  - `merlit-core` 250 ok; `merlit-dashboard` lib 183 ok, 1 ignored; `merlit-semantic` 51 ok.
  - `merlit-cli` lib: 107 ok, 1 failed: `ingest::tests::duplicate_moves_out`, "The system cannot move the file
    to a different disk drive." The checkout is on D: and `.cargo/config.toml` puts the state dir in
    `.scratch/dev-env/state` (D:), while the test's temp base is in `%TEMP%` (C:), so the `rename` crosses drives.
    No file it uses changed here (`crates/cli/src/` only lost `main.rs`). With `MERLIT_STATE_DIR` and
    `MERLIT_CONFIG_DIR` pointed at `%TEMP%` it passes (`03-duplicate-moves-out-same-drive.txt`).
- `cargo run -p merlit -- dashboard --help`: exit 0 (`04-dashboard-help.txt`). It prints `--data`, `--port`
  (default 7878), `--launcher`, `--ingest-launcher`, `--generator`; `merlit --help` lists `dashboard`.
- Extra: `merlit dashboard` with no Data root (empty sandbox config) prints the "No Data root" hint and exits 2,
  as `merlit-dashboard` did (`05-dashboard-no-data-root.txt`). `cargo tree -p merlit-cli -e normal` has neither
  `merlit` nor `merlit-dashboard` (no cycle). `cargo clippy -p merlit -p merlit-dashboard --all-targets`: no
  new warnings (the six reported lines are code that was already there).

## Review Notes

- AC1: `dashboard/src/main.rs` became `dashboard/src/lib.rs`. `Args` derives `clap::Args` and is public;
  `#[tokio::main] async fn main` became `#[tokio::main] pub async fn run(data: Option<PathBuf>, args: &Args)`.
  `dashboard/Cargo.toml` has no `[[bin]]` (none was declared; without `main.rs` there is no binary). Its
  `--data`/`--root` option moved to the global `--data` (alias `--root`) of `merlit`: clap rejects a subcommand
  argument with the same name as a global one. `merlit dashboard --data X` and `--root X` still work.
  `link.rs` reads `include_str!("lib.rs")` for its route test (it read `main.rs`).
- AC2: new crate `crates/merlit` (package and binary `merlit`) holds `src/main.rs`, moved from
  `crates/cli/src/main.rs`, with a `Dashboard(merlit_dashboard::Args)` subcommand. `crates/cli/Cargo.toml` lost its
  `[[bin]]`.
- AC3: `merlit` -> `merlit-dashboard` -> `merlit-cli`, and `merlit` -> `merlit-cli`; the CLI crate is a library only.
- AC4: `install.ps1` runs `cargo install --path crates/merlit` (no separate `cargo build -p merlit-dashboard`),
  and `-Run` starts `merlit dashboard` from PATH. README.md, dashboard/README.md and AGENTS.md (crate table,
  `cargo test -p merlit --test data`, install line) updated. The install hints changed from `crates/cli` to
  `crates/merlit` in `crates/core/src/tasks.rs` (`INSTALL_HINT`, the text a batch shows when `merlit` cannot run)
  and `dashboard/src/tasks.rs` (`CLI_INSTALL_HINT`). `tools/publish/audit-history.ps1` now says
  `cargo build -p merlit`. The batch agents' permission rules in `crates/core/src/tasks.rs` are unchanged.
  `MERLIT_BIN` handling (`crates/cli/src/tasks/proc.rs`) needed no change: it already uses the running `merlit`. The
  `mcp_smoke` test moved to `crates/merlit/tests/` and starts `CARGO_BIN_EXE_merlit dashboard ...`.
- AC5: all of `crates/cli/tests/` (every file uses `CARGO_BIN_EXE_merlit`), with `mock_http/` and
  `mcp_urls.json`, moved to `crates/merlit/tests/`. The fixture path (`CARGO_MANIFEST_DIR/../..`) still resolves.
  Dev-dependencies used by those tests (serde_json, toml, chrono, regex, sha2, rusqlite, hayro, digiplot-core)
  are in `crates/merlit/Cargo.toml`. The CLI crate had no dev-dependencies, so none were removed. Path comments
  naming `crates/cli/tests/` in core sources and in the moved tests now name `crates/merlit/tests/`.
- AC6: fragment `.work/changelog/2026-12-14__merlit-installer.md` (bump minor); `CHANGELOG.md` untouched.
- One new test, `cli.rs::dashboard_help_lists_the_server_options`.
- Outside the listed files, needed because of the move: `crates/cli/build.rs` now also hashes
  `crates/merlit/src` and `Cargo.toml` into `MERLIT_BUILD_ID`, so a change to the command line (it used to be in
  the CLI crate's `src/`) still changes the build id that the Dashboard's `--version` check compares.
  `dashboard/src/confirm.rs`, `link.rs` and `tasks.rs` comments now point at `lib.rs`.
- Not changed: `dashboard/src/dto.rs` and `web/src/generated/api.d.ts`. The library keeps its package name
  `merlit-dashboard`, so `cargo test -p merlit-dashboard generated_api_types` is still the right command.
- Review rounds: 0 (parent review pending).

## Blockers / Challenges

- `ingest::tests::duplicate_moves_out` (merlit-cli lib) fails on this machine because the repository and `%TEMP%`
  are on different drives (see Local Test Result). The failure was already there and this ticket did not cause
  it. Not fixed (outside the ticket). A fix would put the test's state dir next to its temp base, or copy when
  the rename fails.
- `cargo test --workspace` stops at the first failing crate, so `--no-fail-fast` was needed to run the
  dashboard, core and semantic tests.

## Commits

- 6f62c2c refactor: one merlit binary, dashboard as `merlit dashboard` (ticket 01)

## Time Spent

14m (ticket-start.js to ticket-complete.js)
