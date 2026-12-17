# Merlit — software repository

The code of Merlit: the `merlit` command, the Dashboard and the crates behind them. They
read and write a research knowledge base of scientific papers (converted from PDF to Markdown), which is
**not** in this repository (ADR 0016): it lives in a **Data root**, a plain folder outside git (shared
between machines by OneDrive). This file covers development only.

**Content work goes to the Data root.** Answering a question from the papers, ingesting a PDF, reviewing a
draft, editing a card, a record, an issue or a synthesis page, running a Batch: start the agent in the
Data root, where `AGENTS.md`, `CLAUDE.md` and `.claude/skills/` (`/ingest-papers`, `/review-draft`) hold those
rules. Do not do content work from here, and do not copy base content into this repository.

## Where things are

- **The Data root** is found by every command from `--data <path>`, else `MERLIT_DATA`, else `data_root`
  of the User config (`merlit setup`, `merlit data init <path>` or `merlit settings set-data <path>` writes it).
  Per-machine state (caches, Working projects, Ingest run files, Staging copies and Change sets of batches)
  lives in the state folder, `MERLIT_STATE_DIR`, else `%LOCALAPPDATA%\merlit`, keyed by Data root
  (`crates/cli/src/dataroot.rs`). `merlit settings` prints all of them.
- **The templates** of the Data root's own files are in `templates/data-root/`: `AGENTS.md`, `CLAUDE.md`,
  `.merlit-data.toml` (the marker, `format = 1`), `tasks/README.md`, `issues/README.md`, `synthesis/README.md` and
  `.claude/skills/{ingest-papers,review-draft}/SKILL.md`. They are embedded in the binary
  (`crates/cli/src/data.rs`, `TEMPLATES`): `merlit data init <path>` makes a Data root from them and
  `merlit data update` rewrites the template files of an existing one. **To change a content rule, edit the
  template here, not a file in a Data root**; add a new template file to `TEMPLATES` too (a test fails when the list
  and the folder differ). The templates are public: no machine name, personal path or e-mail address.
- **The fixture** is `tests/fixture/`, a small synthetic base (`2099_Testauthor_synthetic_paper`, with planted
  defects) that the tests copy into temp folders; it is not a Data root and never holds real papers.
- **Design records** are `.work/adr/` (decisions) and `.work/GLOSSARY.md` (the terms: Data root, Staging copy,
  Change set, Batch, Ingest run, Primary tag, ...). Use the glossary's words in code and docs.

## Crates

| Path | What it is |
|---|---|
| `crates/core` (`merlit-core`) | Pure library: no file-system, network or async code. Parsers and rules for cards, records, corrections, figures, issues, tasks, citations; the check (`check/`); the generated-file text (index, bib, records database). Reads through the `FileSource` trait (`source.rs`). |
| `crates/cite` (`merlit-cite`) | Citation styles: the citations and the bibliography of a document, formatted with CSL styles through `hayagriva` (`adjust.rs`, `alike.rs` and `citation.rs` correct what it gets wrong); the bundled styles and the user's of `styles/` (`styles.rs`). `tests/expected/` is written by citeproc-js, not by this crate: an upgrade of `hayagriva` must pass `tests/styles.rs`. |
| `crates/word` (`merlit-word`) | The Word service (`merlit word serve`, ADR 0023): HTTPS on `localhost:7879`, loopback only (`service.rs`), refusing other hosts and origins (`guard.rs`); the works of the base and the Listed references for the Word pane (`library.rs`), and the conversion of EndNote documents (`endnote.rs`, `docx.rs`, `convert.rs`). The pane's page is `dashboard/web/word.html` and `dashboard/web/src/word/`. |
| `crates/app` (`merlit-app`) | `merlit app`: the Dashboard in a native window (`tao` + `wry`, Windows and macOS only; other systems get a message naming `merlit dashboard`). The server runs in the same process, started with `merlit_dashboard::start`, or is a `merlit dashboard` already serving the same Data root (`start.rs`). One window per user: `app.lock` (an OS file lock) and `app.json` in the state dir, not in the folder of one Data root (`instance.rs`); a close first asks the page for unsaved input and the server for an active run, 2 s at most (`close.rs`); the native menu bar, with one table of commands and one of shortcuts (`menu.rs`; the page's side is `dashboard/web/src/menuCommands.ts`), and File > Open library folder, which restarts Merlit (`reopen.rs`); `assets/` holds the app icons, made from `dashboard/web/public/merlit-icon.svg`. |
| `crates/merlit` (`merlit`) | The one executable, `merlit` (`src/main.rs`): the command line of the CLI commands and `merlit dashboard` and `merlit app`. Its `build.rs` puts the icon and a manifest (`consoleAllocationPolicy` `detached`: no console window when an icon starts it) into `merlit.exe`. Its `tests/` are the CLI integration tests (`CARGO_BIN_EXE_merlit`). |
| `crates/cli` (`merlit-cli`) | A library: the commands of the `merlit` binary and the file-system and network modules the Dashboard server shares: `dataroot` (Data root, User config, state paths), `data` (init, update, migrate, paths, templates), `setup` (`merlit setup`: the folder window or typed questions, behind the `Ask` trait; the folder window and message boxes of `rfd`, Windows and macOS only: `merlit app` asks for the folder and shows its errors through it; only its question before a close is its own), `lock`, `check`, `build`, `ocr`, `ingest`, `tasks` (Staging copy, Change sets, accept and reject), `figures`, `authors`, `crossref`, `openalex`, `apikeys`, `settings`, `semantic`, `mcp`, `references` (`references.bib` under a lock, ADR 0024), `word` (the set-up of the Word pane: certificate, registration, sign-in start). |
| `crates/semantic` | Semantic search: BGE embeddings, reranker, BM25, the Vector cache. |
| `dashboard/` | The Dashboard (`merlit-dashboard`, a library run by `merlit dashboard`): an axum server (`src/`) embedding a Svelte + Vite front end (`web/`). See `dashboard/README.md`. |

The core never touches the disk; the CLI crate does. A rule that a content agent must follow belongs in a
template and, when it can be checked, in `crates/core/src/check/`.

## Build and test

```bash
cargo build                          # workspace; the dashboard embeds dashboard/web/dist (build it first)
cargo test --workspace               # every Rust test
cargo test -p merlit --test data      # one integration test file
cargo fmt --all --check              # rustfmt.toml: 120 columns, compact
cargo clippy --workspace --all-targets --locked -- -D warnings
cd dashboard/web && npm install && npm run build && npm test && npm run typecheck && npm run lint
```

`./dashboard/install.ps1` builds the Dashboard front end and installs the `merlit` command (`cargo install --path
crates/merlit`); `merlit dashboard` serves the Dashboard. `cargo run` and the tests point the User config and the state dir at `.scratch/dev-env/`
(`.cargo/config.toml`), never at your real ones; a variable already set in the shell wins. Tests make their own
Data roots in temp folders (copies of `tests/fixture/`, or `merlit data init` in a sandbox) and must never write
the real User config, state folder or Data root. The CLI tests live in `crates/merlit/tests/` and run the binary
cargo built (`CARGO_BIN_EXE_merlit`). Scratch files and run artifacts go in `.scratch/` (gitignored), not at the root.

`tools/word-live-check.ps1` tries the Word pane in the real Word of this computer, with made-up data and without a click (`npm run
build` and `cargo build` first). It refuses to run while Word is open, touches only a registry value of its own and its folder in
`.scratch/`, and checks the ribbon button only when the screen is not locked. It cannot check its icon: Word loads icons over HTTPS only (ADR 0023). Run it after a change to `dashboard/web/src/word/` or
`crates/word`. `merlit word enable` and `disable` refuse a debug build and anything cargo starts: they need an installed Merlit
(`./dashboard/install.ps1`).

| Workflow | When | What |
|---|---|---|
| `ci.yml`, job `fast` | every pull request that is not a draft, every push to main | Windows: web lint, typecheck, build and tests, install script tests, `cargo fmt --check`, every Rust test. The one check meant to be required on main, so keep its name. |
| `full.yml` | nightly, `v*` tags, by hand (`gh workflow run full.yml --ref <branch>`) | Windows and macOS: web and Rust tests, clippy with warnings as errors; the MSI, built and installed. Never a required check: it does not run on pull requests. |
| `release.yml` | `v*` tags; only its `plan` job on pull requests | Generated by cargo-dist from `dist-workspace.toml` and `.github/build-setup.yml`. |

Local set-up: run `git config core.hooksPath .githooks` once per clone (the pre-commit hook checks the format). In Claude Code,
`.claude/hooks/` formats each `.rs` file after an edit and trims `target/` to 10 GB when a session starts (`TARGET_LIMIT_MB` changes
it; needs `cargo install cargo-sweep`, else it falls back to `cargo clean`). `.cargo/config.toml` leaves 4 CPUs free, and a new
workflow that runs cargo must set `CARGO_BUILD_JOBS: default`. Dev builds carry line numbers only: `CARGO_PROFILE_DEV_DEBUG=full`
gives a debugger its variables back.

## Conventions

- Follow the surrounding code. Files use LF line endings (`.gitattributes`).
- A new command or option comes with a test. A change to what a content agent may do changes its template, in
  the same commit.
- A batch agent runs `claude -p` with explicit permission rules (`crates/core/src/tasks.rs`, `agent_command`);
  widening them needs a reason in the commit.
- Secrets (API keys) live in the OS keyring or environment variables, never in a file of this repository.
- Changes are listed in `CHANGELOG.md`.
- `/gps release` cuts a version with the `release` settings of `.work/gps-config.json`. Keep both: `postBump` updates
  `Cargo.lock` (CI tests with `--locked`), and `githubRelease` is `none` because the `v*` tag makes cargo-dist
  (`.github/workflows/release.yml`) create the GitHub Release; a second one made by gps would fail that workflow.
