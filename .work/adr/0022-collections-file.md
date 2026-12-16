# Collections live in a collections.toml of the Data root, not on the cards

_ADR 0022, recorded 2026-12-16 (session 2026-12-16__nav-bar-and-playlist-sidebar)._

<!-- Format adapted from mattpocock-skills' domain-modeling (ADR-FORMAT.md): https://github.com/mattpocock/skills.git -->

The user groups papers in Collections, nested and partly rule-based (Smart collections). They live in one `collections.toml` of the Data root: each Collection has a stable id, a name, a parent id and either a list of paper folders or saved filters. We rejected a `collections:` field on each card, because one drag would rewrite cards and rebuild INDEX.md and library.bib, be refused under a live Ingest run, and still leave no home for empty, nested or smart Collections; and the per-machine state folder, because Collections should follow the base to every machine. The price is that a paper folder renamed or removed outside Merlit leaves a dangling entry, which `merlit check` reports as a warning.
