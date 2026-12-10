# LiterArthur links digiplot-core as a pinned git dependency

_ADR 0014, recorded 2026-12-10 (session 2026-12-10__digiplot-link)._

<!-- Format adapted from mattpocock-skills' domain-modeling (ADR-FORMAT.md): https://github.com/mattpocock/skills.git -->

LiterArthur has to create digiplot Projects (a figure crop with pre-filled metadata) and read them back on import. The `literarthur` CLI and the Dashboard server (never the core or wasm crates, so the Mobile Dashboard build is untouched) therefore depend on `digiplot-core` from the public `rtonneau/digiplot` repository, pinned to a release tag (v1.0.0 to start). We chose this over shelling out to the digiplot binary or driving `digiplot-mcp`: digiplot-core is UI-free and meant for this, and the binary is needed only to open the window, its path set in the Machine settings. The price is that a digiplot Project-format or Export change needs a tag bump here, done on purpose.
