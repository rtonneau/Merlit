# Works cited without a paper live in references.bib, not on cards

_ADR 0024, recorded 2026-12-16 (session 2026-12-16__word-plugin-citations-bibliography)._

<!-- Format adapted from mattpocock-skills' domain-modeling (ADR-FORMAT.md): https://github.com/mattpocock/skills.git -->

A manuscript cites works that are not in the base, so Merlit keeps them as Listed references in a hand-editable `references.bib` of the Data root, apart from the generated `library.bib`. We rejected cards without a PDF, because every check, search and Library feature assumes a card has a paper text, and adding the entries to `library.bib`, because a rebuild drops every entry without a card. The price is two sources of bibliographic data: a paper with the same DOI takes over from its Listed reference.
