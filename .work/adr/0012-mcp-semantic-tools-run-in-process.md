# The MCP semantic tools run the model in the MCP process, not through the Dashboard

_ADR 0012, recorded 2026-12-09 (session 2026-12-09__semantic-search)._

<!-- Format adapted from mattpocock-skills' domain-modeling (ADR-FORMAT.md): https://github.com/mattpocock/skills.git -->

The MCP semantic tools (semantic search, related papers, hybrid search) load the model and read the base's files in the `literarthur mcp` process itself, so they work when the Dashboard is not running. This departs from ADR 0008, where every link tool proxies the Dashboard's HTTP API. The Dashboard server loads its own copy of the model for its Semantic view, and both processes share the same vector cache, so the cache must be written atomically.
