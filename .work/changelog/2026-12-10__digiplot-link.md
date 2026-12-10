---
bump: minor
floor: minor
---
- Each paper can have a `figures.yaml` Figure list: the figures worth digitising (tagged by an agent at ingest or by `literarthur figures tasks --tag` backfill Tasks), with the metadata of every Digitisation; `literarthur check` validates it and records.sqlite gains `figures` and `digitisations` tables.
- digiplot is linked: `literarthur figures prepare|open` builds a digiplot Working project with 300 dpi crops of the PDF page and pre-filled metadata and opens the window (new `digiplot_exe` Machine setting); `literarthur figures import` stores the Export, Overlay and digiplot Figure under `digitised/`, writes records when a record type fits, and refuses to replace verified or cited records without `--force`.
- Auto digitisation: `literarthur figures tasks --digitise` makes Batch Tasks whose agent drives digiplot-mcp; its records stay unverified.
- The Dashboard Paper view has a Figures tab: Open in digiplot, Import, the Overlay next to the PDF page, and Mark verified (the user's click only).
