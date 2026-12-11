---
name: ingest-papers
description: Convert and index new papers in this knowledge base. Use when PDFs were dropped loose in papers/, when asked to ingest, convert, or index papers, or to backfill a missing card.md.
argument-hint: "[path/to/file.pdf ...]"
---

# Ingest papers

Turns each loose PDF into a paper folder `papers/<folder>/` with a `card.md`,
and rebuilds `INDEX.md` and `library.bib` from the cards. Layout, citekeys and
tags are defined in `AGENTS.md`; follow them exactly.

A *loose PDF* is a `*.pdf` sitting directly in `papers/` (not inside a paper
folder). A paper folder *needs backfill* when it has a `.lite.md` (or `.md`) but
no `card.md`. The layout is flat: a paper's subject is its Primary tag, the first
entry of the card's `tags:`, not a folder. Cards have no `topic:` field.

**Targets** come from the argument (Claude: `$ARGUMENTS`): one or more PDF
paths. No argument → every loose `papers/*.pdf`. Every later step works only on
the targets.

An *outside PDF* is a target that is not under `papers/` (e.g. in Downloads). The converter
writes its output next to the PDF it is given, so an outside PDF is never converted where it
is: once selected (step 2), it is **copied** (not moved) into `papers/` and the copy is converted
(step 3). The original stays untouched until the user decides, at the very end (step 12),
whether to delete it. Keep the list of outside originals and the name of their copies for that step.

A *supplement* (SI) is a PDF sitting directly in an existing paper folder
(`papers/<folder>/x.pdf`). It is converted into that folder (the SI
shares the paper's folder and key) as `<folder>.si.lite.md` plus
`assets/ocr.si.json`; section "Supplements" below. Only PDFs are converted: for a
supplement in any other format (Excel, Word, ZIP, video, ...) nothing is
converted, and the card says so (section 10).

## 1. Analyse the job

Commands find the Data root from `--data <path>`, else `MERLIT_DATA`, else the User config, never
from the working directory. Run `merlit settings` first and confirm that the Data root it prints is
this folder; otherwise pass `--data <this folder>` to every command or set `MERLIT_DATA`:

```
merlit ingest scan [<pdf> ...] [--rate USD_PER_1000_PAGES]
```

It prints the backfill list, then a numbered table (folder, PDF, pages, size, estimated USD, note) and
the total for the loose papers, then a second table, "Supplements (SI target)", for the PDFs
found inside paper folders, with its own pages, cost and total. The two lists are separate:
a supplement row is never converted as a paper. Mistral bills OCR per processed page; the default rate is the
`--rate` default of `merlit ingest scan --help` (taken from https://mistral.ai/pricing/api/). Pass
`--rate` when the user gives another price, and state the rate used.

The backfill list needs no OCR (steps 4, 6, 7 and 8 only).

Before anything is paid for, the scan checks each loose paper against the base: a
byte-identical PDF in a paper's `not_to_use/`, its first DOI or a card title on page 1, and the other
loose PDFs. A match shows as `DUPLICATE?` in the note column, and the checks that could not
run are listed under the table. It is a likely duplicate, not a proof: an identical file is
certain; for a DOI or title match, read the card and page 1 before saying so.

**Identify every row before anything is paid for.** The scan's checks read the PDF's text layer,
which a scanned or oddly encoded PDF may lack, and they do not search by title words or author.
Converting a paper only to find in step 4 that it was already in the base wastes credits and
leaves a folder to clean up, so run the full duplicate check of step 4 now, on page 1 of each
PDF, at no OCR cost:

1. Read page 1 of the PDF itself (Claude: `Read` with `pages: "1"`; else a text or image render of
   page 1). Note the DOI, the title, the first author and the year.
2. No DOI on page 1 → `merlit crossref search "<title>"` (accept only an exact title match).
3. Search the `doi:` and `title:` lines of `papers/*/card.md` and `library.bib` exactly as step 4
   says (same DOI, or same title by the same first author → duplicate; a preprint, another edition
   or a doubtful match → the user's call).
4. Mark each row: `new`, `DUPLICATE of <folder>` (with the reason) or `doubtful: <why>`. A row
   whose page 1 cannot be read (no text, image only) is marked `not identified`; the converter's
   duplicate guard (step 3) still checks it on pages 1-3 before the full conversion.

Show the user the table as printed, with your identification column added, the backfill list,
and any notes (`DUPLICATE?`, path too long, over 50 MiB, unknown page count), with the
"Not checked" lines. Nothing found → say so and stop.

## 2. Go / no-go

Ask the user (Claude: `AskUserQuestion`) one question with these choices:

- **Go: all**: convert every PDF in the table (give the total pages and USD). Rows
  flagged `DUPLICATE?` by the scan or marked `DUPLICATE of` in step 1 are left out unless the
  user asks for them (give the totals without them).
- **Select**: the user names the row numbers to convert (via Other / free text).
- **Backfill only**: no conversion; cards and indexes for the backfill list.
- **No-go**: stop, nothing written.

The selection is final: convert exactly the chosen rows, nothing else. Restate
the chosen rows, pages and USD in one line before running step 3.

## 3. Convert

The converter is `merlit ocr` (`merlit ocr --help`), run from the
Data root; do not use a `mistral-ocr` command found on PATH, which is
the user's general-purpose version and may differ.

The API key stays out of the agent's hands: the command reads it itself
(`MISTRAL_API_KEY` if set, else the OS keyring entry service `mistral`, user
`api_key`). Run the command as is; leave the key unread and unprinted. If the key
check fails, stop and ask the user to store it themselves with
`python -m keyring set mistral api_key` (hidden prompt; it needs the Python package
`keyring`, `pip install keyring`).

Convert only the selected rows, passing each PDF by its path:

0. Outside PDFs (not under `papers/`): copy each one into `papers/` under its own file name
   (`cp`, never `mv`), and from here on pass the copy's path, never the original's. Copy only the
   selected rows, so no stray copy is left for a row the user left out.
1. Rows noted "path over 260 chars": `merlit ocr` cannot open them. Rename the
   file in place to its first ~60 characters (keep `.pdf`); `merlit ocr`
   renames it to `<Year>_<Author>_<keywords>` afterwards anyway.
2. `merlit ocr "<pdf>" ["<pdf>" ...] --dry-run`: check the proposed names.
3. `merlit ocr "<pdf>" ["<pdf>" ...]`: converts, renames, writes
   `papers/<stem>/` with `<stem>.lite.md` (page markers `<!-- page N -->`),
   `assets/` (incl. `ocr.json`) and `not_to_use/` (the PDF and full `.md`).
4. Read the final table. Note every failed PDF and its error for the report;
   carry on with the rest.

**Duplicate guard.** A full conversion first OCRs pages 1-3 and compares the paper's DOI and
titles with the base. On a match the script stops for that PDF (status `duplicate`, exit
code 3): only those pages are billed, nothing is written and the PDF stays in `papers/`.
List it in the report with the matching card. Pass `--allow-duplicate` only when the user
says to convert it (a row they selected although it was flagged `DUPLICATE?`, or another
edition); never add it on your own judgment.

Done when every selected PDF is either converted, stopped as a duplicate or listed as failed.

## 4. Identify and deduplicate

For a converted paper this repeats the check of step 1 on the OCR text: it confirms the
identification made from page 1 and catches the rows marked `not identified` there. A backfilled
paper had no step 1, so this is its only check.

For each new or backfilled paper, find its DOI: first in `assets/ocr.json` /
the first page of the `.lite.md`, else from Crossref by title with
`merlit crossref search "<title>"` (3 candidates as JSON; accept only
an exact title match). `merlit crossref work <DOI>` gives its
journal, volume, issue, pages, publisher and URL, and
`merlit crossref bibtex <DOI>` its BibTeX; both are only a source
for the card's frontmatter (step 6), never pasted into `library.bib`. The command
is the base's one Crossref client (this machine's Contact e-mail or Metadata Plus
key, backoff, 30-day cache). When it exits 3 the DOI is not on Crossref (a DataCite
DOI): only then ask doi.org, with
`curl -sL -H "Accept: application/x-bibtex" https://doi.org/<DOI>` (headless: WebFetch
on `https://doi.org/<DOI>`, which reads the landing page).

Search the `doi:` lines of `papers/*/card.md` and `library.bib` for the DOI, **and always
their `title:` lines for the title** (ignore case, accents and punctuation; search a few
distinctive title words, then compare): theses, reports and old papers often have no DOI,
and a preprint's DOI differs from the published one. The same DOI, or the same title by the
same first author, means the paper is already present; a likely but doubtful case (another
edition, preprint against published) is the user's decision. A citekey that is already taken
is a reason to compare the two papers before adding a suffix.
Already present → the PDF is a duplicate: move its new folder out of the base,
to `duplicates/<folder>/` in the state folder (outside the Data root and the check), with its PDF
still inside; write no card. List both folders
in the report for the user to decide; delete nothing.

Set the citekey to `FirstAuthorFamilyName_Year` (ASCII, accents folded; add `a`,
`b`… when `library.bib` already holds that key). No DOI found → take title,
authors, journal and year from the paper's first page and mark `doi: none` in
the card.

## 5. Tidy the PDF

Skip duplicates (step 4). For each new paper folder: the full `<stem>.md`
belongs in `not_to_use/` (`merlit ocr` puts it there; move it
when it is still loose). Leave `.lite.md` and `assets/` where they are. The converted PDF
stays in `papers/<folder>/not_to_use/` and `ocr.json` in `assets/`: nothing is moved or
copied elsewhere. The only loose PDFs left in `papers/` are the failed ones and those the
user left out of the selection.

## 6. Write card.md

Read the whole `.lite.md` (the full `.md` for folders without one). Decide the
Primary tag (the paper's subject, the first entry of `tags:`) from the title and
abstract: `flash` for FLASH / ultra-high dose-rate radiotherapy, `pfas` for PFAS
degradation, or the tag that best names another subject (e.g. `geant4-dna` for a
Geant4-DNA method paper). When it is genuinely doubtful, ask the user. Write
`papers/<folder>/card.md`:

```markdown
---
key: Chappuis_2024
title: "<full title>"
authors: [Chappuis F., Tran H. N., …]   # all authors, family name + initials
year: 2024
added: 2026-11-25                        # today's date: when the paper entered the base
journal: "<journal or 'arXiv' / 'thesis'>"
doi: 10.1038/s41598-024-76769-0
tags: [flash, radiolysis, geant4-dna]    # tags.toml only; the first is the Primary tag
type: article | review | thesis | preprint | report
volume: 14                               # optional: volume, number, pages,
pages: "1--12"                          #   publisher, url (from the fetched BibTeX)
---

## One-line summary
<what they did and the headline result, ≤ 2 sentences>

## Key findings
- <finding> (§<section>)

## Methods
<code/toolkit + version, beam/source, geometry, chemistry model, conditions>

## Numbers worth reusing
| Quantity | Value | Conditions | § |
|---|---|---|---|

## Relevance
<to FLASH and/or PFAS work: what this paper is good for, its limits>

## OCR caveats
<garbled equations/tables spotted, or "none spotted">

## Known issues
<errors in the paper itself, as the authors printed it, one per line:
- "<quoted text>" (p. <PDF page>): <why it is wrong>
or "none spotted". Never fix them in the text; OCR errors go in corrections.yaml>
```

Every number in the card is copied from the text with its units and section.
Tags not yet in `tags.toml`: add them there first. A paper touching another
subject gets that subject's tag (e.g. `flash` or `pfas`) after the Primary tag.

Done when every section is filled from the paper itself (write "not reported"
where the paper is silent) and every finding carries a section reference.

## 7. Extract records (unverified)

For each new or backfilled paper, write `papers/<folder>/records.yaml`: the numbers the paper
reports as structured records (schema v2: `AGENTS.md`, section Records). Read the `.lite.md` and the card's "Numbers worth reusing" and
"Key findings", then record:

- every rate constant as a `rate` record (reaction `A + B -> C`, `k`),
- every G-value as a `gvalue` record,
- the beam of each experiment or simulation as a `beam` record,
- the headline results as one-sentence `finding` records.

Each record carries the `id` `<Key>#<type>-<N>` (the card's key), the PDF `page` whose
`<!-- page N -->` marker holds the value, the paper's own units and the conditions it states.
**Never write `verified`**: an extraction from the OCR text is unverified until someone checks it
against the PDF (then `verified: {date, page}` is added by that check, not here). When the OCR of
a value is garbled, leave the record out and list it under the card's `## OCR caveats`. A paper
that reports no extractable numbers gets `schema_version: 2` and `records: []`.

Then rebuild the database (`records.sql` and `records.sqlite`) so
`merlit check` finds it current:

```
merlit build db
```

A synthesis question that needs records for papers already in the base is handled without this
skill: `merlit tasks backfill <synthesis page>` queues one extraction task per
paper that lacks a `records.yaml` (`tasks/README.md`, "Backfilling records").

## 7b. Tag figures

Mark which images of the paper are plots a person could later digitise. You tag; you
never extract data from a figure.

```
merlit figures list <folder>
```

It prints each OCR image (main text and SI): id, page, size, caption and current tag. For each
image, Read `papers/<folder>/assets/<id>` and its caption, then decide:

- Tag a figure with calibrated axes and data marks: a line plot, a scatter plot or a bar chart.
  Not a schematic, photo, map or diagram.
- `--hint` is the record type its y axis could feed (`gvalue`, `rate`, `beam`, `amount`), else `none`.
- `--panels a,c` lists the panels worth digitising when the image holds several plots.

```
merlit figures tag <folder> <id> --name "Fig. 3" --kind line|scatter|bar|other --hint gvalue|rate|beam|amount|none [--panels a,c] [--source si]
```

`<id>` is `img-N` (`si-img-N` for the supplement). The command validates, writes `figures.yaml` and
rebuilds `records.sql` and `records.sqlite` itself; never edit `figures.yaml` by hand. End with
`merlit figures tag <folder> --screened`, also when no figure was tagged: it records that the
paper's figures were looked at (`merlit figures tasks --tag` queues the papers that were not).

## 8. Rebuild INDEX.md and library.bib, then check

`INDEX.md` and `library.bib` are generated from the cards; never edit or append
to them by hand:

```
merlit build index
merlit build bib
merlit build db
merlit check
```

`merlit build bib` writes a new paper's entry from its card (title, authors,
journal, year, doi and the optional volume, number, pages, publisher, url) and
keeps the fields already in `library.bib` that cards lack. Fix every error the check reports (a card
missing a section, a tag not in `tags.toml`, a `.lite.md` without page
markers) and re-run until it prints `OK`.

`merlit build db` runs here, after `bib`, because the authors tables read the cards and library.bib.

## 9. Supplements (SI)

For each selected supplement row (PDF at `papers/<folder>/<x>.pdf`; the folder already has its
card and `<folder>.lite.md`):

1. `merlit ocr --si "<pdf>" --dry-run`, then without `--dry-run` to
   convert. It writes `<folder>.si.lite.md` (page markers = the SI PDF's page index) and
   `assets/ocr.si.json` in that folder; it never renames the folder or touches the main text,
   and moves the PDF to `papers/<folder>/not_to_use/<folder>.si.pdf`. Rebuild for free with
   `--from-json --force`. The text is what `merlit build lite <folder>` rebuilds.
2. Add one line to the card's `## OCR caveats` section: `SI in base: <folder>.si.lite.md
   (page markers are SI PDF pages; cite as SI p. N).`
3. Records drawn from the SI carry `source: si` (`AGENTS.md`, Records).
4. Run step 8 (index, bib, check).

## 10. Supplements that are not PDFs

A non-PDF supplement is never converted (no OCR, nothing stored). Add one line to the card's
`## OCR caveats` section: `SI not in base (<format>).` with the file's format, for example
`SI not in base (xlsx).` Do this for each such file the user names or the paper mentions as
supplementary data held only in that format.

## 11. Report

Print a table (add a Supplements table: SI PDF → folder, pages, status): PDF → folder, key, tags (Primary tag first), records (count), status (converted / backfilled /
duplicate / failed + error / not selected). Add the pages billed: the sum of
`usage_info.pages_processed` in the new `assets/ocr.json` files, plus the pages the converter
reports for each duplicate it stopped, next to the
estimate from step 1. Then list OCR caveats found, any new tags added and the
check result.

## 12. The outside originals

Only when step 3 copied outside PDFs. Each converted copy now sits in
`papers/<folder>/not_to_use/` under a new name, so the original outside the Data root is a
second copy of the same file. Whether to keep it is the user's call, so delete nothing unasked:

1. Confirm the copies: `merlit dedup stored-copies "<original>" ...` names, for each original, the
   paper folder holding a byte-identical PDF. Only an original it lists may be offered for
   deletion; one it does not list (a failed or duplicate row, a copy that was changed) is reported
   and kept.
2. Ask the user (Claude: `AskUserQuestion`) one question that names each original by its full path
   and the paper folder that holds its copy, with the choices **Delete the originals** and
   **Keep them** (with more than one original, let the user pick which via Other / free text).
3. Delete exactly the originals the user chose, then say which were deleted and which kept.

A failed row leaves its copy loose in `papers/`; say so in the report, so the user can retry it or
remove the copy (the original is still where it was).

## Headless (Dashboard)

The Dashboard starts an *Ingest run* (`merlit ingest run <status file>`): one
unattended agent per PDF, given the status file, its entry index and that one PDF, in the Data
root, which the run holds with its lock until the last PDF is done. Nobody can
answer a question. Follow steps 3 to 7b (step 9 for a supplement) for that PDF only, with these
differences:

- **No analysis, no go / no-go** (steps 1, 2): the entry is the user's selection; convert it.
  Never pass `--allow-duplicate`. When the converter exits 3 (duplicate guard), no folder
  exists: run `mark ... --state duplicate --error "duplicate of <folder it names>"` and stop.
- **Report each step** with `merlit ingest mark <status> <index> --step "<what>"`:
  at least `ocr`, `identify`, `card`, `records`, `figures`. Once the folder exists under its final
  name, pass `--folder <folder>` too. On a failure you cannot get past, run
  `mark ... --state failed --error "<one line>"` and stop.
- **Duplicate** (step 4): `merlit ingest duplicate <folder>` moves the new folder
  to `duplicates/` in the state folder; then `mark ... --state duplicate --error "duplicate of <existing folder>"`
  and stop.
- **DOI, BibTeX** (step 4): run `merlit crossref search "<title>"`,
  `merlit crossref work <DOI>` and `merlit crossref bibtex <DOI>` as
  written (the allowed rules); WebFetch reaches only `https://doi.org/<DOI>`, for a DOI the command
  reports not on Crossref (exit 3). curl is not available.
- **Doubtful Primary tag** (step 6): put the more likely tag first, write the card, and file an open
  issue by writing `issues/<YYYY-MM-DD>_<slug>.md` by hand (format: `issues/README.md`,
  `status: open`, `paper: <Key>`), saying which Primary tag was chosen and why it is doubtful.
  The user's ruling can then be a `primary: <tag>` line.
- **A tag not in `tags.toml`**: do not add it (an Ingest run may not edit `tags.toml`); leave it off the
  card and file an open issue the same way, naming the tag and why the paper needs it.
- **Skip `merlit build db` and step 8**: the launcher runs index, bib, db and check once after the
  last PDF. Do run `merlit check` to see your own card's errors and fix them.
- **No outside originals** (step 12): the Dashboard's PDFs are already in `papers/`; never delete a
  file outside the Data root.
- **No report** (step 11): when the card, `records.yaml` and the figure tags (ending in `--screened`) are written, stop; the launcher marks
  the entry `done` when its folder holds a `card.md`.
