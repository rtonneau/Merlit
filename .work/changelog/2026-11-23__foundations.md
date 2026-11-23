---
bump: minor
floor: minor
---
- Papers now live in one flat `papers/<folder>/` layout, mirrored in the PDF store; a paper's topic is the `topic:` field of its card.
- `python tools/base/check.py` validates the layout, every card, the page markers and the corrections; a pre-commit hook runs it (`python tools/base/install-hooks.py`).
- `INDEX.md` and `library.bib` are generated from the cards with `python tools/base/build.py index` and `bib`; the check fails when either is stale.
- Every `.lite.md` marks each page with `<!-- page N -->` (the PDF page index), rebuilt with `python tools/base/build.py lite`.
- Confirmed OCR errors go in a paper's `corrections.yaml` and are re-applied on every rebuild; errors in the paper itself go in the card's `## Known issues` section.
- `python tools/base/page.py <Key> <page> [--png]` prints a paper's PDF path for a page and can render the page to a PNG.
- The `ingest-papers` skill takes PDFs dropped loose in `papers/`, picks the topic, stores the PDF and `ocr.json` backup without overwriting, and rebuilds the index, bib and check.
