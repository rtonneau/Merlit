# Distribute one merlit binary with cargo-dist, unsigned

_ADR 0020, recorded 2026-12-14 (session 2026-12-14__merlit-installer)._

<!-- Format adapted from mattpocock-skills' domain-modeling (ADR-FORMAT.md): https://github.com/mattpocock/skills.git -->

To let colleagues without Rust or Node install Merlit on Windows and macOS, the Dashboard becomes a library run by `merlit dashboard` (the `merlit-dashboard` executable is removed), so that one binary is the whole install. That binary is released by cargo-dist from GitHub Actions on a version tag (MSI, PowerShell and shell installers, plus `merlit self-update`). Releases are unsigned: the one-line installers do not set the download mark, so SmartScreen and Gatekeeper stay quiet. Signing (Apple Developer, Azure Trusted Signing) can be added later without changing this design.
