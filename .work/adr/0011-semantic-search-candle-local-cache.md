# Semantic search runs all-MiniLM-L6-v2 in Rust with candle; vectors stay in a per-machine cache

_ADR 0011, recorded 2026-12-09 (session 2026-12-09__semantic-search)._

<!-- Format adapted from mattpocock-skills' domain-modeling (ADR-FORMAT.md): https://github.com/mattpocock/skills.git -->

To reproduce endnote-mcp's semantic search, LiterArthur runs the Hugging Face model `sentence-transformers/all-MiniLM-L6-v2` (pinned revision, read from the shared HF cache, downloaded on first use) with the pure-Rust candle crate, inside a new crate kept out of the core crate so the wasm build stays small. Python sentence-transformers was rejected (ADR 0009 removed Python) and fastembed/ONNX Runtime was rejected because it needs a native library. The card and passage vectors live in a gitignored per-machine cache under `.scratch/` and are rebuilt incrementally from text hashes, not committed like `records.sqlite`, because float output may differ between machines and `literarthur check` compares generated files byte for byte. Consequences: the Mobile Dashboard has no semantic search, and each machine builds its own cache.

Superseded in part by ADR 0013: the model is now `BAAI/bge-small-en-v1.5`, cards have several vectors and a cross-encoder reranks the results; the candle runtime and the per-machine cache stand.
