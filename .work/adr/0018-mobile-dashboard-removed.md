# The Mobile Dashboard is removed until it has a non-GitHub data source

_ADR 0018, recorded 2026-12-11 (session 2026-12-11__move-data-out-of-github)._

<!-- Format adapted from mattpocock-skills' domain-modeling (ADR-FORMAT.md): https://github.com/mattpocock/skills.git -->

The Mobile Dashboard read its Snapshot from the GitHub API (ADR 0003), which no longer holds the base, so it is removed with its wasm crate (ADR 0010) and Pi deploy scripts rather than kept disabled; a future design can restore it from the legacy repository with a new source (for example a push from the desktop to the Pi). Supersedes ADR 0003 and ADR 0010.
