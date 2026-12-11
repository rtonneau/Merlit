# Per-machine settings live in a tracked env/<COMPUTERNAME>/settings.toml

_ADR 0002, recorded 2026-11-25 (session 2026-11-25__dashboard-modern-ui)._

**Status:** superseded in part by ADR 0016 (the location of the settings and the PDF store).

<!-- Format adapted from mattpocock-skills' domain-modeling (ADR-FORMAT.md): https://github.com/mattpocock/skills.git -->

The base is used from several desktops, each with its own PDF store location and PdfCraft install, so the `$LITERARTHUR_PDF_ROOT` environment variable is retired: every tool (Python and the Dashboard) reads `env/<COMPUTERNAME>/settings.toml`, one tracked file per machine, edited from the Dashboard's Settings view. We accepted committing local paths to git (reversing the old rule never to write the PDF store path in a repo file) because per-machine env setup was invisible, unversioned and easy to lose, while one file per machine keeps machines from overwriting each other.
