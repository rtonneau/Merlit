---
bump: minor
floor: minor
---
- Every card now has a required `added:` date (YYYY-MM-DD), the day the paper entered the base; existing cards were backfilled from git.
- The dashboard Library has a sortable Added column.
- The paper view's Card tab has an Edit button to change a card's metadata (title, authors, year, added, journal, DOI, topic, tags and the other fields; not the key). Saving rebuilds INDEX.md and library.bib without committing.
- `build.py bib --card-wins KEY FIELD[,FIELD...]` makes the named card fields override the values already in library.bib.
