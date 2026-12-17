# Research knowledge base

This folder is a **Data root**: a base of scientific papers converted from PDF to Markdown
(Mistral OCR), used to answer questions, write text, extract simulation inputs, and compare
studies. It holds only content; the software that reads and writes it (the `merlit`
command and the Dashboard) lives elsewhere. Work here as a content agent: read the base, write
the files listed in "Writing into the base", and never edit code.

The subjects are the tags of `tags.toml`. The base this file was written for covers two:

- **UHDR**: ultra-high dose rate radiotherapy, the **FLASH** effect (tag `flash`).
- **PFAS**: UHDR / electron-beam degradation of per- and polyfluoroalkyl substances (tag `pfas`).

Other subjects come in as tags (for example `geant4-dna` for Geant4-DNA method papers).

The layout is flat: every paper has one folder, `papers/<folder>/`, whatever its
subject. A paper's subject is its **Primary tag**: the first entry of the `tags:` list
of its `card.md`. Cards have no `topic:` field, and `merlit check` rejects one.
A paper relevant to other subjects carries their tags after the Primary tag; there is
no cross-listing.

## The Data root

- **No git.** The Data root is a plain folder that OneDrive (or another sync tool) shares between
  machines. Never run git here, and never look for history: there is none beyond the sync
  tool's file versions. There is no Publish step either; a file you write is saved as soon as it is written.
- **Where it is.** Every `merlit` command finds the Data root from `--data <path>`, else the
  environment variable `MERLIT_DATA`, else `data_root` of the User config (written by
  `merlit data init` or `merlit settings set-data <path>`). **The working directory is
  ignored**: starting in this folder does not make it the Data root, so a command run here writes
  wherever the User config points. Before you write anything, run `merlit settings` and
  confirm that the Data root it prints is this folder; if it is not, pass `--data <this folder>` to
  every command or set `MERLIT_DATA` to it. `merlit settings` also prints the machine
  settings in use. The marker file `.merlit-data.toml` (`format = 1`) names a folder as a Data root.
- **Per-machine state is not here.** Caches (the Vector cache, the Crossref cache), the digiplot
  Working projects, Ingest run status files, the Selection, duplicates set aside and the Staging
  copies and Change sets of batches live in the machine's state folder, outside the Data root
  (`merlit settings` prints it). Never put such files in the Data root.
- **The lock.** A Batch (`merlit tasks run`) or an Ingest run takes the file `.lock` here, so two
  machines never run one at once. A second start refuses and names the holder. Never create, edit or
  delete `.lock` yourself; `merlit tasks unlock [--force]` removes a stale one, and only the user decides that.
- **Conflict copies.** When two machines edit one file before the sync catches up, OneDrive keeps
  both: `<stem>-<MACHINE>[-N].<ext>` next to `<stem>.<ext>`. `merlit check` reports every such copy
  whose `<MACHINE>` is this machine or a machine with an `env/<MACHINE>/` folder as an error. Do not merge or delete one yourself: tell the user, or file an issue.
- **Template files.** `AGENTS.md`, `CLAUDE.md`, `.merlit-data.toml`, `tasks/README.md`, `issues/README.md`,
  `synthesis/README.md` and `.claude/skills/*/SKILL.md` come from the software and are rewritten by
  `merlit data update`. Do not edit them: a change made here is lost at the next update.
  File an issue for a rule that needs changing.

## Layout

```
.merlit-data.toml             the marker of a Data root (format = 1)
AGENTS.md, CLAUDE.md          these instructions (template files)
.claude/skills/               the skills ingest-papers and review-draft (template files)
.lock                         present only while a Batch or an Ingest run holds the Data root
INDEX.md                      one row per paper; start every search here
papers/
  <Year>_<Author>_<keywords>/   one folder per paper
    card.md                   summary card (frontmatter incl. `tags:`, Primary tag first, and `added:`, the date it entered the base, findings, methods, numbers, known issues)
    <stem>.lite.md            the paper's body text: the file to read
    <folder>.si.lite.md       optional: the paper's supplement (SI) text, with its own page markers
    corrections.yaml          optional: confirmed OCR errors (main text and SI), re-applied on every rebuild
    records.yaml              optional: the paper's numbers as page-anchored records (see Records)
    figures.yaml              optional: the Figure list, the OCR images tagged as digitisable plots and their Digitisations (see Figures)
    digitised/                optional: the Exports (<figure>.json or .csv) behind the digitised records, with digiplot's Overlay, figure.json and crop (see Records)
    assets/                   figures (img-*.jpeg), references.md, references.bib, ocr.json (ocr.si.json for the SI)
    not_to_use/               full .md: open only to verify (the PDFs, main and SI, are here too)
notes/                        dated drafts and comparisons written by agents
synthesis/                    living pages, one per research question (see Synthesis pages)
tasks/                        agent task files (frontmatter + prompt); format in tasks/README.md
issues/                       problems agents file for the user to rule on; format in issues/README.md
eval/                         optional: semantic-questions.yaml, the questions `merlit semantic-eval` scores
env/<MACHINE>/settings.toml   the machine settings of each desktop (see The `merlit` command)
tags.toml                     the tag list (see Tags)
library.bib                   BibTeX of the papers in this base, one entry per paper
authors.toml                  author details: full name, ORCID, affiliation, e-mail (see Authors)
references.bib                optional: the works the user cites that have no paper here (see Listed references)
styles/                       optional: the citation styles (CSL files) the user added for Word documents (see Listed references)
collections.toml              optional: the user's collections of papers (see Collections)
records.sqlite                all records.yaml as a SQLite database (generated, binary)
records.sql                   the same database as sorted SQL text (generated)
```

`merlit check` validates this layout, every card and every synthesis page (`--paper <folder|Key>`
keeps one paper's errors, `--added-since YYYY-MM-DD` those of the papers whose card `added:` is on or after the date, `--json`
prints each error with its paper and kind). It also reports an OneDrive conflict copy (`<stem>-<NAME>[-N].<ext>`
next to `<stem>.<ext>`). The check reads only the Data root, never a PDF.

## The `merlit` command

`merlit` is the one command that reads and writes the base. Its commands:
`merlit settings` (print the User config, the Data root, the state folder and the machine settings; `settings set-data <path>` names the Data root),
`merlit data init|update` (create a Data root, or refresh its template files),
`merlit issue file` (file an open issue, see Issues), `merlit page` (a PDF page, see Reading a question),
`merlit review extract|resolve|search` (the draft-review helper, see Reviewing a draft),
`merlit dedup records|match-text|match-identity|stored-copies` (the duplicate checks, answering JSON),
`merlit ocr`, `merlit trim-md` and `merlit ingest scan|new|run|mark|duplicate` (the converter and the ingest, see Adding papers),
`merlit build db|migrate` (the records database and the `records.yaml` schema upgrades, see Records),
`merlit build index|bib` (`INDEX.md` and `library.bib` from the cards, see Writing into the base),
`merlit build lite` (a paper's `.lite.md` from its OCR response and `corrections.yaml`, see Page markers and Writing into the base),
`merlit authors fetch|dump|validate` (see Authors), `merlit digitise` (see Records),
`merlit figures list|tag|prepare|open|import|tasks` (the digiplot link, see Figures),
`merlit records validate|parse` (a `records.yaml` checked, or read as JSON; see Records),
`merlit check` (the base check, see Layout),
`merlit tasks list|generate|backfill|run|accept|reject|unlock` (the task runner and its batches, see `tasks/README.md`),
`merlit embed [--full]`, `merlit semantic <query> [--hybrid]` and `merlit related <Key>` (Semantic search, see Reading a question),
`merlit apikeys`, `merlit crossref` and `merlit openalex` (outside services, see Authors),
and `merlit mcp` (the Dashboard link's MCP server, see Dashboard link). `merlit <command> --help` gives the options of each.

Commands take the Data root as described in "The Data root". A caller that cannot find the command stops with an
error that names the install step (see the software's README).

A batch (`merlit tasks run`) gives its agents and `done` commands its own binary, as `$MERLIT_BIN`
and first on `PATH`, and works in a Staging copy of the Data root (a copy without the PDFs and the
`ocr.json` files): their working directory and `$MERLIT_DATA` are that copy, and
`$MERLIT_SOURCE_DATA` is the Data root it was made from, where `page`, `build lite`, `figures
prepare` and the correction check of `check` read a PDF or an `ocr.json` the copy lacks (never writing
there). Each task ends in a Change set, accepted or rejected with `tasks accept|reject` or in the
Dashboard's Batch review (see `tasks/README.md`).

The **machine settings** are `env/<MACHINE>/settings.toml` (MACHINE = the computer name upper-cased,
`$env:COMPUTERNAME`; one file per desktop): the PdfCraft and digiplot executable paths, the default OCR cap and the
Contact e-mail for Crossref. Edit it in the Dashboard's Settings view or by hand; tools read it through the
command, never from an environment variable.

## Page markers

Every `.lite.md` opens each page's text with a marker line:

```
<!-- page 7 -->
```

`N` is the **PDF page index**: the page's 1-based position in the PDF file, as
opposed to the page number printed in the journal (so `<!-- page 1 -->` is the
PDF's first page, whatever its printed number). Markers are HTML comments, so
they stay invisible when the Markdown is rendered, and grep finds one with
`grep -n '^<!-- page' <file>`. They strictly increase down a file; a gap means
the page held only furniture or was cut as back matter. A page's text runs from
its marker to the next one; a marker with no text after it (followed directly
by the next marker, or at the end of the file) is a page whose text was all cut
as back matter. Cite a page as
"PDF p. N". `merlit check` fails when a `.lite.md` has no marker, a
malformed one, or markers that do not strictly increase.

A paper's supplement (SI) is a second text in the same folder, `<folder>.si.lite.md`,
with its own markers: `N` is then the page index in the **SI PDF**, not the main PDF
(the SI shares the paper's folder and key). The same rules and the same
check apply to it. Cite an SI page as "SI p. N". A paper with no SI has no such file.

Markers are part of the generated text: rebuild them with
`merlit build lite <folder>` (or `--all`), which re-runs the converter's own pipeline on
`assets/ocr.json` (`assets/ocr.si.json` for the SI), then applies the paper's `corrections.yaml`.
It writes a paper only when the rebuilt text equals the current one apart from the markers and the
corrections, and reports the difference otherwise. When the paper has a supplement,
the same run rebuilds `<folder>.si.lite.md` from `assets/ocr.si.json` with the
corrections marked `source: si`, and reports it on its own line (`<folder> (SI)`).

## PDFs

PDFs and `ocr.json` live in the paper folder: `papers/<folder>/not_to_use/<stem>.pdf`
(`<stem>.si.pdf` for the supplement) and `papers/<folder>/assets/ocr.json` (`ocr.si.json`).
There is no separate PDF folder or store. A conversion leaves the PDF where it
puts it, in `not_to_use/`. A new PDF waits loose in `papers/` until it is converted.

## Reading a question

Read in this order, stopping when the question is answered:

1. `INDEX.md`: pick candidate papers by title and tags (the first tag is the paper's subject).
   When the right terms are unknown, also run `merlit semantic "<question>"` (add
   `--hybrid` to mix in term matching; MCP: `search_semantic`, `search_hybrid`) or
   `merlit related <Key>` (MCP: `find_related`) for candidate papers and passages.
2. Their `card.md`: confirm relevance, locate the section that holds the answer.
3. The `.lite.md`, at that section. Grep across `papers/*/*.lite.md` for terms the
   cards do not cover (a species, a rate constant, a dose-per-pulse value). A semantic
   passage hit names its page (`[@Key, PDF p. N]`): read that page in the `.lite.md` before
   citing it; a passage is a lead, not a source.

   Semantic search runs the Hugging Face model `BAAI/bge-small-en-v1.5` in
   the `merlit` binary (candle). Its vectors (several per card: the title with summary and tags, then one per Key finding, a paper ranking by 0.7 times
   its head vector's similarity plus 0.3 times its best finding's;
   one per ~200-word window of each page) live in the Vector cache `cache/semantic/vectors.sqlite` of the state folder,
   refreshed incrementally before each query; the first build of a machine is
   `merlit embed` (about 10 minutes on CPU). The top 30 papers are then reordered by a cross-encoder
   (`cross-encoder/ms-marco-MiniLM-L-6-v2`, fused with the earlier order by reciprocal rank fusion): on by default,
   about 2.5 s per query on CPU against about 40 ms without; `--no-rerank` (MCP: `rerank: false`) turns it off,
   `related` is never reranked. `merlit semantic-eval [--hybrid] [--json]` scores both orders on
   `eval/semantic-questions.yaml` (recall@5, recall@10, MRR).
4. The PDF, only to verify an OCR-garbled equation, table or figure value. It is in
   the paper folder: `papers/<folder>/not_to_use/<stem>.pdf`.
   `merlit page <Key> <page> [--png]` prints that path and the PDF page
   index (1-based, as in the page markers); `--png` also renders the page to a PNG in the
   OS temp directory and prints its path (rendered by the command itself, pure Rust).
   For the supplement, the file is `not_to_use/<stem>.si.pdf` and the command takes
   `--si` (`merlit page <Key> <page> --si`): the page is then an SI PDF page index, as in
   the markers of `<folder>.si.lite.md`.

`assets/references.md` / `references.bib` hold a paper's *cited* works (its
bibliography), not the paper itself; use them to follow a citation trail.

## Dashboard link

When the user asks about what is on their screen, to be shown something in the Dashboard, or
for a Dashboard action, use the Dashboard's MCP tools (`merlit mcp`; server
`merlit` in mcp-hub) and start with `link_status`; otherwise read the files as above.
Writes over the link follow the same rules as editing files (Writing into the base, Records,
Issues, Tags, Collections, Authors). Some apply at once, so make them only when the task calls for them; the
server rebuilds the generated files. A `confirm_*` tool only asks: nothing
runs until the user clicks in the tab, so read `confirm_outcome` before saying it was done.
Never get around a refusal or a pause by calling the Dashboard's API or doing the action
another way. The Dashboard's own documentation is in the software repository.

## Citing

- Cite every claim as `[@Key]` with the file and section, e.g.
  `[@Chappuis_2024] (papers/2024_Chappuis_…/…lite.md, §Results)`. A value from the
  supplement names `<folder>.si.lite.md` and is cited as "SI p. N" (in a synthesis page:
  `[@Key, SI p. N]`), never as "PDF p. N".
- `Key` is `FirstAuthorFamilyName_Year` (suffix `a`, `b` on collision), the same
  shape Crossref gives in `references.bib`, so keys line up across papers. The
  key lives in the paper's `card.md` frontmatter and in `library.bib`.
- Copy numbers exactly, with units and conditions (dose, dose-per-pulse, pulse
  length, O₂ level, pH). When OCR has mangled an equation or value, say so and
  check the PDF.
- Mark what is the paper's claim, what is your inference, and what the base does
  not contain. Answers in English.

## Writing into the base

Agents write only these: `card.md` (including its `## Known issues` section),
a paper's `corrections.yaml` and `records.yaml`, its `figures.yaml` (only through
`merlit figures tag` and `merlit figures import`, see Figures), its `digitised/` folder (only through
`merlit figures import` or `merlit digitise`, see Records), `authors.toml` (see Authors), `collections.toml` (only
when the user asks, see Collections), `notes/`, `synthesis/` pages and new files in `issues/` and `tasks/` (see their READMEs).
`INDEX.md` and `library.bib` are generated from the cards: never edit them by
hand. After changing a card, run `merlit build index` and
`merlit build bib`; `merlit check` fails when either
file differs from a fresh build. `merlit build bib` keeps the fields already in
`library.bib` that cards lack (full author names, volume, pages, url, ...). A
new paper's entry comes from its card alone, so put `volume`, `number`, `pages`,
`publisher` and `url` in the card's frontmatter when they are known.

Converted text (`*.md`, `*.lite.md`) and `assets/` (including `ocr.json` and `ocr.si.json`) are never
edited by hand. A `.lite.md` (and the `.si.lite.md`) changes only through
`merlit build lite`, which re-applies the paper's `corrections.yaml`.

- **OCR error** (the PDF says one thing, the text another): once confirmed against
  the PDF, record it in the paper's `corrections.yaml` as `wrong`, `right` and the
  PDF `page`, then rebuild. An error in the supplement text goes in the same file with
  `source: si` (its `page` is an SI PDF page index); without `source` an entry is for the
  main text. The file is a YAML list (a strict subset: plain, 'single-quoted' or "double-quoted" text):

  ```
  - wrong: "Body tcxt of"
    right: "Body text of"
    page: 2
    source: si        # optional: main (default) or si
  ```

  A `wrong` text not found on its page, or found more than once there (lengthen it with
  context until it matches once), makes `merlit build lite` fail; `merlit check` reports
  the same when the paper has its `assets/ocr.json` (`ocr.si.json` for an SI entry; inside a Batch's
  Staging copy it reads the one of `$MERLIT_SOURCE_DATA`); without one it runs a heuristic on
  the text that cannot see ambiguity.
  Write the text in single quotes when it holds a backslash or LaTeX
  (`'\alpha'`): in double quotes `"\t"` becomes a TAB and `"\n"` a line break. A
  literal tab is an error, and `right` may not contain a `<!-- page N -->` line.
  New entries may go anywhere in the list; an entry applies to the text the
  entries before it produced.
- **Retracting or editing a correction** (remove an entry, fix a typo in `right`):
  change `corrections.yaml`, then run `merlit build lite --force
  <folder>`. Without `--force` the rebuild refuses, because the text no longer
  matches the corrections it was built with. `--force` prints the diff first;
  read it, it must show only that correction.
- **Error in the paper itself** (the authors printed it): never fix it, in the text
  or in `corrections.yaml`. Flag it in the card's `## Known issues` section: the
  quoted text, the PDF page, and why it is wrong. Cite it with that caveat.

`notes/` file names: `YYYY-MM-DD_<tag>_<subject>.md` (`<tag>` a tag of `tags.toml`, e.g. `flash`), each citing with `[@Key]`.

The one other file an agent edits is a draft under review (`/review-draft`): it may insert `[@Key, proposed]` there and nothing else.

## Synthesis pages

`synthesis/<tag>_<question-slug>.md` (`<tag>` a tag of `tags.toml`) answers one research question across papers and is
updated as the base grows (`notes/` keeps dated drafts). Agents write it; format, citation
forms and rules are in `synthesis/README.md`. In short, cite with `[@Key#type-N]` (a record),
`[@Key, PDF p. N]` (the paper's text) or `[@Key, card]`; a record without `verified` must be
cited as `[@Key#type-N, unverified]` so the mark is visible where the number is used. Cite only
what the base contains. `merlit check` fails on a citation to a missing record or page, or on a
missing or wrong unverified mark. When a paper or record changes, update the pages citing it.

## Reviewing a draft

`/review-draft <path.md>` (`.claude/skills/review-draft/SKILL.md`) checks any Markdown draft against the
base. It resolves each `[@...]` citation with `merlit review resolve|search`, judges the
claim against its source, files one open issue per mismatch, sets `verified` on a record only after
reading the PDF page render (then `merlit build db`), and writes a report to
`notes/YYYY-MM-DD_<tag>_review-<draft-stem>.md` with a cited related-work draft.
For a sentence that needs a source it inserts `[@Key, proposed]` (or `[@Key#type-N, proposed]`) into the
draft. `, proposed` is a suggestion, not a citation: the user accepts it by deleting `, proposed`, and
`merlit check` rejects it in `synthesis/` pages until then.

## Records

`papers/<folder>/records.yaml` holds the numbers a paper reports as structured records, so
they can be queried and traced to a PDF page. Schema v2, a strict YAML subset. Layout of a file
(comments with `#`, blank lines are free):

```yaml
schema_version: 2
records:
  - id: Chappuis_2024#rate-1
    type: rate
    page: 5                                  # PDF page index, as in <!-- page N -->
    source: main                             # optional: main (default) | si
    reaction: "e-aq + O2 -> O2.-"
    k: {value: 1.9e10, unit: "M-1 s-1"}
    o2: {value: 21, unit: "%"}               # optional condition
    verified: {date: 2026-11-24, page: 5}    # optional; only after a PDF check, never in a batch (see below)
    note: "measured at 25 C"                 # optional
```

`records: []` is a valid empty list. Every record is one `- ` item whose `key: value` lines follow at any
deeper indent; nothing nests deeper than one flow map, `{value: 2, unit: Gy}`. A value is a number, a plain,
'single-quoted' or "double-quoted" string, or a one-level flow map of those. In double quotes a backslash
starts an escape (`"\n"`, `"\u00b5"`), so write backslashes and LaTeX in single quotes, where a quote is
doubled (`''`). Quote any text that starts with one of ``|>[{&*!%@`` or a backtick, holds `: ` or ` #`, or would
read as a number (a unit `"1"`). Anything else (block maps, anchors, multi-line strings, tabs) is an error with
its line number.

A **quantity** is `{value: <number>, unit: <string>}`, in the paper's own units: no conversion, no qualifier in
`value` (put "<" or a range in `note`). Value and unit are both required. A dimensionless unit is written `""`
for a ratio, and `pH` for pH.

Fields per type (X = required, o = optional; every quantity is a `{value, unit}`), besides the common fields
(`id`, `type`, `page`, optional `source`, `figure`, `verified`, `note`):

| type | | field | what |
|---|---|---|---|
| rate | X | `reaction` | string `A + B -> C`: species separated by ` + `, one ` -> `, at least one species on each side (a coefficient stays in the species text: `2 OH -> H2O2`) |
| | X | `k` | quantity: the rate constant, e.g. `{value: 1.9e10, unit: "M-1 s-1"}` |
| gvalue | X | `species` | string: the species the yield is of |
| | X | `g` | quantity: the G-value, e.g. `{value: 2.7, unit: "molecules/100 eV"}` |
| beam | X | `particle` | string, e.g. electron, proton |
| | o | `energy` | quantity |
| amount | X | `species` | string: the compound or species measured |
| | X | `amount` | quantity: how much of it, a mass, concentration or fraction in the paper's unit (`"ng"`, `"mg/L"`, `"M"`, `"%"`), e.g. a point of a decay curve |
| finding | X | `statement` | string: the paper's claim, one sentence |

**Conditions** are optional on every type, each a quantity written as a top-level key of the record (no other
key is accepted): `dose`, `dose_rate`, `dpp` (dose per pulse), `pulse_length`, `frequency` (repetition
frequency), `o2`, `ph`, `temperature`, `time` (after the pulse or after the start of irradiation, when the
value holds).

The rules in detail:

- Top level: `schema_version: 2` and `records:` (a list). A v1 file is refused; `merlit build migrate`
  upgrades every `records.yaml` to the current version (and rewrites it canonically: comments are lost).
- Five types: `rate` (reaction `A + B -> C` + rate constant `k`), `gvalue` (species + `g`),
  `beam` (particle, optional `energy`), `amount` (species + `amount`: a mass, concentration or
  fraction, e.g. a point of a decay curve), `finding` (one-sentence statement).
- Every record has `id: <Key>#<type>-<N>` (e.g. `Chappuis_2024#rate-3`; Key = the card
  key, N counts per paper and type), `type`, and a required `page` (PDF page index, an integer >= 1: the
  `.lite.md` must have that `<!-- page N -->` marker; `N` in the id is a positive integer without leading zeros).
- Optional `source: main | si` (default `main`): `si` says the value is in the paper's supplement, so
  `page` is a page of the SI text. Optional `figure: {name: "Fig. 35", file: "fig-35.json"}` marks a
  digitised record: one point read off a curve of that figure, `file` the name of a .json or .csv file in the
  paper's `digitised/` folder; the x value goes in a condition (`dose`, `time`, `dpp`, ...), the
  read-off uncertainty in `note`.
- Digitised records come from digiplot (see Figures: `merlit figures import`) or, the older route,
  from WebPlotDigitizer: the user digitises a curve in WebPlotDigitizer and exports the project as JSON
  (File > Export JSON, with the axes calibrated; preferred) or the datasets as CSV (then also keep the WPD
  project file, the calibration evidence, next to it). `merlit digitise <folder> <figure.json|.csv> --page N
  --type gvalue|rate|beam|amount --x <condition> --x-unit U --y-unit U [--figure "Fig. 35"] [--source si] [--dataset NAME]
  [--species|--reaction|--particle TEXT] [--note TEXT] [--snap-x X]...` copies the export to `papers/<folder>/digitised/<figure>.json|.csv`
  (never edited by hand) and appends one record per curve point (next free IDs, `figure`, x in the
  named condition, y in the type's quantity, no `verified`); it refuses a file without axis calibration, repeating
  an import adds nothing, and `--snap-x 0` records at 0 a point the calibration put
  near it (within 1 % of the x range, noted in `note`). `merlit check` fails a
  digitised record whose file is missing under `digitised/` or holds no point with the record's value and x
  condition (relative tolerance 1e-6 on the value; x the same or within 1 % of the file's x range). For a digitised record `verified` means
  a human compared the WPD calibration overlay (axis points, then the curve) with the figure on the PDF page
  and found them to agree, within the read-off uncertainty stated in `note`; the importer never sets it, and an
  agent never sets it from the JSON alone.
- A quantity is `{value: <number>, unit: <text>}` in the paper's own units, no conversion.
  Optional conditions, each a quantity: `dose`, `dose_rate`, `dpp`, `pulse_length`,
  `frequency`, `o2`, `ph`, `temperature`, `time`. A qualifier or range goes in `note`.
- `verified: {date: YYYY-MM-DD, page: N}` is set only after the value was checked against
  the PDF; absent means an unverified OCR extraction. Never set it from the OCR text alone.
  A batch task never sets or changes it: the guardrail fails the task that does.
- An ID is never reused: a retired record keeps its number, a new one takes the next.
  `merlit check` cannot see history, so keep to this when editing; it only rejects duplicates
  and malformed records.
- A value the authors printed wrong is recorded as printed and flagged in `note` and the
  card's `## Known issues`, as for any paper error.

`merlit check` validates every `records.yaml` (schema, version, IDs, pages) and every `figures.yaml`;
`merlit records validate <path>` checks one file alone (schema and IDs, not pages).

`records.sqlite` and `records.sql` at the root of the Data root are generated from all the
`records.yaml` files: never edit them by hand. After changing a `records.yaml`, run
`merlit build db`. Tables: `records` (one row per record:
`id`, `paper` = card key, `type`, `num`, `page`, `source` (`main` or `si`), `figure_name` and
`figure_file` (NULL unless digitised), the type's text field (`reaction`, `species`,
`particle` or `statement`), `verified_date`, `verified_page`, `note`), `quantities` (the
`k`, `g`, `energy`, `amount` of a record: `record_id`, `name`, `value`, `unit`) and `conditions` (the
condition quantities, same columns). Two more tables come from the cards, not from the records:
`authors` (`name` = an author as the card writes it, "Surname I.", trimmed and with inner whitespace
collapsed, variants never merged; `full_name` = the `full_name` of its `authors.toml` entry when set, else the
library.bib name "Surname, Given" when the bib author at the same position has the card author's surname, else
NULL; when two papers give different full names the longest wins, then the alphabetically first; `orcid`,
`affiliation`, `email` = the `authors.toml` values, else NULL) and `paper_authors` (`paper` = card key, `author`, `position`,
1-based, card order). Two more tables come from each paper's `figures.yaml` (its Figure list): `figures` (one row per
figure: `paper`, `id`, `source`, `page`, `name`, `kind`, `panels` = the panel names joined by `, `, `hint`, `screened` =
the list's `screened` date or NULL) and `digitisations` (one row per `digitised` block: `paper`, `figure_id`, `position` =
1-based block order, `panel`, `export`, `method`, `by`, `tool`, `date`, `x_quantity`, `x_unit`, `y_quantity`, `y_unit`,
`note`, `verified_date` = the block's `verified`); an invalid `figures.yaml` stops `build db`. Because `build db` also reads the cards and library.bib, re-run it after a card's
authors change, after `merlit build bib`, after an `authors.toml` change or after a `figures.yaml` change. Rows are sorted by paper, type, number (authors by name,
paper_authors by paper, position; figures by paper, id; digitisations by paper, figure_id, position); there are no
timestamps, so two runs write the same bytes. Query
the database with, for example,
`sqlite3 records.sqlite "SELECT r.id, q.value, q.unit FROM records r JOIN quantities q ON q.record_id = r.id WHERE r.reaction LIKE '%O2%'"`.
The papers of an author: `sqlite3 records.sqlite "SELECT p.paper, p.position FROM paper_authors p WHERE p.author = 'Cui J.'"`.
`merlit check` fails when `records.sql` differs from a fresh dump, or when the content of
`records.sqlite` does (its header bytes depend on the SQLite version, so it is compared through
the same dump, not byte for byte).

## Figures

`papers/<folder>/figures.yaml`, the paper's Figure list, names the OCR images (`assets/img-N.jpeg`,
`si-img-N.jpeg` for the supplement) that are digitisable plots, and holds one `digitised` block per Digitisation of
each. Agents change it only with these commands, which validate, write and rebuild `records.sql` and `records.sqlite`:

- `merlit figures list <folder|Key>`: the paper's images with page, size, caption and current tag. Look at each
  image (and its caption) before tagging.
- `merlit figures tag <paper> <id> --name "Fig. 3" --kind line|scatter|bar|other --hint gvalue|rate|beam|amount|none
  [--panels a,b] [--source si]`: tag a quantitative plot (calibrated axes, data marks); `--hint` is the record type its
  y axis could feed. `merlit figures tag <paper> --screened` records that every figure of the paper was looked at
  (also when none is tagged).
- `merlit figures prepare <paper> [<id>...]`: the Working project `digiplot/<folder>.digiplot/` in the state folder,
  one digiplot Figure per tagged image or panel: a 300 dpi crop of the PDF page, metadata pre-filled.
  `merlit figures open` also starts the digiplot window on it (`digiplot_exe` of the machine settings).
- Digitise in digiplot: the user in its window, or an agent through digiplot-mcp in Headless mode on the Working
  project (`open_project`, `list_figures`, then per Figure, always passing `figure`: `view`, `detect_axes`,
  `set_calibration`, `image_colours`, `add_dataset`, `auto_trace` or markers, `set_metadata` with `x_condition`,
  `x_unit`, `y_unit`, `note`; the digiplot repository's `docs/mcp.md`). The dataset names become the records' text
  field (species, reaction, particle).
- `merlit figures import <paper> <id> [--panel P] --method auto|manual [--by WHO]`: makes the Export and Overlay
  from the saved Figure and stores them, with its figure.json and crop, in `digitised/`; appends the points as unverified records when the metadata names a record type,
  and writes the `digitised` block. Check the Overlay (`digitised/<export>.overlay.png`) against the crop yourself.
- `merlit figures tasks --tag|--digitise`: queue the tagging or digitising of many papers as tasks (`tasks/README.md`).

`verified` on a Digitisation and its records is set only by the user, with **Mark verified** in the Dashboard's Figures
tab after comparing the Overlay with the PDF page; an agent never sets it. A digitised record that no block lists (an
older `merlit digitise` import) stays valid; `figures import` never adopts it.

## Adding papers

New PDFs are dropped loose directly in `papers/` (there are no topic folders), by hand or with the
Dashboard's upload. To convert and index them, follow `.claude/skills/ingest-papers/SKILL.md`
(Claude: `/ingest-papers [path/to/file.pdf ...]`; default: every loose
`papers/*.pdf`). The skill converts each PDF to `papers/<folder>/`, leaves the
PDF in `not_to_use/`, writes the `card.md`
(tags ordered with the Primary tag first, decided from the title and abstract), runs `merlit build index` and
`merlit build bib`, and ends with `merlit check`.
Conversion costs Mistral credits, so run it only when the user asks for ingestion.
Crossref lookups (a DOI from a title, a DOI's metadata or BibTeX) go through
`merlit crossref search|work|bibtex`, never WebFetch or curl to api.crossref.org;
doi.org is asked only for a DOI the command reports not on Crossref (exit 3).

Conversion commands (`merlit ocr --help`):

- `merlit ocr <pdf> ...`:
  PDF → paper folder (`.lite.md` with page markers, `assets/`, `not_to_use/`),
  renamed `<Year>_<Author>_<keywords>`. Run `--dry-run` first. `--from-json --force
  --no-rename` rebuilds a folder from its `assets/ocr.json` with no new OCR; the folder
  it replaces is kept as `<folder>.bak.<stamp>`, and the new one holds only the generated
  files (no card, records or corrections). `--si` converts a supplement into its paper's
  folder. The PDF stays in the paper's `not_to_use/`.
- `merlit build lite <folder>` is how a `.lite.md` is rebuilt in this
  base (from `assets/ocr.json`, with page markers and the paper's `corrections.yaml`).
- `merlit trim-md <file.md> ...` is a standalone helper, not part of the ingest: it trims an
  existing `.md` and writes `<name>_lite.md` without page markers; do not use its output as a paper's `.lite.md`.
- `merlit ingest scan` lists the PDFs to ingest (pages, cost, duplicate checks);
  `merlit ingest new|run|mark|duplicate` are the Dashboard's Ingest runs and the steps
  their agents report (the skill's Headless section). An Ingest run takes the Data root lock.

## Issues

When an agent finds a problem it must not settle itself (an error in the paper,
a doubtful correction), it files an issue in `issues/` with `merlit issue file`
(`--paper`, `--title`, `--body` or `--body-file -`; see `issues/README.md`), always with status `open`. Only the user sets
`decided`; an agent never does. Over the Dashboard link an agent may draft a Ruling
as a Confirm request: the user may confirm it in the Dashboard, editing it first if
they wish, and only that click marks the issue `decided`. Format: `issues/README.md`.

## Searching many papers

For a question spanning many papers, delegate the search to a subagent when your
tool offers one (Claude: Explore): have it scan the INDEX files, cards and
`.lite.md` files and return a list of `[@Key]` + section, not file contents.

## Simulation inputs

When extracting reaction schemes, rate constants, G-values or beam parameters
for a simulation: copy the table verbatim with its `[@Key]` and section, keep
the paper's units, and note the conditions it applies to. Before such values go
into Geant4-DNA code, check them against the Geant4 source; papers often quote
rate constants from different compilations. This folder is not a Geant4 project:
the rules of the simulation project apply only once extracted values go into its code.

## Tags

The tag list is `tags.toml` (a `[tags]` table, `name = "description"`). Use only
tags from it in cards and `INDEX.md`; add a new tag there (by hand or in the
Dashboard Tags view) before using it. The order of a card's `tags:` matters only for the
first one, the Primary tag (the paper's subject); the Dashboard card editor sets it with ★
and keeps the other tags sorted. A new subject is a new tag: no code change is needed.

## Collections

`collections.toml` at the root of the Data root holds the user's **collections**: named groups of papers,
made in the Dashboard. It refers to papers and never holds them: a paper can be in several, and
removing a collection removes no paper. There is no file until the user makes the first one. One
`[[collections]]` table per collection; those with the same parent are in the user's order:

```toml
[[collections]]
id = "c1"                                  # never changes, unique in the file
name = "Oxygen depletion"
papers = ["<folder>", "<folder>"]          # hand-picked: paper folders of papers/, not keys

[[collections]]
id = "c2"
name = "Recent models"
parent = "c1"                              # optional: the id of the hand-picked collection it is in
filters = { tag = "flash", year = 2025 }   # smart: every paper that matches all that are set
```

- A collection has either `papers` or `filters`. A hand-picked one also shows the papers of the
  hand-picked collections inside it. A smart one takes `tag`, `author` (as the cards write it), `year` and
  `text` (found, ignoring case, in the key, title, folder, tags or authors); inside another collection it matches
  only the papers of that one, and it contains no collection.
- Read the file when the user names a collection ("the papers of my Oxygen depletion collection").
  **Edit it only when the user asks for that change**, never as a side effect of other work such as an
  ingest. The Dashboard rewrites the file at each edit, so comments in it are lost.
- `merlit check` fails on a file that does not parse, a field it does not know, an id used twice, a
  parent that is missing, smart or inside its own child, and a collection with both `papers` and `filters` or
  neither. A paper folder that does not exist is only a warning.

## Listed references

`references.bib` at the root of the Data root holds the user's **Listed references**: the works they cite in Word documents
that have no paper in this base. `styles/` holds the citation styles (`.csl` files) they added. Both are made in the
Dashboard or in Merlit's pane in Word, and neither is there until the first one is added.

- Both are the user's: read them when it helps, never edit them. If an entry is wrong, tell the user.
- A Listed reference is no source: there is no text of it here. Never cite one as `[@Key]`, and never copy
  one into `library.bib`. This file is not the `assets/references.bib` of a paper, which is that paper's own bibliography.
- `merlit check` fails when the file cannot be read, or a key is used twice or is also the key of a card. A Listed
  reference with the DOI of a paper is only a warning: the paper is cited in its place, and the user can remove the entry.

## Authors

`authors.toml` at the root of the Data root holds what the base knows about an author beyond the
cards: one `["Surname I."]` table per author, keyed by the name exactly as the cards
write it, with optional `full_name`, `orcid`, `orcid_source`, `affiliation`, `affiliation_source`
and `email`. A source is `crossref`, `openalex` or `manual`. Each author has one affiliation, not
one per paper. `merlit authors validate` checks the file.

- Agents may add or correct an entry, e.g. an ORCID or e-mail printed on the paper's first page
  (source `manual`). Keep the file's layout (entries sorted by name, fields in the documented
  order); `merlit authors dump` rewrites it so. Then run `merlit build db`.
- `merlit check` fails on malformed TOML, an unknown field, a name that is not normalised, an ORCID
  with a wrong form or checksum, an unknown source or a malformed e-mail. An entry no card uses
  is only a warning.
- `merlit authors fetch [--author NAME] [--json] [--no-cache]` proposes ORCID, affiliation and
  full name from OpenAlex and Crossref, looked up by each card's DOI (only the DOI, the API keys and the
  Contact e-mail below are sent). It writes nothing: a Crossref ORCID wins over an OpenAlex one, the affiliation comes from the
  author's most recent paper, and different ORCIDs for one name are reported as a conflict.
  OpenAlex ORCIDs can come from automatic matching, so check one before relying on it.
- API keys: an OpenAlex API key and a Crossref Metadata Plus API key, both optional, live in the OS
  keyring (or the `OPENALEX_API_KEY` / `CROSSREF_PLUS_TOKEN` environment variables), never in a file of
  the Data root. Set them in the Dashboard Settings view or with `merlit apikeys set
  openalex|crossref` (the value is read from stdin; on Linux the keyring entry does not survive a reboot, so prefer the
  environment variable there); `merlit apikeys status` shows which are set. Without
  the OpenAlex key `fetch` warns and asks OpenAlex unauthenticated. `merlit openalex test`
  sends one request and says whether the key is set and accepted, with its daily budget.
- Crossref (every request goes through the shared client of `merlit crossref`, which `merlit ocr`
  and `merlit authors fetch` use too): its pool is Metadata Plus with the
  Crossref API key (header `crossref-api-key: Bearer <key>`), else the free Polite pool with a Contact
  e-mail (no account; `crossref_mailto` in the machine settings, or the `CROSSREF_MAILTO`
  environment variable), else Public. All three serve the same metadata; Plus is never required. A
  rejected key (HTTP 401) warns once and falls back. Answers are cached 30 days in `cache/crossref/` of the state folder.
  `merlit crossref status` shows the pool, `merlit crossref test` checks it against Crossref's
  `x-api-pool` header.
- The Dashboard Authors view edits entries, renames or merges names (rewriting the cards'
  `authors:` lines) and reviews fetch proposals before writing them.

## Glossary

- **UHDR** — ultra-high dose rate, commonly ≥ 40 Gy/s mean dose rate; papers differ, so
  quote each paper's own definition.
- **FLASH effect** — normal-tissue sparing at UHDR with tumour control kept.
- **Dose-per-pulse (DPP)**, **pulse length**, **repetition frequency** — the
  beam time-structure parameters most UHDR papers vary.
- **G-value** — radiolytic yield, molecules per 100 eV (or µmol/J).
- **e⁻aq, •OH, H•, H₂O₂, O₂•⁻** — main water radiolysis species; e⁻aq drives
  reductive PFAS defluorination.
- **PFAS / PFOA / PFOS** — per- and polyfluoroalkyl substances; PFOA and PFOS
  are the C8 carboxylic and sulfonic acids.
- **SCWO** — supercritical water oxidation.
