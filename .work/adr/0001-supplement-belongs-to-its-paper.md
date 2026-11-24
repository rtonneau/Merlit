# A supplement belongs to its paper's folder and key

_ADR 0001, recorded 2026-11-24 (session 2026-11-24__new-sources)._

<!-- Format adapted from mattpocock-skills' domain-modeling (ADR-FORMAT.md): https://github.com/mattpocock/skills.git -->

A paper's supplementary information (SI) is converted into the paper's own folder as a second text, `<stem>.si.lite.md`, with its own page markers (SI PDF page index). Records drawn from it carry `source: si` and are cited `[@Key, SI p. N]`. We rejected giving the SI its own folder and key because syntheses and records would then split one study across two citekeys, and appending it to the main text would break the rule that a page marker is the main PDF's page index.
