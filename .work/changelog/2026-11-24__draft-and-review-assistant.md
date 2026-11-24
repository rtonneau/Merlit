---
bump: minor
floor: minor
---
- New `/review-draft <path.md>` skill: checks every `[@Key]` claim in a Markdown draft against the paper, verifies cited records on the PDF page, files one issue per mismatch, inserts `[@Key, proposed]` for missing citations and drafts cited related-work text, with a report in `notes/`.
- New `tools/base/review.py` helper: `extract`, `resolve` and `search` subcommands print a draft's citations, their resolved sources and candidate papers as JSON.
