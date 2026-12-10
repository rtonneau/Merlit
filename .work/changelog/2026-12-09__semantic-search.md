---
bump: minor
floor: minor
---
- Semantic search with the Hugging Face model all-MiniLM-L6-v2, run in Rust (candle), as in endnote-mcp: one vector per card and per ~150-word window of each page, kept in a gitignored per-machine Vector cache.
- New commands `literarthur embed [--full]`, `literarthur semantic <query> [--hybrid]` and `literarthur related <Key>`; results are papers with their best passages cited as `[@Key, PDF p. N]`.
- New MCP tools `search_semantic`, `search_hybrid` and `find_related`, which work without the Dashboard running.
- New Dashboard Semantic view (Semantic/Hybrid switch, Related papers) and the `/api/semantic` and `/api/related` routes.
