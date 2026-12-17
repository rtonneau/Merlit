<p align="center">
  <img src="assets/branding/merlit-science-nuclear.png" alt="Merlit — Turning literature into knowledge" width="100%">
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
  <a href="#cite-in-word">Word</a> ·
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
| 📝 **Cites in Word** | A pane in Word (Windows) inserts citations and keeps the bibliography up to date, in the style you choose. |
| ✅ **Checked base** | `merlit check` finds broken cards, tags, records and synthesis citations. |
| 🧙 **Agent-ready** | The Data root carries the instructions and skills for coding agents, plus an MCP server. |

> [!NOTE]
> This repository holds the software only: the `merlit` command, the Dashboard and the crates behind them.
> The papers themselves live in a **Data root**, a plain folder outside git.

## Install

Windows (PowerShell):

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/rtonneau/Merlit/releases/latest/download/merlit-installer.ps1 | iex"
```

macOS:

```bash
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/rtonneau/Merlit/releases/latest/download/merlit-installer.sh | sh
```

Then run `merlit setup`: it adds the Merlit icon (Start menu on Windows, `~/Applications` on macOS) and asks for the
library folder (the Data root; it makes one in a new or empty folder and never changes a folder that holds other
files). Click the icon to start the app; `merlit doctor` checks the setup. [docs/INSTALL.md](docs/INSTALL.md) covers the MSI, the SmartScreen and
Gatekeeper notes, Claude Code, the API keys and `merlit self-update`.

### Build from source

You need [Rust](https://www.rust-lang.org/tools/install) (stable) and [Node.js](https://nodejs.org/) with
npm. On Windows, from the repository root:

```powershell
./dashboard/install.ps1
```

It builds the Dashboard front end, then installs the `merlit` command, the Dashboard included, with
`cargo install --path crates/merlit --locked --force` (into `~/.cargo/bin`, which must be on `PATH`), then
runs `merlit setup`, which adds the Merlit icon and asks for the library folder (`-Data <path>` gives it without a question,
`-SkipSetup` leaves it out).

<details>
<summary>On another system, run the same steps by hand</summary>

```bash
cd dashboard/web && npm install && npm run build
cd ../.. && cargo install --path crates/merlit --locked --force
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

To update after `git pull`, run `./dashboard/update.ps1` (or `-Pull` to pull too): it rebuilds, reinstalls
`merlit`, asks for the library folder (`-Data <path>` skips the question and saves that folder, `-SkipData` skips it
and the refresh) and runs `merlit data update` on it. Close a running Dashboard or `merlit mcp` first, or pass `-StopRunning`.

> [!TIP]
> Start your coding agent in the Data root to ingest papers, answer questions or review a draft: the
> instructions it needs are there.

## Dashboard

The Dashboard is where you browse the library, read papers beside their cards and PDFs, edit cards, tags and
authors, review issues and run batches of tasks. Its Log tab lists what was done and how it went, with the errors counted
on the tab. On Windows and macOS it is an app with its own window: click the
Merlit icon, or run

```bash
merlit app
```

To use it in a browser instead, or on another system (it is served on 127.0.0.1 only):

```bash
merlit dashboard    # http://127.0.0.1:7878
```

Both take `--data <path-to-data-root>` for another library and `--port <number>`.
`./dashboard/install.ps1 -Run` builds and starts the browser version in one step. See [dashboard/README.md](dashboard/README.md).

In the app window, File > Open library folder… switches to another library: choose the folder (an empty one
becomes a library, as in `merlit setup`; one that holds other files is left unchanged and its `Merlit-data`
subfolder is offered), and after the questions of a close (a running Batch or Ingest run, a Maintenance command
that will stop, unsaved input) Merlit saves the folder in your User config and starts again on it, with the same
`--port` and launchers. Cancelling at any step changes nothing. It is refused, with the reason, when the folder
is given by `--data` or `MERLIT_DATA`, or when the window shows a `merlit dashboard` that another process serves.

In the app window, Help has Documentation (this README), Report a bug and About Merlit. Report a bug opens a
GitHub issue form in your browser with only the Merlit version and your operating system filled in. The report is
public: write nothing private in it.

### Works without a paper: the References view

A text often cites works that are not in your library. The **References** tab keeps them: add one by DOI, find it by
title, type it by hand, or import a BibTeX or RIS file (EndNote and Zotero write both). Merlit shows what it found
before it saves anything, and does not add a work twice. These works stay apart from the papers: they never show in the Library.

## Cite in Word

On Windows, Merlit adds a pane to Word. In it you find a paper or a reference, insert it as a citation at the cursor, and
insert the bibliography. Merlit numbers the citations and updates the bibliography, in the citation style you choose for
the document. It can also convert a document with EndNote citations, in a copy. The Merlit window can be closed meanwhile.

Turn the pane on in **Settings > Word pane**, or with `merlit word enable`; Windows asks you to confirm a certificate, answer
**Yes**. Then start Word again and choose **Home > Add-ins > Merlit** (Word forgets its button at each close, a fault of Office). To remove the pane, use the same switch or
`merlit word disable`; your documents keep their citations. Do this **before** you uninstall Merlit.

If Word says that it cannot load or start the add-in, the small Merlit service behind the pane does not answer: run
`merlit word enable` again, then open the pane again.

You need a recent Word of Microsoft 365 on Windows. [docs/INSTALL.md](docs/INSTALL.md#8-cite-in-word-windows) explains each step, the
messages and the limits.

## Development

[`AGENTS.md`](AGENTS.md) describes the layout, the conventions and the test commands:

```bash
cargo test --workspace
cd dashboard/web && npm install && npm run build && npm test && npm run typecheck
```

| Crate | Role |
|---|---|
| `crates/core` | Pure library: parsers, rules and the check. No disk, network or async code. |
| `crates/cite` | Citation styles: the citations and bibliography of a document, formatted with CSL styles. |
| `crates/word` | The Word service: serves the Word pane, formats its citations and converts EndNote documents. |
| `crates/cli` | The commands of `merlit`, and the file-system and network modules. |
| `crates/app` | `merlit app`: the Dashboard in its own window (Windows, macOS). |
| `crates/merlit` | The `merlit` binary: the command line, the installers and `self-update`. |
| `crates/semantic` | Semantic search: embeddings, reranker, BM25, the Vector cache. |
| `dashboard/` | The axum server and its Svelte + Vite front end. |

## License

[MIT](LICENSE), copyright Romain Tonneau.

The bundled citation styles come from the [Citation Style Language project](https://citationstyles.org/)
([styles repository](https://github.com/citation-style-language/styles)), as the
[hayagriva](https://github.com/typst/hayagriva) crate packs them with the CSL locales. Styles and locales are
licensed under [CC BY-SA 3.0](https://creativecommons.org/licenses/by-sa/3.0/), not MIT. Merlit adjusts the
styles when it runs them.

| Style | Authors |
|---|---|
| [Vancouver (NLM)](http://www.zotero.org/styles/nlm-citation-sequence) | Michael Berkowitz, Andrew Dunning |
| [IEEE](http://www.zotero.org/styles/ieee) | Michael Berkowitz |
| [APA 7th edition](http://www.zotero.org/styles/apa) | Brenton M. Wiernik, Andrew Dunning |
| [Chicago 18th edition (author-date)](http://www.zotero.org/styles/chicago-author-date) | Andrew Dunning |
| [Harvard (Cite Them Right)](http://www.zotero.org/styles/harvard-cite-them-right) | Patrick O'Brien |
| [Elsevier (numeric, with titles)](http://www.zotero.org/styles/elsevier-with-titles) | Richard Karnesky |
| [Elsevier (Harvard, with titles)](http://www.zotero.org/styles/elsevier-harvard) | David Kaplan |
| [Nature](http://www.zotero.org/styles/nature) | Michael Berkowitz |
| [ACS (American Chemical Society)](http://www.zotero.org/styles/american-chemical-society) | Julian Onions |
| [Springer Basic (numeric, brackets)](http://www.zotero.org/styles/springer-basic-brackets) | Charles Parnot |

<p align="center">
  <img src="assets/branding/merlit-logo.svg" alt="Merlit mascot" width="96">
</p>
