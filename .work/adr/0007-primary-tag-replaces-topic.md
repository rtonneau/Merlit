# The first tag is the paper's primary topic; the topic field is dropped

_ADR 0007, recorded 2026-11-26 (session 2026-11-26__extendable-topics)._

<!-- Format adapted from mattpocock-skills' domain-modeling (ADR-FORMAT.md): https://github.com/mattpocock/skills.git -->

A card's `topic:` was one of a hard-coded pair (UHDR, PFAS), duplicated by the `flash` / `pfas` tags, and could not take a paper like a Geant4-DNA method paper. The `topic:` field is removed: the first entry of `tags:` is the paper's Primary tag, any tag of `tags.toml`, so a new topic is just a new tag, and synthesis pages are named `<tag>_<slug>.md`. We rejected keeping a separate, file-based topic list (less migration) because it kept two vocabularies for one idea, and flagged "topic tags" because that still needed a second list.
