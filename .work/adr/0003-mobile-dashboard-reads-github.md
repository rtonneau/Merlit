# The Mobile Dashboard reads the base from GitHub and is served by the Pi on the tailnet

_ADR 0003, recorded 2026-11-25 (session 2026-11-25__android-pwa)._

**Status:** superseded by ADR 0018.

<!-- Format adapted from mattpocock-skills' domain-modeling (ADR-FORMAT.md): https://github.com/mattpocock/skills.git -->

To read the base on an Android phone, offline, the Mobile Dashboard is a static read-only PWA that downloads main's tracked files from the GitHub API with a fine-grained read-only token stored on the phone, while its app code is built and served by the Raspberry Pi over `tailscale serve` (HTTPS, tailnet only). We rejected exposing the desktop Dashboard beyond 127.0.0.1 (it writes and launches processes, and is down when the desktop is off) and public hosting of the app (no GitHub Pro for Pages on a private repo; nothing about the base should be public). Consequences: PDFs (OneDrive only) are not on the phone, and installing or updating the app needs the phone on the tailnet.
