# Digitisable figures and their metadata live in a per-paper figures.yaml

_ADR 0015, recorded 2026-12-10 (session 2026-12-10__digiplot-link)._

<!-- Format adapted from mattpocock-skills' domain-modeling (ADR-FORMAT.md): https://github.com/mattpocock/skills.git -->

A figure's whole life (tagged as digitisable, digitised automatically or by hand, verified) needs one checked home with metadata that the records alone cannot carry: data that fits no record type, the method, the digitiser version, axis quantities and the read-off uncertainty. Each paper therefore gets `papers/<folder>/figures.yaml`: the Figure list, one entry per OCR image with its panels and a `digitised` block per digitisation, validated by `literarthur check` and loaded into records.sqlite. We rejected a section of card.md (prose, hard to validate), a figure record type in records.yaml (it would mix candidates with numbers) and sidecars per export (they would scatter the metadata).
