---
bump: minor
floor: minor
---
- Semantic search now uses the BAAI/bge-small-en-v1.5 model (reads up to 512 word-pieces instead of 256); the Vector cache rebuilds itself once per machine.
- Card vectors no longer lose the end of long cards: each card gets a summary vector plus one vector per Key finding.
- Semantic and Hybrid search rerank their top 30 results with a cross-encoder, on by default (about 2.5 s per query on CPU); turn it off with `--no-rerank`, MCP `rerank: false` or the Dashboard toggle.
- New `literarthur semantic-eval` scores the search on a question set (`eval/semantic-questions.yaml`): recall@5, recall@10 and MRR, with and without reranking.
