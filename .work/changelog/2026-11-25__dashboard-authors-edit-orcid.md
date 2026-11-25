---
bump: minor
floor: minor
---
- New `authors.toml` at the repository root keeps per-author details (full name, ORCID, affiliation, e-mail). `check.py` validates it, and `build.py db` copies it into the `authors` table of `records.sqlite` as new `orcid`, `affiliation` and `email` columns.
- New `python tools/base/authors.py fetch` proposes ORCID, affiliation and full name from OpenAlex and Crossref, looked up by each card's DOI (only DOIs are sent). It writes nothing.
- Dashboard: the Authors view shows ORCID and affiliation, and an Edit side panel edits an author's details or renames them. A rename rewrites the cards, and renaming onto an existing name merges the two after a preview.
- Dashboard: Fetch and Fetch all show the proposed ORCIDs and affiliations in a review table, and only the rows you accept are written. Hovering an author name on a paper shows their full name, affiliation and ORCID.
