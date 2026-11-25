# The tag list lives in a tracked tags.toml, not in AGENTS.md

_ADR 0003, recorded 2026-11-25 (session 2026-11-25__dashboard-edit-tags-authors-citations)._

<!-- Format adapted from mattpocock-skills' domain-modeling (ADR-FORMAT.md): https://github.com/mattpocock/skills.git -->

The allowed tags were the backticked words of AGENTS.md's `## Tags` section, parsed by regex in check.py, the Dashboard and tasks.py. Once the Dashboard can add, describe, rename and remove tags, the list moves to a tracked `tags.toml` at the repository root (tag -> optional one-line description) that every tool reads, and AGENTS.md only points to it. We rejected having the Dashboard rewrite AGENTS.md in place because a tool would then edit the agents' instructions, and a regex over prose cannot hold descriptions safely.
