<p align="center">
  <img src="assets/branding/merlit-banner.svg" alt="Merlit — Turning literature into knowledge" width="100%">
</p>

<p align="center">
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-8A3B21?style=flat-square"></a>
  <img alt="Version 0.4.0" src="https://img.shields.io/badge/version-0.4.0-4A1520?style=flat-square">
  <img alt="Rust" src="https://img.shields.io/badge/Rust-stable-1F2633?style=flat-square&logo=rust&logoColor=white">
  <img alt="Svelte + Vite" src="https://img.shields.io/badge/Svelte-Vite-C7A348?style=flat-square&logo=svelte&logoColor=white">
  <img alt="OCR: Mistral" src="https://img.shields.io/badge/OCR-Mistral-2F4A3A?style=flat-square">
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#set-up-a-data-root">Data root</a> ·
  <a href="#dashboard">Dashboard</a> ·
  <a href="#development">Development</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

---

**Merlit turns scientific papers into a knowledge base that people and AI agents can search, cite and
check.**

It converts PDFs to Markdown with the Mistral OCR API, keeps one summary card per paper, records the
numbers a paper reports (rate constants, G-values, beam parameters) as structured records traced to a PDF
page, and answers questions with citations through term and semantic search.

| | |
|---|---|
| 📄 **PDF → Markdown** | Mistral OCR turns each paper into searchable Markdown, with page markers. |
| 🗂️ **One card per paper** | A summary card with tags and authors, edited by hand or by an agent. |
| 🔢 **Traced numbers** | Rate constants, G-values, beam parameters kept as records, each tied to a PDF page. |
| 🔎 **Search that cites** | Term and semantic search (BGE embeddings, reranker, BM25), with citations. |
| ✅ **Checked base** | `merlit check` finds broken cards, tags, records and synthesis citations. |
| 🧙 **Agent-ready** | The Data root carries the instructions and skills for coding agents, plus an MCP server. |

> [!NOTE]
> This repository holds the software only: the `merlit` command, the Dashboard and the crates behind them.
> The papers themselves live in a **Data root**, a plain folder outside git.

## Install

You need [Rust](https://www.rust-lang.org/tools/install) (stable) and [Node.js](https://nodejs.org/) with
npm. On Windows, from the repository root:

```powershell
./dashboard/install.ps1
```

It builds the Dashboard front end and the server, and installs the `merlit` command with
`cargo install --path crates/cli --locked --force` (into `~/.cargo/bin`, which must be on `PATH`).

<details>
<summary>On another system, run the same steps by hand</summary>

```bash
cd dashboard/web && npm install && npm run build
cd ../.. && cargo build --release -p merlit-dashboard
cargo install --path crates/cli --locked --force
```

</details>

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

> [!TIP]
> Start your coding agent in the Data root to ingest papers, answer questions or review a draft: the
> instructions it needs are there.

## Dashboard

The Dashboard is a local web app (bound to 127.0.0.1) to browse the library, read papers beside their
cards and PDFs, edit cards, tags and authors, review issues and run batches of tasks:

```bash
cargo run --release -p merlit-dashboard -- --data <path-to-data-root>    # http://127.0.0.1:7878
```

`./dashboard/install.ps1 -Run` builds and starts it in one step. See [dashboard/README.md](dashboard/README.md).

## Development

[`AGENTS.md`](AGENTS.md) describes the layout, the conventions and the test commands:

```bash
cargo test --workspace
cd dashboard/web && npm install && npm run build && npm test && npm run typecheck
```

| Crate | Role |
|---|---|
| `crates/core` | Pure library: parsers, rules and the check. No disk, network or async code. |
| `crates/cli` | The `merlit` binary and the file-system and network modules. |
| `crates/semantic` | Semantic search: embeddings, reranker, BM25, the Vector cache. |
| `dashboard/` | The axum server and its Svelte + Vite front end. |

## Brand

The brand assets are SVG files in [`assets/branding/`](assets/branding/).

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/branding/merlit-wordmark_for_dark.svg">
    <img src="assets/branding/merlit-wordmark.svg" alt="Merlit wordmark" width="320">
  </picture>
</p>

<p align="center">
  <img src="assets/branding/merlit-app-icon.svg" alt="App icon" width="96">
  &nbsp;
  <img src="assets/branding/merlit-monogram.svg" alt="Monogram" width="96">
  &nbsp;
  <img src="assets/branding/merlit-science-nuclear.svg" alt="Science motif" width="96">
</p>

<p align="center">
  <img src="assets/branding/merlit-tagline.svg" alt="Tagline" width="480">
</p>

<p align="center">
  <img src="assets/branding/merlit-palette.svg" alt="Palette" width="100%">
</p>

| Asset | Use |
|---|---|
| [`merlit-banner.svg`](assets/branding/merlit-banner.svg) | README and page header |
| [`merlit-logo.svg`](assets/branding/merlit-logo.svg) | Mascot |
| [`merlit-wordmark.svg`](assets/branding/merlit-wordmark.svg) / [`_for_dark`](assets/branding/merlit-wordmark_for_dark.svg) | Name, on light / dark backgrounds |
| [`merlit-app-icon.svg`](assets/branding/merlit-app-icon.svg), [`merlit-monogram.svg`](assets/branding/merlit-monogram.svg) | App and favicon marks |
| [`merlit-palette.svg`](assets/branding/merlit-palette.svg), [`merlit-tagline.svg`](assets/branding/merlit-tagline.svg) | Colours and tagline |
| [`merlit-ui-examples.svg`](assets/branding/merlit-ui-examples.svg), [`merlit-branding-board.svg`](assets/branding/merlit-branding-board.svg) | UI examples and the full board |

## License

[MIT](LICENSE), copyright Romain Tonneau.

<p align="center">
  <img src="assets/branding/merlit-logo.svg" alt="Merlit mascot" width="96">
</p>
