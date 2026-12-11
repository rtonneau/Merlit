# Synthesis pages

A synthesis page answers one research question across papers and is kept up to date as the base
grows (a living page). `notes/` stays for dated drafts; a conclusion that should last goes here.

## Files

One page per question: `synthesis/<tag>_<question-slug>.md`. `<tag>` is a tag of `tags.toml` (usually
the Primary tag of the papers the page covers, e.g. `flash` or `pfas`), the slug is lowercase words
joined by hyphens, e.g. `flash_oxygen-depletion-and-flash.md`. Every page opens with frontmatter:

```
---
tag: flash
question: "One sentence: the question the page answers"
---
```

`tag` must equal the file name prefix; a `topic:` field is rejected (it was replaced by `tag:`). Then the answer, in English: a short conclusion first,
then the evidence, then what the base does not contain. Mark what is a paper's claim, what is
your inference, and what is missing. Copy numbers with unit and conditions as the record or
paper gives them. When a paper is added or a record verified, update the pages that cite it.

## Citing

Every claim cites its source with exactly one of these forms, one source per bracket:

| Source | Form | Example |
|---|---|---|
| Record, verified | `[@Key#type-N]` | `[@Rabeya_2025#finding-1]` |
| Record, not verified | `[@Key#type-N, unverified]` | `[@Rabeya_2025#rate-9, unverified]` |
| Text of the paper | `[@Key, PDF p. N]`, optional `, §Section` | `[@Thomas_2026, PDF p. 6, §3.1]` |
| Supplement (SI) text of the paper | `[@Key, SI p. N]`, optional `, §Section` | `[@Chappuis_2024, SI p. 3, §Table S1]` |
| Card | `[@Key, card]`, optional `, §Section` | `[@Chappuis_2024, card, §Key findings]` |

- A record ID is the one in the paper's `records.yaml`. It is verified when the record has a
  `verified` field; otherwise it is an OCR extraction and the citation must say `unverified`
  right after the ID, so a reader sees it where the number is used. Once a record is verified,
  drop the mark.
- `N` in `PDF p. N` is the PDF page index: the `.lite.md` must have a `<!-- page N -->` marker.
- `N` in `SI p. N` is the page index in the paper's supplement PDF: the paper's
  `<folder>.si.lite.md` must exist and have a `<!-- page N -->` marker. A record drawn from the
  supplement (`source: si`) is cited by its ID like any record; `SI p. N` is for the supplement's
  text.
- Citations written inside code spans or fenced blocks are not read.

`literarthur check` reads every page here (not this README) and fails on: a name or
frontmatter off this format, a malformed citation, an unknown card key, a record ID that does not
exist, an unverified record cited without `, unverified` (or a verified one with it), a PDF
page with no marker, and an SI page with no marker in the `.si.lite.md` (or a paper with no SI text). It does not judge whether a claim follows from its source.
