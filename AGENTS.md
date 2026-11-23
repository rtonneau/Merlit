# LiterArthur — research knowledge base

Scientific papers converted from PDF to Markdown (Mistral OCR), used to answer
questions, write text, extract simulation inputs, and compare studies. Two topics:

- `UHDR/` — ultra-high dose rate radiotherapy, the **FLASH** effect.
- `PFAS/` — UHDR / electron-beam degradation of per- and polyfluoroalkyl substances.

Each paper sits in exactly one topic folder (its primary topic). A paper relevant
to both is tagged with the other topic and cross-listed in that topic's `INDEX.md`.

## Layout

```
<TOPIC>/
  INDEX.md                    one row per paper; start every search here
  <Year>_<Author>_<keywords>/   one folder per paper
    card.md                   summary card (frontmatter + findings, methods, numbers)
    <stem>.lite.md            the paper's body text: the file to read
    assets/                   figures (img-*.jpeg), references.md, references.bib, ocr.json
    not_to_use/               full .md: open only to verify (the PDF is in the PDF store)
notes/                        syntheses, comparisons, drafts written by agents
library.bib                   BibTeX of the papers in this base, one entry per paper
```

## PDF store

PDFs live only in the PDF store, a OneDrive folder outside this repository. Its
path is the user environment variable `LITERARTHUR_PDF_ROOT` (PowerShell
`$env:LITERARTHUR_PDF_ROOT`, Git Bash `$LITERARTHUR_PDF_ROOT`); never write the
path itself in a file here. The store mirrors this repository's folders and also
holds a backup copy of each `assets/ocr.json`. If the variable is unset, stop and
ask the user. After a conversion, move the PDF from the paper folder to the same
relative path in the store.

## Reading a question

Read in this order, stopping when the question is answered:

1. `<TOPIC>/INDEX.md` of each relevant topic: pick candidate papers by title and tags.
2. Their `card.md`: confirm relevance, locate the section that holds the answer.
3. The `.lite.md`, at that section. Grep across `*/*/*.lite.md` for terms the
   cards do not cover (a species, a rate constant, a dose-per-pulse value).
4. The PDF, only to verify an OCR-garbled equation, table or figure value. It is in
   the PDF store, at the same relative path: `$LITERARTHUR_PDF_ROOT/<TOPIC>/<folder>/not_to_use/<stem>.pdf`.

`assets/references.md` / `references.bib` hold a paper's *cited* works (its
bibliography), not the paper itself; use them to follow a citation trail.

## Citing

- Cite every claim as `[@Key]` with the file and section, e.g.
  `[@Chappuis_2024] (UHDR/2024_Chappuis_…/…lite.md, §Results)`.
- `Key` is `FirstAuthorFamilyName_Year` (suffix `a`, `b` on collision), the same
  shape Crossref gives in `references.bib`, so keys line up across papers. The
  key lives in the paper's `card.md` frontmatter and in `library.bib`.
- Copy numbers exactly, with units and conditions (dose, dose-per-pulse, pulse
  length, O₂ level, pH). When OCR has mangled an equation or value, say so and
  check the PDF.
- Mark what is the paper's claim, what is your inference, and what the base does
  not contain. Answers in English.

## Writing into the base

Agents write only these: `card.md`, `INDEX.md`, `notes/`, `library.bib`.
Converted text (`*.md`, `*.lite.md`) and `assets/` stay exactly as the OCR
produced them; report an OCR defect to the user instead of fixing it.

`notes/` file names: `YYYY-MM-DD_<topic>_<subject>.md`, each citing with `[@Key]`.

## Adding papers

New PDFs are dropped loose in `UHDR/` or `PFAS/`. To convert and index them,
follow `.claude/skills/ingest-papers/SKILL.md` (Claude: `/ingest-papers [folder]`).
Conversion costs Mistral credits, so run it only when the user asks for ingestion.

Conversion scripts, in the user's dotfiles (`$HOME/dotfiles/scripts/shared/`):

- `mistral-ocr.py` (command `mistral-ocr`, wrapper `scripts/windows/mistral-ocr.ps1`):
  PDF → paper folder (`.lite.md`, `assets/`, `not_to_use/`), renamed
  `<Year>_<Author>_<keywords>`. Run `--dry-run` first. `--from-json --force
  --no-rename` rebuilds a folder from its `assets/ocr.json` with no new OCR.
- `mistral-trim-md.py`: makes the lite text from an existing `.md` (logic in
  `mdtrim.py`, shared with `mistral-ocr`). It writes `<name>_lite.md`; rename
  the result to `<stem>.lite.md` to match this layout.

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

Use tags from this list in cards and `INDEX.md`; add a new tag here before using it.

`flash` `pfas` `radiolysis` `geant4-dna` `topas-nbio` `monte-carlo` `kinetics`
`oxygen-depletion` `ros` `antioxidants` `dose-per-pulse` `pulse-structure`
`electron-beam` `proton` `cell-survival` `dna-damage` `defluorination`
`by-products` `thermal-destruction` `scwo` `review` `experiment` `thesis`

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
