---
name: review-draft
description: Review a Markdown draft against the base. Use when asked to review, fact-check or cite-check a draft, note or manuscript, to find claims that lack a citation, to verify records used in a draft, or to draft related-work text from the base.
argument-hint: "<path/to/draft.md>"
---

# Review draft

Checks a draft's `[@Key]` citations against the papers they cite, proposes citations
for unsupported sentences, verifies the records the draft uses against the PDF, and
drafts related-work text from the base. Citation forms, record schema, issues and
note names are defined in `AGENTS.md`, `synthesis/README.md` and `issues/README.md`;
follow them exactly. Commands find the Data root from `--data <path>`, else `LITERARTHUR_DATA`, else the User
config, never from the working directory: run `literarthur settings` first and confirm that the Data
root it prints is this folder; otherwise pass `--data <this folder>` to every command or set `LITERARTHUR_DATA`.

**Target** is the argument (Claude: `$ARGUMENTS`): one Markdown path, inside or
outside the Data root. No argument → ask for it. A missing file → stop.

The only edit to the draft is inserting `[@Key, proposed]` (step 4). Never rewrite
its prose, accept a proposal, or convert units.

## 1. Resolve the citations

```
literarthur review resolve <draft.md> > <temp folder>/review-resolve.json
```

(Write it to the OS temp folder, never into the Data root.) Each entry has `raw`, `key`,
`record`, `suffix`, `line`, `sentence`, plus `folder`, `card`, `page`, `page_text`,
`record_data` (value, unit, conditions, `verified`) and `errors` (malformed
citation, unknown key, unknown record, missing page). Details: `literarthur review --help`. A citation with `errors` is a mismatch (step 3); fix
nothing in the draft for it.

## 2. Judge each claim

For each citation, read its `sentence` (the claim) against the source:

| Citation | Source to read |
|---|---|
| `[@Key#type-N]`, `, unverified`, `, proposed` | `record_data`, then the `.lite.md` text of the record's `page` |
| `[@Key, PDF p. N]` | `page_text` |
| `[@Key, card]` | the card (`card` path), the section named |
| bare `[@Key]` | locate the page: grep the paper's `.lite.md` for the claim's terms, read the page text |

Verdict per claim, one of:

- **match**: the source states it, with the same number, unit and conditions (dose,
  dose-per-pulse, pulse length, O2, pH, ...).
- **mismatch**: the number, unit or conditions differ, the source says something
  else, no page supports it, or the citation has `errors`.
- **unclear**: the OCR text is garbled where the value sits. Check the PDF render
  (step 3) before giving a verdict.

Tell the paper's claim from your inference. A claim that matches a value the paper
printed wrong is a match; note it and the card's `## Known issues` entry, and file
no issue.

A bare `[@Key]` that matches: suggest the anchored form in the report
(`[@Key, PDF p. N]`, or `[@Key#type-N]` when a record holds the value). No page
supports it: mismatch. Do not edit the draft for the suggestion.

## 3. Verify records and file issues

**Record that matches.** Verify on use, never from OCR text alone:

1. `literarthur page <Key> <page> --png` prints the PDF path, the page and
   a PNG path. The PDF missing →
   stop verifying, leave the record unverified, say so in the report.
2. Read the PNG (Claude: Read the image). Compare value, unit and conditions with
   the record. Use the page where you saw the value; it may differ from the
   record's `page`.
3. It agrees and the record has no `verified` → add the line
   `    verified: {date: YYYY-MM-DD, page: N}` (today's date, the page you read) to
   that record in `papers/<folder>/records.yaml`, just before its `note:` line
   (after the conditions when there is no note). Edit nothing else in the file.
   Already `verified` → leave it.
4. It disagrees with the PDF → set no `verified`, change no value, file an issue
   (below) naming the record.
5. After the last record, once: `literarthur build db`.

**Each mismatch** gets one open issue, one per mismatch (never one per review):

```
literarthur issue file --paper <Key> --title "<short title>" --body-file -   # body on standard input
```

`paper` is the card key. `title` names the claim in a few words. The `body` gives
the draft path and line, the claim sentence, the citation, what the source says
(quote it) with the PDF page, and why it does not match. Quote safely (pipe a
heredoc into the command when the body holds quotes). Agents
file `open` issues only; never set `decided`. For a citation with an unknown key
use the key as written. Collect each issue's path for the report.

## 4. Missing citations

Find the sentences of the draft that state a fact, number or finding with no
citation and need one (not definitions, the draft's own results, or its
reasoning). For each:

1. Pick 2 to 5 distinctive terms (species, quantity, method, condition values).
2. `literarthur review search <terms...> [--limit N]` returns candidate
   `records` (from the papers' `records.yaml`) and `cards`, ranked by terms matched.
   A term that starts with `-` follows `--`.
3. Read the best candidates' card lines and `.lite.md` page; choose the paper only
   if its text supports the sentence. Nothing supports it → leave the sentence
   alone and list it as "no candidate found".
4. Insert `[@Key, proposed]` into the draft, with a space before it, at the end of
   the sentence before its closing punctuation. Use `[@Key#type-N, proposed]`
   only when a record holds the stated value. Insert nothing else.

The user accepts a proposal by deleting `, proposed`. Warn in the report that
`literarthur check` rejects `, proposed` in a draft under `synthesis/`, until accepted.

## 5. Related-work draft

Draft a related-work passage on the draft's subject, only from the base:

- numbers from records: `literarthur review search <terms...>` lists
  records with their `verified` state (re-read it after step 3). Cite
  `[@Key#type-N]` when verified, `[@Key#type-N, unverified]` when not.
- framing from cards and `synthesis/` pages: `[@Key, card]`, `[@Key, PDF p. N]`.

Every claim carries exactly one source per bracket, in the forms of
`synthesis/README.md`, with the paper's units and conditions copied exactly. Cite
only what the base holds; write what it lacks as a gap, uncited. This passage goes
in the report only, never into the draft.

## 6. Report and check

Write `notes/YYYY-MM-DD_<tag>_review-<draft-stem>.md` (create `notes/` when
missing). `<tag>` is the Primary tag (a tag of `tags.toml`) of most cited
cards. `<draft-stem>` is the draft's file
name without extension. Sections, in this order:

1. **Draft**: path, date, counts (citations, match, mismatch, unclear).
2. **Claim verdicts**: a table of line, claim, citation, verdict, evidence (the
   source's wording with PDF page; the suggested anchored form for a bare `[@Key]`).
3. **Issues filed**: the issue paths, one per mismatch.
4. **Records verified**: ids, date, page read; and records left unverified, with why.
5. **Citations proposed**: line, sentence, `[@Key, proposed]` inserted; and
   sentences with no candidate.
6. **Related work**: the draft passage of step 5.

Cite in the report with `[@Key]` forms too. Then finish with:

```
literarthur check
```

Fix every error it reports that your edits caused (a `records.yaml`, a stale
`records.sql`) and re-run until it prints `OK`. Leave errors you did not cause and
report them. End your answer with the report path, the issue paths, the records
verified, the proposals inserted and the check result.
