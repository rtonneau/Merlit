---
bump: minor
floor: minor
---
- Cards no longer have a `topic:` field: the first tag is the paper's Primary tag, and any tag of `tags.toml` can be one, so a new subject is just a new tag. `check.py` rejects a leftover `topic:` line.
- INDEX.md and the Dashboard Library drop the Topic column, badge and filter.
- The Dashboard card editor marks the Primary tag with ★; ☆ on another ticked tag makes it primary, and the other tags stay sorted after it.
- Synthesis pages are named `<tag>_<slug>.md` with a `tag:` field (the existing page is now `flash_oxygen-depletion-and-flash.md`).
- An issue ruling `primary: <tag>` replaces `move: <topic>` for generated tasks.
