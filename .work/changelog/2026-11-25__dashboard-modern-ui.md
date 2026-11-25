---
bump: minor
floor: minor
---
- Dashboard: new Tailwind look; nav shows Issues (N) in red or green and Tasks with the queued count; gear icon opens Settings.
- Dashboard: Library search box filters papers live and runs full-text search on Enter (Search tab removed).
- Dashboard: paper view with card, page text and PDF side by side, page navigation, supplement switch and Open in PdfCraft.
- Machine settings in `env/<COMPUTERNAME>/settings.toml` replace the `LITERARTHUR_PDF_ROOT` environment variable for every tool.
- Issues take an optional `severity: error|warning` (default error).
