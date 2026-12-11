# The base lives in one OneDrive Data root outside git, PDFs included

_ADR 0016, recorded 2026-12-11 (session 2026-12-11__move-data-out-of-github)._

<!-- Format adapted from mattpocock-skills' domain-modeling (ADR-FORMAT.md): https://github.com/mattpocock/skills.git -->

To make the code shareable and its repository small, every piece of base content (papers with their PDFs and `ocr.json`, issues, tasks, notes, synthesis, tags, authors, generated files, machine settings) leaves git for one OneDrive folder, the Data root `Merlit-data`, found through the per-user User config; the separate PDF store is merged into it and retired. We chose OneDrive over a second git repository (on the Pi or inside OneDrive) because OneDrive already syncs the two desktops and git inside OneDrive corrupts; we accept losing data history beyond OneDrive's file versions, last-writer-wins edits (Batch and Ingest take a Data root lock, `check` reports conflict copies), and the end of Publish, the pre-commit hook and `check --new=REV`. Supersedes the location part of ADR 0002 (settings now under `<Data root>/env/`).
