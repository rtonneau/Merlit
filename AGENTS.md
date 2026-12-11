# LiterArthur — research knowledge base

Scientific papers converted from PDF to Markdown (Mistral OCR), used to answer
questions, write text, extract simulation inputs, and compare studies. Its main subjects:

- **UHDR**: ultra-high dose rate radiotherapy, the **FLASH** effect (tag `flash`).
- **PFAS**: UHDR / electron-beam degradation of per- and polyfluoroalkyl substances (tag `pfas`).

Other subjects come in as tags (for example `geant4-dna` for Geant4-DNA method papers).

The layout is flat: every paper has one folder, `papers/<folder>/`, whatever its
subject. A paper's subject is its **Primary tag**: the first entry of the `tags:` list
of its `card.md` (ADR 0007). Cards have no `topic:` field, and `literarthur check` rejects one.
A paper relevant to other subjects carries their tags after the Primary tag; there is
no cross-listing.

The base is browsed with the Dashboard (`dashboard/`, local), and read on a phone with the
read-only Mobile Dashboard, built and served by the Pi; both are documented in `dashboard/README.md`.
Dashboard writes stay uncommitted until the user clicks **Publish**, which commits the base content
(papers, issues, generated files, tag and author lists; never code or `env/`) and pushes it to `origin/main`.

## Layout

```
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
    not_to_use/               full .md: open only to verify (the PDFs, main and SI, are in the PDF store)
notes/                        dated drafts and comparisons written by agents
synthesis/                    living pages, one per research question (see Synthesis pages)
tasks/                        agent task files (frontmatter + prompt); format in tasks/README.md
issues/                       problems agents file for the user to rule on; format in issues/README.md
library.bib                   BibTeX of the papers in this base, one entry per paper
authors.toml                  author details: full name, ORCID, affiliation, e-mail (see Authors)
records.sqlite                all records.yaml as a SQLite database (generated, binary)
records.sql                   the same database as sorted SQL text (generated)
```

`literarthur check` validates this layout, every card and every synthesis page (`--paper <folder|Key>`
keeps one paper's errors, `--new[=REV]` those of the paper folders absent from git revision REV, `--json`
prints each error with its paper and kind). A git pre-commit hook runs it before each commit; install it
once per clone with `literarthur install-hooks` (the hook says how to install the command when it cannot
find it). The check reads only the repository, never the PDF store.

## The `literarthur` command

`literarthur` (Rust, `crates/cli`) has replaced the Python tools (none is left). Its commands:
`literarthur settings` (print the machine settings), `literarthur issue file` (file an open issue,
see Issues), `literarthur page` (a PDF page, see Reading a question), `literarthur review extract|resolve|search`
(the draft-review helper, see Reviewing a draft), `literarthur flatten` (the one-time topic-folder flattening of the repo and the PDF store; `--help`), `literarthur dedup records|match-text|match-identity|stored-copies` (the duplicate checks, answering JSON), `literarthur ocr`, `literarthur trim-md` and `literarthur ingest scan|new|run|mark|store|duplicate` (the converter and the ingest, see Adding papers), `literarthur build db|migrate` (the records database and the `records.yaml` schema upgrades, see Records), `literarthur build index|bib` (`INDEX.md` and `library.bib` from the cards, see Writing into the base), `literarthur build lite` (a paper's `.lite.md` from its OCR response and `corrections.yaml`, see Page markers and Writing into the base), `literarthur authors fetch|dump|validate` (see Authors), `literarthur digitise` (see Records), `literarthur figures list|tag|prepare|open|import|tasks` (the digiplot link, see Figures), `literarthur records validate|parse` (a `records.yaml` checked, or read as JSON; see Records), `literarthur check` (the base check, see Layout), `literarthur tasks list|generate|backfill|run|accept|reject` (the task runner and its batches, see `tasks/README.md`), `literarthur embed [--full]`, `literarthur semantic <query> [--hybrid]` and `literarthur related <Key>` (Semantic search, see Reading a question), `literarthur mcp` (the Dashboard link's MCP server, see Dashboard link) and `literarthur install-hooks [--force]` (the git pre-commit hook). Install it once per
machine with `dashboard/install.ps1` (it runs `cargo install --path crates/cli`), which puts it on
`PATH`; commands take the Data root from `--data <path>`, else `LITERARTHUR_DATA`, else `data_root` of the User config (`literarthur settings set-data <path>`; ADR 0016); per-machine state (caches, Working projects, Ingest run files, batch worktrees) lives under `LITERARTHUR_STATE_DIR`, else `%LOCALAPPDATA%\literarthur`, keyed by Data root. `cargo run` and the tests point both at `.scratch/dev-env/` (`.cargo/config.toml`). A caller
that cannot find the command stops with an error naming that step: the pre-commit hook looks at
`$LITERARTHUR_BIN`, then `PATH`, then `target/release|debug` of this repository; a batch
(`literarthur tasks run`) gives its agents and `done` commands its own binary, as `$LITERARTHUR_BIN`
and first on `PATH`. Tests use the
binary cargo built (`CARGO_BIN_EXE_literarthur`). The Dashboard server links the same `settings`
and `build` modules and does not run the command.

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
"PDF p. N". `literarthur check` fails when a `.lite.md` has no marker, a
malformed one, or markers that do not strictly increase.

A paper's supplement (SI) is a second text in the same folder, `<folder>.si.lite.md`,
with its own markers: `N` is then the page index in the **SI PDF**, not the main PDF
(ADR 0001: the SI shares the paper's folder and key). The same rules and the same
check apply to it. Cite an SI page as "SI p. N". A paper with no SI has no such file.

Markers are part of the generated text: rebuild them with
`literarthur build lite <folder>` (or `--all`), which re-runs the
converter's own pipeline (ported to `crates/core/src/lite.rs` and `mdtrim.rs`) on `assets/ocr.json` (the local copy, else the PDF
store's), then applies the paper's `corrections.yaml`. It writes a paper only when
the rebuilt text equals the current one apart from the markers and the
corrections, and reports the difference otherwise. When the paper has a supplement,
the same run rebuilds `<folder>.si.lite.md` from `assets/ocr.si.json` with the
corrections marked `source: si`, and reports it on its own line (`<folder> (SI)`).

## PDF store

PDFs live only in the PDF store, a OneDrive folder outside this repository. Its
path differs per desktop and is the `pdf_store` value of the **machine settings**,
`env/<MACHINE>/settings.toml` (MACHINE = the computer name upper-cased, `$env:COMPUTERNAME`;
one tracked file per desktop, ADR 0002; `literarthur settings` prints the file and
its values). Edit it in the dashboard's Settings view (gear icon) or by hand; tools read it
through the CLI crate's `settings` module (the `literarthur` command and the Dashboard server), never
from an environment variable. Below, `<pdf_store>`
stands for that path. The store mirrors this repository's `papers/` folder
(`<pdf_store>/papers/<folder>/`) and also holds a backup copy of each
`assets/ocr.json` (and of `assets/ocr.si.json`). A supplement PDF is kept there as
`not_to_use/<stem>.si.pdf`. If this machine has no settings file or no `pdf_store`, stop and ask the user. After a
conversion, move the PDF from the paper folder to the same relative path in the
store.

## Reading a question

Read in this order, stopping when the question is answered:

1. `INDEX.md`: pick candidate papers by title and tags (the first tag is the paper's subject).
   When the right terms are unknown, also run `literarthur semantic "<question>"` (add
   `--hybrid` to mix in term matching; MCP: `search_semantic`, `search_hybrid`) or
   `literarthur related <Key>` (MCP: `find_related`) for candidate papers and passages.
2. Their `card.md`: confirm relevance, locate the section that holds the answer.
3. The `.lite.md`, at that section. Grep across `papers/*/*.lite.md` for terms the
   cards do not cover (a species, a rate constant, a dose-per-pulse value). A semantic
   passage hit names its page (`[@Key, PDF p. N]`): read that page in the `.lite.md` before
   citing it; a passage is a lead, not a source.

   Semantic search runs the Hugging Face model `BAAI/bge-small-en-v1.5` in
   the `literarthur` binary (candle). Its vectors (several per card: the title with summary and tags, then one per Key finding, a paper ranking by 0.7 times
   its head vector's similarity plus 0.3 times its best finding's;
   one per ~200-word window of each page) live in the Vector cache `cache/semantic/vectors.sqlite` of the state folder,
   refreshed incrementally before each query; the first build of a machine is
   `literarthur embed` (about 10 minutes on CPU). The top 30 papers are then reordered by a cross-encoder
   (`cross-encoder/ms-marco-MiniLM-L-6-v2`, fused with the earlier order by reciprocal rank fusion): on by default,
   about 2.5 s per query on CPU against about 40 ms without; `--no-rerank` (MCP: `rerank: false`) turns it off,
   `related` is never reranked. `literarthur semantic-eval [--hybrid] [--json]` scores both orders on
   `eval/semantic-questions.yaml` (29 questions: recall@5, recall@10, MRR). Design: `.work/adr/0011-*.md`, `0012-*.md`, `0013-*.md`.
4. The PDF, only to verify an OCR-garbled equation, table or figure value. It is in
   the PDF store, at the same relative path: `<pdf_store>/papers/<folder>/not_to_use/<stem>.pdf`.
   `literarthur page <Key> <page> [--png]` prints that path and the PDF page
   index (1-based, as in the page markers); `--png` also renders the page to a PNG in the
   OS temp directory and prints its path (rendered by the command itself, pure Rust).
   For the supplement, the file is `not_to_use/<stem>.si.pdf` and the command takes
   `--si` (`literarthur page <Key> <page> --si`): the page is then an SI PDF page index, as in
   the markers of `<folder>.si.lite.md`.

`assets/references.md` / `references.bib` hold a paper's *cited* works (its
bibliography), not the paper itself; use them to follow a citation trail.

## Dashboard link

When the user asks about what is on their screen, to be shown something in the Dashboard, or
for a Dashboard action, use the Dashboard's MCP tools (`literarthur mcp`; server
`literarthur` in mcp-hub) and start with `link_status`; otherwise read the files as above.
Writes over the link follow the same rules as editing files (Writing into the base, Records,
Issues, Tags, Authors). Some apply at once, so make them only when the task calls for them; the
server rebuilds the generated files and commits nothing. A `confirm_*` tool only asks: nothing
runs until the user clicks in the tab, so read `confirm_outcome` before saying it was done.
Never get around a refusal or a pause by calling the Dashboard's API or doing the action
another way. Details and limits: `dashboard/README.md`, Dashboard link.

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
`literarthur figures tag` and `literarthur figures import`, see Figures), its `digitised/` folder (only through
`literarthur figures import` or `literarthur digitise`, see Records), `authors.toml` (see Authors), and `notes/`.
`INDEX.md` and `library.bib` are generated from the cards: never edit them by
hand. After changing a card, run `literarthur build index` and
`literarthur build bib`; `literarthur check` fails when either
file differs from a fresh build. `literarthur build bib` keeps the fields already in
`library.bib` that cards lack (full author names, volume, pages, url, ...). A
new paper's entry comes from its card alone, so put `volume`, `number`, `pages`,
`publisher` and `url` in the card's frontmatter when they are known.

Converted text (`*.md`, `*.lite.md`) and `assets/` (including `ocr.json` and `ocr.si.json`) are never
edited by hand. A `.lite.md` (and the `.si.lite.md`) changes only through
`literarthur build lite`, which re-applies the paper's `corrections.yaml`.

- **OCR error** (the PDF says one thing, the text another): once confirmed against
  the PDF, record it in the paper's `corrections.yaml` as `wrong`, `right` and the
  PDF `page`, then rebuild. An error in the supplement text goes in the same file with
  `source: si` (its `page` is an SI PDF page index); without `source` an entry is for the
  main text. Format, matching rules and what the check reports:
  the `crates/core/src/corrections.rs` docs. A `wrong` text not found on its page,
  or found more than once there, makes `literarthur build lite` fail; `literarthur check` reports
  the same only on a machine that has the paper's local `assets/ocr.json`
  (`ocr.si.json` for an SI entry; neither is tracked by git). Elsewhere it runs a heuristic on the committed text that
  cannot see ambiguity.
  Write the text in single quotes when it holds a backslash or LaTeX
  (`'\alpha'`): in double quotes `"\t"` becomes a TAB and `"\n"` a line break. A
  literal tab is an error, and `right` may not contain a `<!-- page N -->` line.
  New entries may go anywhere in the list; an entry applies to the text the
  entries before it produced.
- **Retracting or editing a correction** (remove an entry, fix a typo in `right`):
  change `corrections.yaml`, then run `literarthur build lite --force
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
what the base contains. `literarthur check` fails on a citation to a missing record or page, or on a
missing or wrong unverified mark. When a paper or record changes, update the pages citing it.

## Reviewing a draft

`/review-draft <path.md>` (`.claude/skills/review-draft/SKILL.md`) checks any Markdown draft against the
base. It resolves each `[@...]` citation with `literarthur review resolve|search`, judges the
claim against its source, files one open issue per mismatch, sets `verified` on a record only after
reading the PDF page render (then `literarthur build db`), and writes a report to
`notes/YYYY-MM-DD_<tag>_review-<draft-stem>.md` with a cited related-work draft.
For a sentence that needs a source it inserts `[@Key, proposed]` (or `[@Key#type-N, proposed]`) into the
draft. `, proposed` is a suggestion, not a citation: the user accepts it by deleting `, proposed`, and
`literarthur check` rejects it in `synthesis/` pages until then.

## Records

`papers/<folder>/records.yaml` holds the numbers a paper reports as structured records, so
they can be queried and traced to a PDF page. Schema v2 (full spec and field lists in the
docs of `crates/core/src/records.rs`; a strict YAML subset):

- Top level: `schema_version: 2` and `records:` (a list). A v1 file is refused; `literarthur build migrate`
  upgrades every `records.yaml` to the current version (and rewrites it canonically: comments are lost).
- Five types: `rate` (reaction `A + B -> C` + rate constant `k`), `gvalue` (species + `g`),
  `beam` (particle, optional `energy`), `amount` (species + `amount`: a mass, concentration or
  fraction, e.g. a point of a decay curve), `finding` (one-sentence statement).
- Every record has `id: <Key>#<type>-<N>` (e.g. `Chappuis_2024#rate-3`; Key = the card
  key, N counts per paper and type), `type`, and a required `page` (PDF page index: the
  `.lite.md` must have that `<!-- page N -->` marker).
- Optional `source: main | si` (default `main`): `si` says the value is in the paper's supplement, so
  `page` is a page of the SI text. Optional `figure: {name: "Fig. 35", file: "fig-35.json"}` marks a
  digitised record: one point read off a curve of that figure, `file` the name of a .json or .csv file in the
  paper's `digitised/` folder; the x value goes in a condition (`dose`, `time`, `dpp`, ...), the
  read-off uncertainty in `note`.
- Digitised records come from digiplot (see Figures: `literarthur figures import`) or, the older route,
  from WebPlotDigitizer: the user digitises a curve in WebPlotDigitizer and exports the project as JSON
  (File > Export JSON, with the axes calibrated; preferred) or the datasets as CSV (then also keep the WPD
  project file, the calibration evidence, next to it). `literarthur digitise <folder> <figure.json|.csv> --page N
  --type gvalue|rate|beam|amount --x <condition> --x-unit U --y-unit U [--figure "Fig. 35"] [--source si] [--dataset NAME]
  [--species|--reaction|--particle TEXT] [--note TEXT] [--snap-x X]...` copies the export to `papers/<folder>/digitised/<figure>.json|.csv`
  (tracked in git, never edited by hand) and appends one record per curve point (next free IDs, `figure`, x in the
  named condition, y in the type's quantity, no `verified`); it refuses a file without axis calibration, repeating
  an import adds nothing, `--snap-x 0` records at 0 a point the calibration put
  near it (within 1 % of the x range, noted in `note`), and the format subset it reads is in the docs of `crates/core/src/digitise.rs`. `literarthur check` fails a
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
- An ID is never reused: a retired record keeps its number, a new one takes the next.
  `literarthur check` cannot see history, so keep to this when editing; it only rejects duplicates
  and malformed records.
- A value the authors printed wrong is recorded as printed and flagged in `note` and the
  card's `## Known issues`, as for any paper error.

`literarthur check` validates every `records.yaml` (schema, version, IDs, pages) and every `figures.yaml`;
`literarthur records validate <path>` checks one file alone (schema and IDs, not pages).

`records.sqlite` and `records.sql` at the repository root are generated from all the
`records.yaml` files: never edit them by hand. After changing a `records.yaml`, run
`literarthur build db` and commit both files. Tables: `records` (one row per record:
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
authors change, after `literarthur build bib`, after an `authors.toml` change or after a `figures.yaml` change. Rows are sorted by paper, type, number (authors by name,
paper_authors by paper, position; figures by paper, id; digitisations by paper, figure_id, position); there are no
timestamps, so two runs write the same bytes. `records.sql` is a text dump written by an ordered
writer (`crates/core/src/records_db.rs`: the schema, then one INSERT per row) and gives readable diffs. Query
the database with, for example,
`sqlite3 records.sqlite "SELECT r.id, q.value, q.unit FROM records r JOIN quantities q ON q.record_id = r.id WHERE r.reaction LIKE '%O2%'"`.
The papers of an author: `sqlite3 records.sqlite "SELECT p.paper, p.position FROM paper_authors p WHERE p.author = 'Cui J.'"`.
`literarthur check` fails when `records.sql` differs from a fresh dump, or when the content of
`records.sqlite` does (its header bytes depend on the SQLite version, so it is compared through
the same dump, not byte for byte).

## Figures

`papers/<folder>/figures.yaml`, the paper's Figure list (ADR 0015), names the OCR images (`assets/img-N.jpeg`,
`si-img-N.jpeg` for the supplement) that are digitisable plots, and holds one `digitised` block per Digitisation of
each. Format and checks: the docs of `crates/core/src/figures.rs`. Agents change it only with these commands, which
validate, write and rebuild `records.sql` and `records.sqlite`:

- `literarthur figures list <folder|Key>`: the paper's images with page, size, caption and current tag. Look at each
  image (and its caption) before tagging.
- `literarthur figures tag <paper> <id> --name "Fig. 3" --kind line|scatter|bar|other --hint gvalue|rate|beam|amount|none
  [--panels a,b] [--source si]`: tag a quantitative plot (calibrated axes, data marks); `--hint` is the record type its
  y axis could feed. `literarthur figures tag <paper> --screened` records that every figure of the paper was looked at
  (also when none is tagged).
- `literarthur figures prepare <paper> [<id>...]`: the Working project `digiplot/<folder>.digiplot/` in the state folder
  (gitignored), one digiplot Figure per tagged image or panel: a 300 dpi crop of the PDF page, metadata pre-filled.
  `literarthur figures open` also starts the digiplot window on it (`digiplot_exe` of the machine settings).
- Digitise in digiplot: the user in its window, or an agent through digiplot-mcp in Headless mode on the Working
  project (`open_project`, `list_figures`, then per Figure, always passing `figure`: `view`, `detect_axes`,
  `set_calibration`, `image_colours`, `add_dataset`, `auto_trace` or markers, `set_metadata` with `x_condition`,
  `x_unit`, `y_unit`, `note`; the digiplot repository's `docs/mcp.md`). The dataset names become the records' text
  field (species, reaction, particle).
- `literarthur figures import <paper> <id> [--panel P] --method auto|manual [--by WHO]`: makes the Export and Overlay
  from the saved Figure and stores them, with its figure.json and crop, in `digitised/`; appends the points as unverified records when the metadata names a record type,
  and writes the `digitised` block. Check the Overlay (`digitised/<export>.overlay.png`) against the crop yourself.
- `literarthur figures tasks --tag|--digitise`: queue the tagging or digitising of many papers as tasks (`tasks/README.md`).

`verified` on a Digitisation and its records is set only by the user, with **Mark verified** in the Dashboard's Figures
tab after comparing the Overlay with the PDF page; an agent never sets it. A digitised record that no block lists (an
older `literarthur digitise` import) stays valid; `figures import` never adopts it.

## Adding papers

New PDFs are dropped loose directly in `papers/` (there are no topic folders).
To convert and index them, follow `.claude/skills/ingest-papers/SKILL.md`
(Claude: `/ingest-papers [path/to/file.pdf ...]`; default: every loose
`papers/*.pdf`). The skill converts each PDF to `papers/<folder>/`, moves the
PDF and a copy of `assets/ocr.json` to the PDF store, writes the `card.md`
(tags ordered with the Primary tag first, decided from the title and abstract), runs `literarthur build index` and
`literarthur build bib`, and ends with `literarthur check`.
Conversion costs Mistral credits, so run it only when the user asks for ingestion.
Crossref lookups (a DOI from a title, a DOI's metadata or BibTeX) go through
`literarthur crossref search|work|bibtex`, never WebFetch or curl to api.crossref.org;
doi.org is asked only for a DOI the command reports not on Crossref (exit 3).

Conversion commands (this repository's own converter; `literarthur ocr --help`):

- `literarthur ocr <pdf> ...`:
  PDF → paper folder (`.lite.md` with page markers, `assets/`, `not_to_use/`),
  renamed `<Year>_<Author>_<keywords>`. Run `--dry-run` first. `--from-json --force
  --no-rename` rebuilds a folder from its `assets/ocr.json` with no new OCR; the folder
  it replaces is kept as `<folder>.bak.<stamp>`, and the new one holds only the generated
  files (no card, records or corrections). `--si` converts a supplement into its paper's
  folder. It never writes to the PDF store (`literarthur ingest store` does).
- `literarthur build lite <folder>` is how a `.lite.md` is rebuilt in this
  base (from `assets/ocr.json`, with page markers and the paper's `corrections.yaml`).
- `literarthur trim-md <file.md> ...` is a standalone helper, not part of the ingest: it trims an
  existing `.md` and writes `<name>_lite.md` without page markers; do not use its output as a paper's `.lite.md`.
- `literarthur ingest scan` lists the PDFs to ingest (pages, cost, duplicate checks);
  `literarthur ingest new|run|mark|store|duplicate` are the Dashboard's Ingest runs and the steps
  their agents report (the skill's Headless section).

## Issues

When an agent finds a problem it must not settle itself (an error in the paper,
a doubtful correction), it files an issue in `issues/` with `literarthur issue file`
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
into Geant4-DNA code, check them against the Geant4 source (see the user's
global rules); papers often quote rate constants from different compilations.
This folder is not a Geant4 project: the user's global Geant4 C++ and
`.claude-project.json` rules apply only once extracted values go into simulation code.

## Tags

The tag list is `tags.toml` (a `[tags]` table, `name = "description"`). Use only
tags from it in cards and `INDEX.md`; add a new tag there (by hand or in the
Dashboard Tags view) before using it. The order of a card's `tags:` matters only for the
first one, the Primary tag (the paper's subject); the Dashboard card editor sets it with ★
and keeps the other tags sorted. A new subject is a new tag: no code change is needed.

## Authors

`authors.toml` at the repository root holds what the base knows about an author beyond the
cards (ADR 0004): one `["Surname I."]` table per author, keyed by the name exactly as the cards
write it, with optional `full_name`, `orcid`, `orcid_source`, `affiliation`, `affiliation_source`
and `email`. A source is `crossref`, `openalex` or `manual`. Each author has one affiliation, not
one per paper. Format and rules: the `crates/core/src/authors.rs` docs (`literarthur authors validate` checks the file).

- Agents may add or correct an entry, e.g. an ORCID or e-mail printed on the paper's first page
  (source `manual`). Keep the file's layout (entries sorted by name, fields in the documented
  order); `literarthur authors dump` rewrites it so. Then run `literarthur build db`.
- `literarthur check` fails on malformed TOML, an unknown field, a name that is not normalised, an ORCID
  with a wrong form or checksum, an unknown source or a malformed e-mail. An entry no card uses
  is only a warning.
- `literarthur authors fetch [--author NAME] [--json] [--no-cache]` proposes ORCID, affiliation and
  full name from OpenAlex and Crossref, looked up by each card's DOI (only the DOI, the API keys and the
  Contact e-mail below are sent). It writes nothing: a Crossref ORCID wins over an OpenAlex one, the affiliation comes from the
  author's most recent paper, and different ORCIDs for one name are reported as a conflict.
  OpenAlex ORCIDs can come from automatic matching, so check one before relying on it.
- API keys (ADR 0005): an OpenAlex API key and a Crossref Metadata Plus API key, both optional, live in the OS
  keyring (or the `OPENALEX_API_KEY` / `CROSSREF_PLUS_TOKEN` environment variables), never in a file of
  the repository. Set them in the Dashboard Settings view or with `literarthur apikeys set
  openalex|crossref` (the value is read from stdin; on Linux the keyring entry does not survive a reboot, so prefer the
  environment variable there); `literarthur apikeys status` shows which are set. Without
  the OpenAlex key `fetch` warns and asks OpenAlex unauthenticated. `literarthur openalex test`
  sends one request and says whether the key is set and accepted, with its daily budget.
- Crossref (every request goes through the shared client of `literarthur crossref`, which `literarthur ocr`
  and `literarthur authors fetch` use too): its pool is Metadata Plus with the
  Crossref API key (header `crossref-api-key: Bearer <key>`), else the free Polite pool with a Contact
  e-mail (no account; `crossref_mailto` in the machine settings, ADR 0006, or the `CROSSREF_MAILTO`
  environment variable), else Public. All three serve the same metadata; Plus is never required. A
  rejected key (HTTP 401) warns once and falls back. Answers are cached 30 days in `cache/crossref/` of the state folder.
  `literarthur crossref status` shows the pool, `literarthur crossref test` checks it against Crossref's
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
