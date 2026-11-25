---
bump: minor
floor: minor
---
- Dashboard: the card Edit form shows each field name on the left and its control on the same line; authors are edited on one comma-separated line.
- The tag list moved from AGENTS.md to `tags.toml`, where each tag can have an optional description (shown as a tooltip on tag badges).
- Dashboard: new Tags view to add, describe, rename and remove tags; a rename or removal rewrites every card using the tag, and a removal that would leave a card with no tag is refused.
- `records.sqlite` gains `authors` and `paper_authors` tables, rebuilt by `build.py db` and by the card editor when authors change.
- Dashboard: new Authors view listing every author with their papers; the Library has an author filter, its search box matches authors, and tags and authors in a paper view or table row open the Library filtered on them.
- Dashboard: the Bibliography tab lists "Cites in base" and "Cited by in base" and links each matching reference to the paper in the base.
