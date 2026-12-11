# The software becomes the public MIT repo Merlit with a filtered history

_ADR 0019, recorded 2026-12-11 (session 2026-12-11__move-data-out-of-github)._

<!-- Format adapted from mattpocock-skills' domain-modeling (ADR-FORMAT.md): https://github.com/mattpocock/skills.git -->

The code is published as the public MIT repository `rtonneau/Merlit` ("Turning literature into knowledge"), with a full rename (CLI `merlit`, crates, MCP server, `MERLIT_*` variables), done before the first push so no `literarthur` repository goes public. Its history is the old repository's filtered with git filter-repo: code paths only, gps ADRs/glossary/changelog kept but session logs dropped, every author mapped to the university address; the old repository is renamed `LiterArthur-legacy`, kept private and archived as the rollback for the data.
