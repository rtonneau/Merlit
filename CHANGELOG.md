# Changelog

All notable changes to this project. Versions follow [semantic versioning](https://semver.org/).

## Unreleased

- The MSI asks for the library folder: the **Finish** button of its last page opens the window of `merlit setup`, on every install and upgrade, as the user who started the MSI; a cancel or a failure there leaves `merlit` installed. A silent install asks nothing and keeps the setting, or sets the folder given as `MERLITDATA="<full path>"`; an unusable folder fails it with exit code 1603 and rolls it back. The nightly `Full` workflow builds the MSI and tests the silent installs.
- `dashboard/install.ps1` and `update.ps1` run `merlit setup` after installing, so each asks once per run for the library folder; `-Data <path>` skips the question and saves the folder (an unusable one fails the script, `merlit` stays installed), `-SkipSetup` (install) and `-SkipData` (update) leave it out, and a cancel does not fail. `update.ps1` says when the template refresh is skipped for lack of a library. `merlit doctor` now names `merlit setup` as the fix for a missing or unmarked Data root; the install guide and READMEs tell one-line installer users to run it.
- New `merlit setup` chooses the library folder (the Data root) of the current user: a folder window on Windows and macOS, typed questions elsewhere or with no desktop (end of input cancels, exit 0). A missing or empty folder becomes a Data root, a Data root is used as it is, and a folder with other files is never changed: its `Merlit-data` subfolder is offered. `merlit setup --data <path>` asks nothing and fails with the reason, changing nothing, when the folder holds other files or is a Data root of a newer format. It warns when `MERLIT_DATA` is set, since that overrides the saved choice.
- `dashboard/update.ps1` updates an installed Merlit after `git pull`: it refuses to run while `merlit` (the Dashboard included) is running (Windows locks the .exe; `-StopRunning` stops them), rebuilds through `install.ps1`, runs `merlit data update` on the Data root (`-Data`, `-SkipData`), and prints the build before and after and the changelog's upgrade steps.
- The software is renamed Merlit. The command is `merlit`, the crates are `merlit-core`, `merlit-cli`, `merlit-semantic` and `merlit-dashboard`, the Dashboard front end is `merlit-dashboard-web`, and the MCP server is `merlit`.
- The environment variables are now `MERLIT_DATA`, `MERLIT_SOURCE_DATA`, `MERLIT_BIN`, `MERLIT_CONFIG_DIR`, `MERLIT_STATE_DIR`, `MERLIT_DASHBOARD_URL` and the rest of the set (the old prefix is gone).
- The User config and the state folder are `%APPDATA%\merlit` and `%LOCALAPPDATA%\merlit`; a Data root is marked by `.merlit-data.toml`.
- The repository is MIT-licensed and has a README, with the Merlit banner, badges and a feature overview (`assets/branding/`).
- The brand assets are also in `assets/branding/` as SVG: the board itself, the banner, the logo, the wordmark, the monogram, the app icon, the palette, the UI examples and the tagline (`merlit-*.svg`). They are light, editable drawings redrawn from the branding board (about 275 KB together): named groups, repeated shapes (leaves, books, ornaments, icons) defined once and reused, and live text in the palette and the UI examples. The logo, wordmark, monogram and app icon have a transparent background.
- The mascot is now a sorceress: she keeps the autumn hat, the robe and the open book, and has plum hair down to the shoulder (a vivid tint of the `plum shadow` of the palette, `#8A3A96`), large violet eyes, a serious, focused look and sparks rising from the pages. Her head and capelet are drawn by hand (`sorceress-*` groups), so they are easy to edit. The logo, the app icon, the banner and the branding board show her; the README shows the SVG banner and logo.
- The science-themed banner (`merlit-science-nuclear.svg`) is split into named Inkscape layers (Background, Frame, Sorceress, Table and props, Leaves (front), Wordmark, Science icons). Its Sorceress and Wordmark layers are linked images of `merlit-logo.svg` and `merlit-wordmark_for_dark.svg` (the wordmark now light-coloured, text as paths), so edits to those files show in the banner; they are not drawn where SVGs cannot load other files, such as a README on GitHub.
- The Dashboard wears the Merlit brand: the palette of `merlit-palette.svg` replaces the slate and indigo look (parchment and midnight backgrounds, oxblood primary buttons and links, house gold, forest green and plum accents), headings are set in a serif, and the header and the browser tab show the app icon.
- After upgrading: API keys saved in the OS keyring under the old name are not found; enter them again with `merlit apikeys set openalex|crossref`. Set the Data root again (`merlit settings set-data <path>`), since the old config folder is not read. Run `merlit build index`, `build bib`, `build db` and `authors dump` once on the Data root: the generated files now name `merlit` in their headers.

## 0.4.0 (2026-12-05)

- The Dashboard Settings view has an "API keys" card for an OpenAlex API key and a Crossref Plus token, stored in the OS keyring (never in a repository file); a key set by an environment variable is shown read-only.
- `authors.py fetch` (and the Authors view's fetch) sends the OpenAlex key and the Crossref Plus token when they are set, warns when they are not, and never prints a key.
- New `python tools/base/apikeys.py status|set|clear` to manage the keys from the command line; `keyring` joins `tools/requirements.txt`.
- Crossref can now be used through its free Polite pool. Set a Contact e-mail (`crossref_mailto` in the machine settings, or `CROSSREF_MAILTO`); no account or key is needed. The pool is chosen automatically: Metadata Plus with the API key, else Polite with the e-mail, else Public.
- The Dashboard Settings card "API keys" is now "External services". It shows the Crossref pool in use and the Contact e-mail field, keeps the optional Metadata Plus API key, and has a Test connection button that checks Crossref's `x-api-pool` header.
- The Metadata Plus key is now sent in the documented header `crossref-api-key: Bearer <key>`. If Crossref rejects it, the run continues on Polite or Public with one warning.
- New `python tools/base/crossref.py status|test|work|search|bibtex`. Every Crossref request in the base goes through it, including the Authors fetch, mistral-ocr's reference resolution, and the ingestion and task agents (no more WebFetch to api.crossref.org). It retries HTTP 429 with bounded backoff, follows Crossref's rate-limit headers, and caches answers for 30 days in `.scratch/cache/crossref/` (`--no-cache` to bypass).
- `authors.py fetch` no longer warns about a missing paid Crossref key. With Public access it prints one note suggesting a Contact e-mail.
- Dashboard: a decided issue has a **Make task** button that queues its task in the Selection, and the Tasks view has a **Tasks from decided issues** button that does this for every decided issue.
- Dashboard: **Mark done** sets a decided issue to `done`. A decided issue also shows the name and status of the task made from it.
- A free-text ruling (one with no `primary:` or `rename:` line) now becomes a task too. An agent carries it out within the paper's card, `corrections.yaml` and `records.yaml`.
- `tasks.py generate --issues` makes only the issue tasks, and `generate --issue <file>` makes only that issue's task.
- Issue API: the issue's `task:` line is now returned as `raised_by`, and `task` is the task generated from the issue.
- Dashboard Settings: Test connection also tests OpenAlex and says whether the API key is set and accepted, with its daily budget (`python tools/base/openalex.py test` from the CLI).
- Dashboard Add papers: each row of Loose papers and Supplements has a bin icon that moves the PDF to the Recycle Bin; uploads never converted are moved there automatically after 30 days (PDFs copied in by hand are kept).
- Dashboard Library: the Library button now clears every filter (tag, author, topic, year, text) as well as closing an open paper.
- Dashboard: a **Publish (N)** header button commits the base content (papers, issues, generated files, tag and author lists; never code or `env/`) with a message generated from the added papers and other changes, then pulls with rebase and pushes to `origin/main`. It shows `↑N` for unpushed commits and reports hook, conflict and push failures.
- Cards no longer have a `topic:` field: the first tag is the paper's Primary tag, and any tag of `tags.toml` can be one, so a new subject is just a new tag. `check.py` rejects a leftover `topic:` line.
- INDEX.md and the Dashboard Library drop the Topic column, badge and filter.
- The Dashboard card editor marks the Primary tag with ★; ☆ on another ticked tag makes it primary, and the other tags stay sorted after it.
- Synthesis pages are named `<tag>_<slug>.md` with a `tag:` field (the existing page is now `flash_oxygen-depletion-and-flash.md`).
- An issue ruling `primary: <tag>` replaces `move: <topic>` for generated tasks.
- Dashboard link: an agent can now see and move your open Dashboard tab, and search and read the base, through MCP tools (`tools/base/dashboard_mcp.py`; the server `literarthur` of the dotfiles MCP manifest).
- Single edits apply at once: card fields, an author's details and Author fetch proposals, adding or describing a tag, making a decided issue's task, the task Selection and opening a PDF. Open tabs show a notice and reload; a view with unsaved input is not reloaded.
- Publish, starting an Ingest run or a Batch, a Ruling (from the agent's draft, which you can edit), Mark done, and a tag or author rename, merge or removal run only after your mouse or touch click in the tab.
- A new header button shows when an agent is connected, with Pause / Resume and the agent's activity list. Pause is checked when a request arrives: what was already accepted still finishes.
- Scans for loose PDFs that you did not ask for no longer move old uploads to the Recycle Bin.
- A page error on leaving the paper's Text tab is fixed.
- This is not a security boundary: any local program can still call the Dashboard's API. Rebuild (`dashboard/install.ps1`) and restart the Dashboard to get the link.
- The Dashboard's paper view has an "Open folder" button next to "Open with" that opens the paper's folder in the file explorer.

## 0.3.0 (2026-11-25)

- New local dashboard (`dashboard/`, Rust server with a Svelte app, bound to 127.0.0.1): build the app in `dashboard/web`, then run the binary with `--root <repo>`.
- Library view: every paper from its `card.md`, filtered by topic, tag and year.
- Issue queue: an issue's `.lite.md` passage beside its PDF page (pdf.js, PDF read from `$LITERARTHUR_PDF_ROOT`); saving a ruling sets `status: decided` and appends a dated `## Decision` section, which `check.py` now validates.
- Plain search over `.lite.md`, cards and notes, matching text the OCR wrote as LaTeX (`2 µm` finds `2 \( \mu \) m`), refreshed when a file changes.
- Task stack: tick tasks, then Start queues and commits only those files and launches `tasks.py run` in the background (it keeps running when the dashboard stops), with its log shown live.
- Mobile Dashboard: a read-only, offline web app (PWA) for reading the base on an Android phone. It shows the Library with full-text search, the paper's Card, Text and bibliography (Main/Supplement), and Issues. There are no PDFs and no writes.
- The phone keeps a Snapshot of `main`, downloaded from GitHub with a fine-grained read-only token. Sync runs at launch and from a button, and fetches only the files that changed; an interrupted Sync keeps the previous Snapshot. Sign out wipes the token and the Snapshot.
- The Raspberry Pi builds and serves the app on the tailnet (`https://<pi>.<tailnet>.ts.net/`) from `dashboard/mobile/pi/`: a one-time `pi-setup.sh`, a 15-minute rebuild timer that only swaps in a successful build, and `rollback.sh`. Setup steps are in `dashboard/README.md`.
- New `authors.toml` at the repository root keeps per-author details (full name, ORCID, affiliation, e-mail). `check.py` validates it, and `build.py db` copies it into the `authors` table of `records.sqlite` as new `orcid`, `affiliation` and `email` columns.
- New `python tools/base/authors.py fetch` proposes ORCID, affiliation and full name from OpenAlex and Crossref, looked up by each card's DOI (only DOIs are sent). It writes nothing.
- Dashboard: the Authors view shows ORCID and affiliation, and an Edit side panel edits an author's details or renames them. A rename rewrites the cards, and renaming onto an existing name merges the two after a preview.
- Dashboard: Fetch and Fetch all show the proposed ORCIDs and affiliations in a review table, and only the rows you accept are written. Hovering an author name on a paper shows their full name, affiliation and ORCID.
- Dashboard: the card Edit form shows each field name on the left and its control on the same line; authors are edited on one comma-separated line.
- The tag list moved from AGENTS.md to `tags.toml`, where each tag can have an optional description (shown as a tooltip on tag badges).
- Dashboard: new Tags view to add, describe, rename and remove tags; a rename or removal rewrites every card using the tag, and a removal that would leave a card with no tag is refused.
- `records.sqlite` gains `authors` and `paper_authors` tables, rebuilt by `build.py db` and by the card editor when authors change.
- Dashboard: new Authors view listing every author with their papers; the Library has an author filter, its search box matches authors, and tags and authors in a paper view or table row open the Library filtered on them.
- Dashboard: the Bibliography tab lists "Cites in base" and "Cited by in base" and links each matching reference to the paper in the base.
- Dashboard paper view: new Bibliography tab showing the paper's references with their source numbering.
- Dashboard: the top-nav Library button now returns to the library overview from an open paper.
- Dashboard: the Library table sorts by Key, Year, Topic or Title. Click a column header to sort ascending, click it again for descending.
- Dashboard paper view: the Text tab shows the whole `.lite.md` as one continuous rendered scroll (Markdown, KaTeX math, figures, a page divider per page marker).
- Dashboard: text and PDF panes scroll on their own, with **→ PDF** / **← Text** sync buttons and a **Keep synced** checkbox (on by default, remembered).
- Dashboard: an **Add papers** button in the top nav opens the Library's Add papers panel.
- Dashboard: new Tailwind look; nav shows Issues (N) in red or green and Tasks with the queued count; gear icon opens Settings.
- Dashboard: Library search box filters papers live and runs full-text search on Enter (Search tab removed).
- Dashboard: paper view with card, page text and PDF side by side, page navigation, supplement switch and Open in PdfCraft.
- Machine settings in `env/<COMPUTERNAME>/settings.toml` replace the `LITERARTHUR_PDF_ROOT` environment variable for every tool.
- Issues take an optional `severity: error|warning` (default error).
- Dashboard: dark mode, chosen in Settings (System, Light or Dark; stored as `theme` in the machine settings). PDF pages stay as printed.
- Dashboard: the repository root in the header no longer shows the Windows `\?\` prefix.
- Dashboard: `dashboard/install.ps1` installs or updates the dashboard in one step (`-Pull`, `-Run`, `-Port`).
- Dashboard: the paper view's PDF now scrolls continuously through every page; the page counter and the Text tab follow the scroll.
- Dashboard: the paper view opens on the card, rendered as Markdown.
- Dashboard: "Open in PdfCraft" is now an "Open with" menu (PdfCraft, the system default viewer, or viewers added in Settings) that defaults to the last one used.
- Dashboard: fixed a blank paper view when opening a paper after going back to the Library.
- Every card now has a required `added:` date (YYYY-MM-DD), the day the paper entered the base; existing cards were backfilled from git.
- The dashboard Library has a sortable Added column.
- The paper view's Card tab has an Edit button to change a card's metadata (title, authors, year, added, journal, DOI, topic, tags and the other fields; not the key). Saving rebuilds INDEX.md and library.bib without committing.
- `build.py bib --card-wins KEY FIELD[,FIELD...]` makes the named card fields override the values already in library.bib.
- Dashboard Library: an Add papers panel scans papers/ for loose PDFs and supplements, uploads PDFs from the browser (several at once, as new papers or as a paper's supplement), shows the OCR cost estimate and converts the ticked rows.
- Dashboard: live progress of an Ingest run (to come, processing step, done, duplicate, failed with reason), with the final check result and the run log.
- New machine setting ingest_budget_usd: the most the headless ingest agent may spend per PDF (default 3 USD).
- tools/base/ingest.py runs the ingest-papers skill headless, one agent per PDF; scan.py gains --json.

## 0.2.0 (2026-11-24)

- New `/review-draft <path.md>` skill: checks every `[@Key]` claim in a Markdown draft against the paper, verifies cited records on the PDF page, files one issue per mismatch, inserts `[@Key, proposed]` for missing citations and drafts cited related-work text, with a report in `notes/`.
- New `tools/base/review.py` helper: `extract`, `resolve` and `search` subcommands print a draft's citations, their resolved sources and candidate papers as JSON.
- Records schema v2: optional `source: si` for supplement values and `figure` for digitised points; `build.py migrate` upgrades existing files.
- Paper supplements: `mistral-ocr.py --si` ingests an SI PDF into the paper's folder as `<folder>.si.lite.md`, rebuilt and checked like the main text, cited as "SI p. N"; `page.py --si` opens SI pages.
- WebPlotDigitizer import: `tools/base/digitise.py` turns JSON or CSV exports into digitised records, with `--snap-x` for nominal x values; `check.py` checks each digitised record against its file.
- New `amount` record type (species + mass, concentration or fraction).
- Chappuis_2024: SI Table S1 (63 reactions) added as verified rate records.
- Gao_2020: Fig. 35 measured amounts (40 points) added as digitised, verified records.

## 0.1.0 (2026-11-24)

- Papers now live in one flat `papers/<folder>/` layout, mirrored in the PDF store; a paper's topic is the `topic:` field of its card.
- `python tools/base/check.py` validates the layout, every card, the page markers and the corrections; a pre-commit hook runs it (`python tools/base/install-hooks.py`).
- `INDEX.md` and `library.bib` are generated from the cards with `python tools/base/build.py index` and `bib`; the check fails when either is stale.
- Every `.lite.md` marks each page with `<!-- page N -->` (the PDF page index), rebuilt with `python tools/base/build.py lite`.
- Confirmed OCR errors go in a paper's `corrections.yaml` and are re-applied on every rebuild; errors in the paper itself go in the card's `## Known issues` section.
- `python tools/base/page.py <Key> <page> [--png]` prints a paper's PDF path for a page and can render the page to a PNG.
- The `ingest-papers` skill takes PDFs dropped loose in `papers/`, picks the topic, stores the PDF and `ocr.json` backup without overwriting, and rebuilds the index, bib and check.
- Task stack: queue self-contained content work as `tasks/*.md` files and run it unattended with `python tools/base/tasks.py run`, one `claude -p` per task on a `batch/<date>` branch, with an OCR page cap and a morning report.
- Guardrails reject a task whose diff leaves its allowed paths or whose done commands or new check errors fail, and file an issue in `issues/`.
- `tasks.py accept` / `reject` merge a batch or cherry-pick single tasks, regenerating `INDEX.md` and `library.bib` on conflict.
- `tasks.py generate` creates tasks from decided issues, loose PDFs and mechanical check failures.
- `check.py` validates task and issue files and gains `--paper FOLDER` and `--new[=REV]`.
- Papers can carry `records.yaml`: rate constants, G-values, beam parameters and findings, each anchored to a PDF page, validated by `check.py`.
- `build.py db` generates `records.sqlite` and a diffable `records.sql` from all records; `build.py migrate` upgrades records to the current schema.
- Synthesis pages (`synthesis/`) answer one research question across papers, with citations to records and pages checked by `check.py`.
- Ingest extracts records for new papers, and `tasks.py backfill` queues record extraction for cited papers that lack them; unattended tasks can never set or change `verified`.
