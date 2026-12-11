# LiterArthur — software repository

The code of LiterArthur: the `literarthur` command, the Dashboard and the crates behind them. They
read and write a research knowledge base of scientific papers (converted from PDF to Markdown), which is
**not** in this repository (ADR 0016): it lives in a **Data root**, a plain folder outside git (shared
between machines by OneDrive). This file covers development only.

**Content work goes to the Data root.** Answering a question from the papers, ingesting a PDF, reviewing a
draft, editing a card, a record, an issue or a synthesis page, running a Batch: start the agent in the
Data root, where `AGENTS.md`, `CLAUDE.md` and `.claude/skills/` (`/ingest-papers`, `/review-draft`) hold those
rules. Do not do content work from here, and do not copy base content into this repository.

## Where things are

- **The Data root** is found by every command from `--data <path>`, else `LITERARTHUR_DATA`, else `data_root`
  of the User config (`literarthur data init <path>` or `literarthur settings set-data <path>` writes it).
  Per-machine state (caches, Working projects, Ingest run files, Staging copies and Change sets of batches)
  lives in the state folder, `LITERARTHUR_STATE_DIR`, else `%LOCALAPPDATA%\literarthur`, keyed by Data root
  (`crates/cli/src/dataroot.rs`). `literarthur settings` prints all of them.
- **The templates** of the Data root's own files are in `templates/data-root/`: `AGENTS.md`, `CLAUDE.md`,
  `.data-root.toml` (the marker, `format = 1`), `tasks/README.md`, `issues/README.md`, `synthesis/README.md` and
  `.claude/skills/{ingest-papers,review-draft}/SKILL.md`. They are embedded in the binary
  (`crates/cli/src/data.rs`, `TEMPLATES`): `literarthur data init <path>` makes a Data root from them and
  `literarthur data update` rewrites the template files of an existing one. **To change a content rule, edit the
  template here, not a file in a Data root**; add a new template file to `TEMPLATES` too (a test fails when the list
  and the folder differ). The templates are public: no machine name, personal path or e-mail address.
- **The fixture** is `tests/fixture/`, a small synthetic base (`2099_Testauthor_synthetic_paper`, with planted
  defects) that the tests copy into temp folders; it is not a Data root and never holds real papers.
- **Design records** are `.work/adr/` (decisions) and `.work/GLOSSARY.md` (the terms: Data root, Staging copy,
  Change set, Batch, Ingest run, Primary tag, ...). Use the glossary's words in code and docs.

## Crates

| Path | What it is |
|---|---|
| `crates/core` (`literarthur-core`) | Pure library: no file-system, network or async code. Parsers and rules for cards, records, corrections, figures, issues, tasks, citations; the check (`check/`); the generated-file text (index, bib, records database). Reads through the `FileSource` trait (`source.rs`). |
| `crates/cli` (`literarthur-cli`) | The `literarthur` binary (`src/main.rs`) and the file-system and network modules the Dashboard server shares: `dataroot` (Data root, User config, state paths), `data` (init, update, migrate, paths, templates), `lock`, `check`, `build`, `ocr`, `ingest`, `tasks` (Staging copy, Change sets, accept and reject), `figures`, `authors`, `crossref`, `openalex`, `apikeys`, `settings`, `semantic`, `mcp`. |
| `crates/semantic` | Semantic search: BGE embeddings, reranker, BM25, the Vector cache. |
| `dashboard/` | The Dashboard: an axum server (`src/`) embedding a Svelte + Vite front end (`web/`). See `dashboard/README.md`. |

The core never touches the disk; the CLI crate does. A rule that a content agent must follow belongs in a
template and, when it can be checked, in `crates/core/src/check/`.

## Build and test

```bash
cargo build                          # workspace; the dashboard embeds dashboard/web/dist (build it first)
cargo test --workspace               # every Rust test
cargo test -p literarthur-cli --test data      # one integration test file
cd dashboard/web && npm install && npm run build && npm test && npm run typecheck && npm run lint
```

`./dashboard/install.ps1` builds the Dashboard and installs the `literarthur` command (`cargo install --path
crates/cli`). `cargo run` and the tests point the User config and the state dir at `.scratch/dev-env/`
(`.cargo/config.toml`), never at your real ones; a variable already set in the shell wins. Tests make their own
Data roots in temp folders (copies of `tests/fixture/`, or `literarthur data init` in a sandbox) and must never write
the real User config, state folder or Data root. The CLI tests run the binary cargo built
(`CARGO_BIN_EXE_literarthur`). Scratch files and run artifacts go in `.scratch/` (gitignored), not at the root.

## Conventions

- Follow the surrounding code. Files use LF line endings (`.gitattributes`).
- A new command or option comes with a test. A change to what a content agent may do changes its template, in
  the same commit.
- A batch agent runs `claude -p` with explicit permission rules (`crates/core/src/tasks.rs`, `agent_command`);
  widening them needs a reason in the commit.
- Secrets (API keys) live in the OS keyring or environment variables, never in a file of this repository.
- Changes are listed in `CHANGELOG.md`.
