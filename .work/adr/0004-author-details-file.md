# Author details live in a tracked authors.toml, one affiliation per author

_ADR 0004, recorded 2026-11-25 (session 2026-11-25__dashboard-authors-edit-orcid)._

<!-- Format adapted from mattpocock-skills' domain-modeling (ADR-FORMAT.md): https://github.com/mattpocock/skills.git -->

Author entries were derived only from the cards and library.bib, so nothing about a person (ORCID, affiliation, e-mail, a corrected full name) could be kept. These details now live in a tracked `authors.toml` at the repository root, keyed by the card's "Surname I." name, written by the Dashboard Authors view and by agents and read by `build.py db` into the `authors` table. We rejected per-card lists parallel to `authors:` (every card longer, lists to keep aligned), and accepted one affiliation per author (a manual value, or the most recent paper's fetched one), so an author's earlier institutions are not recorded.
