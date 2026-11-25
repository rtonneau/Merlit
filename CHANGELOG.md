# Changelog

All notable changes to this project. Versions follow [semantic versioning](https://semver.org/).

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
