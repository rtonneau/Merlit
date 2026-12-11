# Merlit — Turning literature into knowledge.

Merlit turns scientific papers into a knowledge base that people and AI agents can search, cite and
check. It converts PDFs to Markdown with the Mistral OCR API, keeps one summary card per paper, records the
numbers a paper reports (rate constants, G-values, beam parameters) as structured records traced to a PDF
page, and answers questions with citations through term and semantic search.

This repository holds the software only: the `merlit` command, the Dashboard and the crates behind them.
The papers themselves live in a **Data root**, a plain folder outside git.

## Install

You need [Rust](https://www.rust-lang.org/tools/install) (stable) and [Node.js](https://nodejs.org/) with
npm. On Windows, from the repository root:

```powershell
./dashboard/install.ps1
```

It builds the Dashboard front end and the server, and installs the `merlit` command with
`cargo install --path crates/cli --locked --force` (into `~/.cargo/bin`, which must be on `PATH`).
On another system, run the same steps by hand:

```bash
cd dashboard/web && npm install && npm run build
cd ../.. && cargo build --release -p merlit-dashboard
cargo install --path crates/cli --locked --force
```

Check the install with `merlit --version`.

## Set up a Data root

The Data root holds the papers, the cards, the issues, the tag list and the instructions of the content
agents. Make one in a missing or empty folder:

```bash
merlit data init <path-to-data-root>
```

This writes the template files, an empty base and `data_root` in your User config (`%APPDATA%\merlit` on
Windows), so every command finds the folder afterwards. To use another folder for one command, pass
`--data <path>`, or set `MERLIT_DATA`. `merlit settings` prints the folder and the settings in use.

`merlit data update` rewrites the template files of an existing Data root after you update Merlit.
Start your coding agent in the Data root to ingest papers, answer questions or review a draft: the
instructions it needs are there.

## Dashboard

The Dashboard is a local web app (bound to 127.0.0.1) to browse the library, read papers beside their
cards and PDFs, edit cards, tags and authors, review issues and run batches of tasks:

```bash
cargo run --release -p merlit-dashboard -- --data <path-to-data-root>    # http://127.0.0.1:7878
```

`./dashboard/install.ps1 -Run` builds and starts it in one step. See [dashboard/README.md](dashboard/README.md).

## Development

`AGENTS.md` describes the layout, the conventions and the test commands:

```bash
cargo test --workspace
cd dashboard/web && npm install && npm run build && npm test && npm run typecheck
```

## License

[MIT](LICENSE), copyright Romain Tonneau.
