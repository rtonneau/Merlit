---
name: ingest-papers
description: Convert and index new papers in this knowledge base. Use when PDFs were dropped in UHDR/ or PFAS/, when asked to ingest, convert, or index papers, or to backfill a missing card.md or INDEX.md row.
argument-hint: "[UHDR|PFAS|path/to/file.pdf ...]"
---

# Ingest papers

Turns each loose PDF in a topic folder into a paper folder with a `card.md`, an
`INDEX.md` row and a `library.bib` entry. Layout, citekeys and tags are defined
in `AGENTS.md`; follow them exactly.

Topic folders: `UHDR/`, `PFAS/`. A *loose PDF* is a `*.pdf` sitting directly in
a topic folder (not inside a paper folder). A paper folder *needs backfill* when
it has a `.lite.md` (or `.md`) but no `card.md`.

**Targets** come from the argument (Claude: `$ARGUMENTS`): one or more topic
folders (`UHDR`, `PFAS`) or PDFs inside one. No argument → both topic folders.
Every later step works only on the targets. A target outside `UHDR/` or `PFAS/`
→ stop and ask which topic it belongs to.

## 1. Analyse the job

Run from the knowledge-base root:

```
python -I .claude/skills/ingest-papers/scan.py <targets> [--rate USD_PER_1000_PAGES]
```

It prints a numbered table (topic, PDF, pages, size, estimated USD, note) and
the total. Mistral bills OCR per processed page; the default rate is the
`DEFAULT_RATE` in `scan.py` (taken from https://mistral.ai/pricing/api/). Pass
`--rate` when the user gives another price, and state the rate used.

Also list paper folders in the targets that need backfill (no OCR cost; steps 5–7 only).

Show the user the table as printed, the backfill list, and any notes
(path too long, over 50 MiB, unknown page count). Nothing found → say so and stop.

## 2. Go / no-go

Ask the user (Claude: `AskUserQuestion`) one question with these choices:

- **Go: all**: convert every PDF in the table (give the total pages and USD).
- **Select**: the user names the row numbers to convert (via Other / free text).
- **Backfill only**: no conversion; cards and indexes for the backfill list.
- **No-go**: stop, nothing written.

The selection is final: convert exactly the chosen rows, nothing else. Restate
the chosen rows, pages and USD in one line before running step 3.

## 3. Convert

The converter is this repository's own copy, `tools/ocr/mistral-ocr.py`. Below,
`mistral-ocr` means `python tools/ocr/mistral-ocr.py`, run from the
knowledge-base root; do not use a `mistral-ocr` command found on PATH, which is
the user's general-purpose version and may differ.

The API key stays out of the agent's hands: the script reads it itself
(`mistralkey.py`: `MISTRAL_API_KEY` if set, else the OS keyring entry
service `mistral`, user `api_key`). Run the script as is; leave the key unread
and unprinted. If the key check fails, stop and ask the user to store it
themselves with `python -m keyring set mistral api_key` (hidden prompt).

Convert only the selected rows, passing each PDF by its path:

1. Rows noted "path over 260 chars": `mistral-ocr` cannot open them. Rename the
   file in place to its first ~60 characters (keep `.pdf`); `mistral-ocr`
   renames it to `<Year>_<Author>_<keywords>` afterwards anyway.
2. `mistral-ocr "<pdf>" ["<pdf>" ...] --dry-run`: check the proposed names.
3. `mistral-ocr "<pdf>" ["<pdf>" ...]`: converts, renames, writes `<stem>/`
   with `.lite.md`, `assets/` and `not_to_use/`.
4. Read the final table. Note every failed PDF and its error for the report;
   carry on with the rest.

Done when every selected PDF is either converted or listed as failed.

## 4. Tidy

For each new paper folder: the PDF and the full `<stem>.md` belong in
`<stem>/not_to_use/`. Recent `mistral-ocr` versions put them there; when the
renamed PDF or the full `.md` is still loose, move it there. Leave `.lite.md`
and `assets/` where they are. The only loose PDFs left are the failed ones and
those the user left out of the selection.

## 5. Identify and deduplicate

For each new or backfilled paper, find its DOI: first in `assets/ocr.json` /
the first page of the `.lite.md`, else from Crossref by title
(`https://api.crossref.org/works?query.bibliographic=<title>&rows=3`, accept only
an exact title match). Fetch its BibTeX with
`curl -sL -H "Accept: application/x-bibtex" https://doi.org/<DOI>`.

Search both `INDEX.md` files and `library.bib` for the DOI. Already present →
the PDF is a duplicate: do not write a card, and list both folders in the report
for the user to decide.

Set the citekey to `FirstAuthorFamilyName_Year` (ASCII, accents folded; add `a`,
`b`… when `library.bib` already holds that key). No DOI found → build the
BibTeX entry by hand from the paper's first page and mark `doi: none` in the card.

## 6. Write card.md

Read the whole `.lite.md` (the full `.md` for folders without one). Write
`<paper folder>/card.md`:

```markdown
---
key: Chappuis_2024
title: "<full title>"
authors: [Chappuis F., Tran H. N., …]   # all authors, family name + initials
year: 2024
journal: "<journal or 'arXiv' / 'thesis'>"
doi: 10.1038/s41598-024-76769-0
topic: UHDR                              # primary topic = folder
tags: [flash, radiolysis, geant4-dna]    # from AGENTS.md list only
type: article | review | thesis | preprint | report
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
```

Every number in the card is copied from the text with its units and section.
Tags not yet in the `AGENTS.md` list: add them there first. A paper touching
the other topic gets that topic's tag (`flash` or `pfas`).

Done when every section is filled from the paper itself (write "not reported"
where the paper is silent) and every finding carries a section reference.

## 7. Update INDEX.md and library.bib

Append one row to `<TOPIC>/INDEX.md`, keeping rows sorted by year, then key:

```
| [@Key] | Year | Title | tags | [folder](<folder>/card.md) |
```

When the card carries the other topic's tag, also add the row to the other
topic's `INDEX.md` with the folder link pointing across (`../UHDR/<folder>/card.md`)
and `(→ UHDR)` / `(→ PFAS)` after the title.

Append the BibTeX entry to `library.bib` with its key set to the citekey.

## 8. Report

Print a table: PDF → folder, key, topic, tags, status (converted / backfilled /
duplicate / failed + error / not selected). Add the pages billed: the sum of
`usage_info.pages_processed` in the new `assets/ocr.json` files, next to the
estimate from step 1. Then list OCR caveats found and any new tags added.
