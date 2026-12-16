# The Word plugin is an Office pane served by a local HTTPS service

_ADR 0023, recorded 2026-12-16 (session 2026-12-16__word-plugin-citations-bibliography)._

<!-- Format adapted from mattpocock-skills' domain-modeling (ADR-FORMAT.md): https://github.com/mattpocock/skills.git -->

Merlit citations are edited in a pane inside desktop Word on Windows, built as an Office add-in so that it reuses the web code and the Rust crates; a macro template (often blocked, VBA to maintain) and a native COM add-in (most work, can crash Word) were rejected. Word asks for an HTTPS page and an add-in cannot start a program, so an optional light process, the Word service, starts at sign-in and serves the pane on loopback with a certificate for `localhost` made on the machine, unable to sign other certificates and trusted for the Windows account only. The price is a background process, a certificate to renew and remove, and a per-user add-in registration that Microsoft intends for development, which a test on the user's Word showed to work without administrator rights. The same test loaded the pane over plain `http://localhost`; the user kept the certificate because Microsoft's manifest reference requires HTTPS, and plain HTTP stays the fallback.
