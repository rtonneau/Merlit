# A "GraphRAG Zero"-style retrieval route for Merlit: investigation

_2026-12-14. Research and design proposal. No production code, template or Data root file was changed; nothing is committed._

## Summary

- **Do not build an embedding graph or topic clusters now.** On the real base (98 papers, 5,173 Passages), nothing built from a Passage graph or from topics found more of the relevant papers, or more of the pages that hold the evidence, than the existing rankings do once the budget is spread across papers.
- **Do build a small Coverage search.** Take the papers of the current Hybrid search ranking and return one Passage per paper instead of three. On 16 broad questions with gold from tags, this reached 76% of the gold papers within 20 Passages, against 34% for today's shape (three Passages per paper) and 42% for plain top-k Passages. On 15 questions with gold from the records database the figures are 68%, 33% and 43%. It needs no graph, no new table and no new dependency.
- **Coverage search brings more papers, not the right page.** The share of gold pages reached is low for every method tested, 11% to 22%. That is a separate weakness, and no method here fixes it.
- **The selection rule that Foundry IQ documents was tested on topics of our own.** It raised recall of embedding clusters and lowered Passage precision, the direction Microsoft reports for GraphRAG Zero. It did not reach more gold papers or more gold pages.
- **Extend the eval first.** The 29 questions measure whether one paper is found. Broad questions need a gold set of many papers, which tags and the records database give almost for free.
- Microsoft has not published the GraphRAG Zero algorithm. Section 1 lists what is confirmed. Nothing in this report is a description of Microsoft's method.

Files: this report; the research notes `research-graphrag-zero.md` and `research-techniques.md`; the prototype `proto/` (in `.scratch/graphrag-zero/`, not committed) (source `proto/src/main.rs`, gold-file script `proto/make-records-gold.py`, full output `proto/out/results.md`).

---

## 1. What GraphRAG Zero is

The full notes, with every quote and source, are in `research-graphrag-zero.md`. Tags are the same as in section 2: `[sourced]`, `[inference]`, and `[hint]` for something seen in a shipped product that Microsoft does not present as a description of the algorithm.

### 1.1 What Microsoft states

All quotes are from the Microsoft Research story of 2026-11-17 ([the Story](https://www.microsoft.com/en-us/research/story/the-evolution-of-graphrag-advancing-systems-and-evaluation-together/), no author named) unless another link is given.

- **The mechanism, in one sentence.** "GraphRAG Zero addresses this with an embedding-derived graph that assembles relevant, representative context." `[sourced]` It delivers "sub-second retrieval latency powered entirely by the geometry of text embeddings". `[sourced]` This is all the Story says about how it works.
- **Two goals.** "relevant diversity, varied query-relevant content, and representative diversity, coverage reflecting the topical structure of the relevant data". `[sourced]`
- **No LLM at index time.** "Compared to the original GraphRAG, this version eliminates LLM calls at index time". `[sourced]` An embedding model is still needed.
- **No LLM at query time, as an option.** It "can be configured to retrieve relevant context without LLM calls at query time either", and "In its real-time configuration, generative-model processing is reserved for the final response." `[sourced]`
- **Other configurations exist and are not described.** "Optional reasoning extensions improve global answer coverage with additional model processing." `[sourced]` A mode with cluster summaries also exists: in Repo Mind Light "it is used in a mode without cluster summarization: retrieval stays grounded in embeddings and chunk retrieval, with graph structure guiding candidate selection rather than relying on precomputed cluster summaries". `[sourced]` ([GitHub Next](https://githubnext.com/projects/repo-mind-light/))
- **Its place in the family.** GitHub Next calls it "the third generation in a family of GraphRAG retrieval approaches". `[sourced]` ([GitHub Next](https://githubnext.com/projects/repo-mind-light/)) The first, GraphRAG, uses an LLM to index and to query. The second, LazyGraphRAG, indexes noun-phrase co-occurrences without an LLM and uses the LLM at query time. `[sourced]` ([LazyGraphRAG blog](https://www.microsoft.com/en-us/research/blog/lazygraphrag-setting-a-new-standard-for-quality-and-cost/))
- **Where it ships.** "GraphRAG Zero is now available as an option within Foundry IQ (Azure AI Search)"; Microsoft Discovery will adopt it through Foundry IQ; "GitHub Next's Repo Mind Light ... ships with GraphRAG Zero". `[sourced]`
- **It is closed.** "The current GraphRAG Zero implementation is proprietary." `[sourced]` ([GitHub Next](https://githubnext.com/projects/repo-mind-light/)) It is not in the open-source `microsoft/graphrag` library (searched at commit `51363e0`, 2026-12-09), and arXiv returns nothing for the exact phrase "GraphRAG Zero" (2026-12-14). `[sourced]`

### 1.2 The published study

- **Setup.** "podcast transcripts and news articles using 200 synthetic questions, split equally between multi-hop and global queries". "Both used the same embedding model and answer generator". `[sourced]`
- **The one number about answers.** "At a 50-chunk retrieval budget, global answer assertion coverage increased from 53.4 percent with vector RAG to 57.4 percent with GraphRAG Zero." `[sourced]` That is 4.0 points, judged by an LLM against generated assertions; no significance test is printed. `[inference]`
- **Retrieval metrics, direction only.** "GraphRAG Zero achieved higher cluster recall and topical fidelity, while vector RAG retained higher chunk precision." `[sourced]` The values are not published.
- **Speed.** "GraphRAG Zero prepared the answer context in 0.93 seconds on average, including query embedding and excluding answer generation." `[sourced]` Hardware and corpus size are not given.
- **Microsoft's own caveat.** "these results are not measurements of the Foundry IQ service." `[sourced]`
- **The baseline is plain vector retrieval.** No comparison with GraphRAG or LazyGraphRAG is reported, and no result for the 100 multi-hop questions. `[sourced]`

### 1.3 The metrics (BenchmarkQED)

The Story says the measures are implemented in [BenchmarkQED](https://github.com/microsoft/benchmark-qed) (code under MIT; read at commit `9f1a1cd`, folder `benchmark_qed/autoe/retrieval_metrics/`). `[sourced]`

| Measure | Microsoft's definition (Story, Table 1) | In the code |
|---|---|---|
| Chunk precision | "Fraction of retrieved text chunks judged relevant to the query" | An LLM rates each (query, chunk) pair from 0 to 3; relevant means 2 or more. |
| Cluster recall | "Fraction of reference topical clusters judged relevant to the query that are represented in the retrieved evidence" | Reference clusters are a k-means of the whole corpus (40 clusters in the public example). A cluster is relevant if at least one of its rated chunks is relevant. It counts as retrieved if it holds a retrieved chunk that is itself relevant. |
| Topical fidelity | "Similarity between the distribution of retrieved relevant evidence across topical clusters and the reference distribution" | 1 minus the Jensen-Shannon distance (SciPy `jensenshannon`, base 2) between the two distributions; total variation distance is the other choice. |

- **These metrics need an LLM judge.** The arithmetic is plain, but the relevance of every chunk comes from an LLM. `[sourced]` They cannot be run as they are inside Merlit's constraints.
- **The reference clusters come from embeddings.** `[sourced]` A method that spreads its picks over embedding clusters is therefore measured on the ground it optimises. `[inference]` Section 5 shows this effect on our base.
- **The repository holds no GraphRAG Zero result**, and its example question sets are smaller than the study's, so the study cannot be reproduced from public files. `[sourced]`

### 1.4 Hints from shipped products

Nothing below is Microsoft's description of the GraphRAG Zero algorithm.

- **Foundry IQ topic graphs.** No Foundry IQ page uses the name "GraphRAG Zero". The link is the Story's sentence above, plus a Microsoft plugin that labels the topic-graph workflow "GraphRAG". `[sourced]` The documentation says: "Graph algorithms use similarity between passage embeddings to build a topic hierarchy" ([transparency note](https://learn.microsoft.com/en-us/azure/foundry/responsible-ai/search/transparency-note)); the algorithm is not named. `[sourced]`
- **Foundry IQ publishes its selection rule.** ([Learn, 2026-12-01](https://learn.microsoft.com/en-us/azure/search/vector-search-how-to-topic-graph)) `[sourced]`
  1. Take an oversampled pool of candidates: at least 1,000 by default, or twice k.
  2. Assign each candidate to its closest topic, by the topic's centroid vector.
  3. "In each round, the topic with the most relevant remaining candidate contributes that candidate. Each other topic contributes its best remaining candidate if that candidate's relevance is within the diversity factor of the leading topic's next candidate."
  4. "The diversity factor is a relative drop-off from 0 to 1"; the default is 0.2.
- **The caller chooses the mode.** "During preview, a knowledge base doesn't automatically identify a query as diverse." `[sourced]` ([Learn](https://learn.microsoft.com/en-us/azure/search/agentic-knowledge-source-how-to-topic-graph))
- **Foundry IQ's own evaluation** (other data and another metric than the Story's): evidence recall up by "up to 13.2 percentage points" on thematic questions, and "19.8%–43.1% more distinct source documents within the same evidence budget". `[sourced]` ([Foundry IQ blog, 2026-11-18](https://techcommunity.microsoft.com/blog/azure-ai-foundry-blog/knowledge-graphs-in-foundry-iq-improve-evidence-recall-with-fewer-tokens/4573663)) More distinct sources in the same budget is also what section 5 finds to be the gain on our base. `[inference]`
- **Settings visible in public packages.** The Foundry IQ build profile has `max_leaf_size: 100`. The Repo Mind Light container has `knn_neighbors=5`, `max_cluster_size=10`, `relative_dropoff_threshold=0.1`, `top_k_initial=1000` and `max_chunks=200`. `[hint]` These suggest small groups and a relative drop-off between groups, in both products. `[inference]` The code that uses them is compiled and was not decompiled.

### 1.5 What is not public

- What a node is, what an edge is, how the graph is clustered, and how the budget is filled.
- How the index is updated, beyond "built and updated continuously at interactive speed".
- The values of cluster recall, topical fidelity and chunk precision; the multi-hop results; the models, the judge, the chunk size, the number of reference clusters.
- Which aggregate "assertion coverage" is.
- Any plan for a paper or an open-source release.

### 1.6 What was not checked

Patents; the authors' other papers; the Medium article (HTTP 403); the video of the announcement; the compiled binaries. Secondary write-ups (doinghun.com, Zenn, baeke.info) were read and add no detail about the mechanism.

---

## 2. Candidate algorithms

The full survey, with every source, is in `research-techniques.md` (963 lines). This section keeps what bears on the decision.

Tags: `[sourced]` = read on the linked page during this investigation; `[sourced*]` = standard content of the linked source, link checked but the passage not re-read; `[inference]` = our reasoning; `[measured]` = the prototype of section 5.

### 2.1 The building blocks

| Technique | What it does | Needs an LLM? | For Merlit | Against |
|---|---|---|---|---|
| kNN graph over Passages | Each Passage linked to its k nearest by cosine; union or mutual (both list each other) | No | Needs only the stored vectors; adding m Passages costs m x n cosines `[inference]` | Same-paper Passages are each other's neighbours, so the graph re-finds papers `[measured]`: 54% of the 10 nearest. Hubness: a few Passages are in very many lists, many in none `[sourced*]` ([Radovanović et al. 2010](https://www.jmlr.org/papers/v11/radovanovic10a.html)); shown on sentence embeddings `[sourced]` ([Nielsen & Hansen 2023](https://arxiv.org/abs/2311.18364)) |
| Hubness remedies: mutual kNN, shared-neighbour weights, CSLS, local scaling | Drop or down-weight edges that only a hub claims | No | Rank-based weights ignore the narrow cosine band of a small model `[inference]` | Mutual kNN leaves nodes isolated unless they are re-attached `[sourced*]` ([Ozaki et al. 2011](https://aclanthology.org/W11-0318/)). `[measured]`: 1,342 single-Passage clusters without re-attachment. Shared-neighbour weights and CSLS were not tested. |
| Louvain, Leiden | Communities by modularity; Leiden adds a refinement step that guarantees connected communities `[sourced*]` ([Traag et al. 2019](https://arxiv.org/abs/1810.08473)); used hierarchically by Microsoft GraphRAG `[sourced]` ([GraphRAG paper](https://arxiv.org/abs/2404.16130)) | No | Milliseconds at this size `[measured]`; deterministic with a fixed node order | A resolution to choose; the partition shifts when the base grows `[measured]` |
| HDBSCAN, k-means | Clusters straight from the vectors | No | Spherical k-means is 100 lines and attaches a new Passage to the nearest centroid `[inference]` | HDBSCAN is weak at 384 dimensions without reduction `[inference]`; k to choose |
| MMR | Pick the next item by relevance minus similarity to those already picked `[sourced*]` ([Carbonell & Goldstein 1998](https://doi.org/10.1145/290941.291025)) | No | 30 lines, no index | Penalises redundancy but has no notion of covering the rest; one weight to tune |
| Proportional selection (xQuAD, PM-2) | Treat aspects as parties and hand out seats by Sainte-Laguë quotients `[sourced*]` ([Dang & Croft 2012](https://doi.org/10.1145/2348283.2348296)) | No, with clusters as aspects `[inference]` | Keeps a dominant aspect dominant | Needs the aspects: with coarse clusters it returns nearly top-k `[measured]` |
| Round-robin across topics with a relative drop-off | Group the candidates by topic; in each round every topic whose best remaining candidate is close enough to the leader's gives one. Documented by Foundry IQ for its topic graphs `[sourced]` ([Learn](https://learn.microsoft.com/en-us/azure/search/vector-search-how-to-topic-graph)) | No | Microseconds per query `[measured]`; the topics can be a plain recursive k-means, with no graph `[inference]` | Raised recall of embedding clusters, lowered precision, found no more gold papers or gold pages `[measured]` |
| Facility location, saturated coverage | Choose the set that best represents the relevant pool; greedy is within 1 - 1/e of optimal `[sourced*]` ([Lin & Bilmes 2011](https://aclanthology.org/P11-1052/); [Nemhauser et al. 1978](https://doi.org/10.1007/BF01588971)). Framed for top-k retrieval as "the best representatives of the relevant documents" `[sourced]` ([Zuccon et al. 2012](https://doi.org/10.1007/978-3-642-28997-2_26)) | No | The published objective closest to "relevant and representative"; no index; 16 ms on a pool of 200 `[measured]` | Limited by the pool; plain facility location did not beat the ranking here `[measured]`. The Lin–Bilmes variant with a per-cluster reward was not tested. |
| DPP (greedy MAP) | Favour sets that are relevant and mutually dissimilar `[sourced]` ([Chen et al. 2018](https://arxiv.org/abs/1709.05135)) | No | | Rewards outliers, which coverage does not `[inference]` |
| Random walks: biased LexRank, GRASSHOPPER, DivRank | Personalised PageRank over a similarity graph, with picks made absorbing for diversity `[sourced*]` ([Zhu et al. 2007](https://aclanthology.org/N07-1013/)) | No | Works on the kNN graph as it is | Diffusion blurs relevance; PageRank did not beat the ranking here `[measured]` |
| RAPTOR without summaries | A cluster tree whose inner nodes are LLM summaries; without them the inner nodes are centroids or medoids | The summaries do | | Without generated text the tree only duplicates its leaves `[inference]` |
| Graph expansion of the pool (GAR) | While reranking, also score the graph neighbours of the best items so far; up to 8% nDCG on MS MARCO `[sourced]` ([MacAvaney et al. 2022](https://arxiv.org/abs/2208.08942)) | No | Reuses the Reranker; raises recall of the pool | Recall, not diversity; more Reranker calls at 2.5 s per 30 texts |

### 2.2 Graph RAG systems and where they need an LLM

| System | Indexing | Retrieval | What is left without an LLM |
|---|---|---|---|
| Microsoft GraphRAG, standard | LLM: entities, relations, community reports | LLM map-reduce | Nothing |
| GraphRAG "fast" | Noun phrases and co-occurrence; LLM community reports | LLM | The graph and its communities `[sourced]` ([indexing methods](https://microsoft.github.io/graphrag/index/methods/)) |
| LazyGraphRAG | None: noun-phrase co-occurrence graph and communities | LLM for query refinement, relevance tests, map and reduce; the matching step ranks Passages by embedding, then communities by their best Passages | The index, and the best-first ranking of communities `[sourced]` ([LazyGraphRAG blog](https://www.microsoft.com/en-us/research/blog/lazygraphrag-setting-a-new-standard-for-quality-and-cost/)) |
| LightRAG, nano-graphrag, PathRAG | LLM-built graph | LLM | Nothing |
| HippoRAG, HippoRAG 2 | LLM open information extraction | Personalised PageRank, with LLM filtering | The PageRank step `[sourced]` ([HippoRAG 2](https://arxiv.org/abs/2502.14802)) |
| KET-RAG | kNN graph and PageRank pick "core" Passages for LLM extraction; keyword-to-Passage bipartite graph without LLM | Local search | The bipartite half `[sourced]` ([KET-RAG](https://arxiv.org/abs/2502.09304)) |
| LinearRAG, SPRIG, LiteSemRAG | None: entities or tokens linked to Passages | None: PageRank | All of it `[sourced]` ([LinearRAG](https://arxiv.org/abs/2510.10114); [SPRIG](https://arxiv.org/abs/2602.23372)) |

Two points from this table matter for the decision:

- The systems that run with no LLM replace extraction by **lexical units** (entities, noun phrases, keywords) linked to Passages. None is an embedding-only graph, and all are evaluated on multi-hop question answering, not on broad questions `[sourced]` (evaluation sets named in each abstract).
- **No source was found that evaluates LLM-free selection on broad or survey questions** `[sourced]` (negative search result, 2026-12-14). The measurements of section 5 are, as far as this search went, the only evidence of that kind available to us.

### 2.3 Curated edges

- At paper level, mixing citations with text similarity gives better clusters than either alone, and the two kinds of cluster differ more in content than in accuracy `[sourced]` ([Boyack & Klavans 2020](https://doi.org/10.1162/qss_a_00085)). Bibliographic coupling beats direct citation and co-citation `[sourced]` ([Waltman et al. 2020](https://doi.org/10.1162/qss_a_00035)).
- These studies are on millions of papers. No study was found for Passage graphs with paper-level curated edges `[sourced]` (negative result).
- The prototype agrees at paper level and adds a caveat: better paper clusters did not mean better retrieval (section 3.3).

### 2.4 Pure-Rust crates

Versions were read from crates.io on 2026-12-14 by the research agent; purity was judged from direct dependencies only.

| Need | Candidates | Recommendation |
|---|---|---|
| kNN | Brute force (the prototype: 60 lines, 0.9 s); `hnsw_rs` 0.3.5 (pure Rust, maintained); `usearch`, `arroy`, `simsimd` are not pure Rust | Brute force. An index only if a full rebuild at 10x becomes a problem. |
| Leiden or Louvain | `rune-leiden` 0.3.0 (zero dependencies, seeded, MIT); `leiden-rs` 0.8.1; `graphrs` 0.12.0; `petgraph` 0.8.3 has PageRank but no community detection | Hand-write: the prototype's Louvain is 90 lines. Both Leiden crates are under a year old. |
| Clustering on vectors | `linfa-clustering` 0.9.0, `kentro` 0.2.1 (spherical k-means), `hdbscan` 0.12.0 | Hand-write spherical k-means if needed. |
| Selection | `rankops` 0.5.1 has RRF and MMR; no established crate for facility location or DPP | Hand-write: each is 30 to 150 lines. |

No new dependency is needed for any option considered here.

---

## 3. Recommended design for Merlit

### 3.1 What the code and the base look like today

- `crates/semantic/src/rank.rs` ranks **papers**, not Passages: RRF (k = 60) of the Card-vector ranking, the best-Passage ranking and, for Hybrid search, BM25. Each paper then lists up to `PASSAGES_PER_PAPER = 3` Passages. The Reranker scores 30 candidate texts, which is the head of about 10 papers, and only reorders them.
- All cosines are brute force over `Vectors` loaded from the Vector cache (`cache.rs`: tables `cards`, `pages`, `passages`, `user_version = 3`, WAL, one transaction per paper).
- The MCP tools (`crates/cli/src/mcp/semantic.rs`) refresh the cache and load every vector on each call. `limit` goes up to 50 papers.
- So Merlit already has the unit that a "representative context" needs: the paper. A result of 20 papers is already spread over 20 sources. What it does not do is trade Passages per paper for more papers under a fixed size.

The base measured by the prototype: 98 papers, 975 Card vectors, 5,173 Passages (53 per paper on average, 7 to 408), 542 Base citation pairs touching 91 papers, 23 tags. Primary tags are coarse: 71 `flash`, 16 `pfas`, 10 `geant4-dna`, 1 `radiolysis`.

### 3.2 Design questions

Each row gives the options, what the prototype measured, and the recommendation. "If built" marks a decision that only applies if the graph route is taken later (see section 6 for the trigger).

| Question | Options | Evidence from the prototype | Recommendation |
|---|---|---|---|
| Graph nodes | Passages; Card vectors (one node per paper); both | A Passage graph with any-paper edges partly re-finds the papers: 54% of a Passage's 10 nearest Passages are in its own paper. A paper graph of Card-vector means gives 5 clusters that agree with tags (tag Jaccard 0.38 inside a cluster, 0.18 across). | Now: no graph. If built: Passages as nodes with **cross-paper edges only**, plus a separate paper graph for curated edges. |
| Edge rule and k | kNN union; mutual kNN; similarity threshold | Union kNN k=10 and k=15 give nearly the same partition (ARI 0.70). Mutual kNN shatters the graph: 1,477 clusters, 1,342 of them single Passages. bge-small cosines sit in a narrow band (10th neighbour at 0.83, all paper pairs at 0.79 on average), so a fixed threshold is fragile. Hubness is real: with k=10, 780 Passages are in nobody's list and one is in 150. | If built: union kNN, k = 10, weight = cosine. Not mutual kNN, not a threshold. |
| Clustering | Louvain or Leiden; HDBSCAN; k-means; none | Louvain at resolution 1 finds 8 clusters of about 650 Passages: too coarse to steer a budget of 20. Resolution 8 gives 80. Clusters mix topic with text genre: one cluster is equations and reaction tables, another is beam delivery. k-means (k=64) agrees poorly with Louvain (ARI 0.23), so "the" topical structure is not stable across methods. | Now: none. If built: topics by recursive two-way k-means down to leaves of at most 100 Passages (129 leaves here), written by hand in `crates/semantic`. It needs no graph, and it is the only grouping that moved a metric in section 5. Louvain by hand (about 120 lines, 15 ms) is the fallback. See section 2 for crates. |
| Storage | Tables in the Vector cache; rebuilt in memory at each load; a separate file | A full kNN build takes 0.9 s on 16 threads now. Louvain takes 15 ms. | Now: nothing to store. If built: a topic id per Passage and one centroid per topic, in two new tables of the Vector cache, keyed by model and revision like the others and filled by `refresh` in its own transaction; bump `user_version` with an additive migration as version 2 to 3 did, so vectors are kept. A `passage_neighbours` table only if a graph is wanted. |
| Incremental updates | Recompute all; update only new rows; attach new Passages by neighbour vote | Holding out every 10th paper: the kept Passages keep their grouping when the new papers are added (ARI 0.83), and attaching the new Passages by the vote of their 10 neighbours agrees with a from-scratch run (ARI 0.80). | If built: attach a new Passage to the nearest centroid (or, with a graph, by the vote of its neighbours), and rebuild the topics fully when more than about 10% of Passages changed or on `embed --full`. Never expose a topic number as a stable id: it changes when the base grows. |
| Selection under a budget | top-k; one Passage per paper; MMR; cluster-balanced (proportional seats); round-robin across topics with a relative drop-off; facility location; PageRank over the graph | See section 5. One Passage per paper is the whole gain in gold papers. On top of it, MMR, cluster-balanced seats, facility location and both PageRank variants are within noise of each other and of the plain ranking. Round-robin across topics spreads over embedding clusters but reaches no more gold papers or gold pages. | **Now: the papers of the Hybrid search ranking, one Passage each.** |
| Results over MCP | Flat Passages; papers with Passages (today's shape); Passages grouped by cluster | The existing shape already groups by paper and carries the citation form `[@Key, PDF p. N]`. A cluster has no name without an LLM, only distinctive terms. | Keep `SemanticResult`. Add `passages_per_paper` (1 to 3). No cluster grouping. |
| Cost now and at 10x | | Section 3.4. | Coverage search adds nothing to index time and microseconds to query time. |
| Reranker | On; off; rerank the selected set | The Reranker reorders the first 10 papers and never drops one, so it cannot change which papers a result of 10 or more holds. It costs about 2.5 s. | Off by default for Coverage search. `rerank: true` stays allowed. |

### 3.3 Curated edges and tags

Should the graph mix embedding edges with Base citations, tags, authors and records?

- **Base citations carry information the embeddings do not.** Only 40% of cited pairs are among each other's 10 nearest papers by Card vector. Cited pairs share tags more than random pairs (Jaccard 0.37 against 0.22), and 96% share their Primary tag.
- **Mixing them in sharpens paper clusters.** Adding citation edges to the Card-vector graph raises agreement with the Primary tag from NMI 0.62 to 0.70 (ARI 0.32 to 0.47).
- **It did not improve retrieval.** PageRank over the paper graph with citation edges reached 0.75 gold-paper recall at 20 Passages. The plain Semantic search ranking reached 0.74 and Hybrid search 0.76. With 16 questions these are the same number.
- **Comparing clusters with tags works only with the whole tag list.** The Primary tag is too coarse here (71 of 98 papers are `flash`), so NMI against it mostly measures the `flash`/`pfas` split.

Recommendation: keep curated structure out of the ranking for now, and use it where it is strong and free: as **gold labels for the eval** (section 4). A later, separate idea worth a ticket is to let Related papers show cited and citing papers next to the nearest ones, since the two lists overlap by less than half.

### 3.4 Cost

Measured on this machine (16 threads), release build, naive dot product:

| Step | Now (98 papers, 5,173 Passages) | At 10x (about 1,000 papers, 52,000 Passages), extrapolated |
|---|---|---|
| `Cache::load` (every MCP call does it) | 90 to 100 ms | about 1 s, and about 80 MB of vectors in memory. This is an existing cost, not one the new route adds. |
| Coverage search selection | under 0.2 ms | the same: it works on the ranked papers |
| Full Passage kNN build (if built) | 0.9 s wall, about 14 s of one core | about 90 s wall, quadratic. Per new paper: 53 x 52,000 cosines, about 0.1 s |
| Louvain (if built) | 15 ms | about 0.2 s |
| MMR / facility location on a pool of 200 (if built) | 2.8 ms / 16 ms | the same: the pool size is fixed |
| Round-robin across topics on a pool of 1,000 (if built) | 0.06 to 0.15 ms | the same. Building the topics was not timed separately. |

The 10x column is arithmetic on the measured numbers, not a measurement.

### 3.5 The proposed Coverage search

- **What it is.** Hybrid search, asked for breadth: more papers, one Passage per paper, no Reranker.
- **Core change.** In `rank.rs`, `PASSAGES_PER_PAPER` becomes an argument of `search` (default 3). Nothing else in the ranking changes.
- **MCP.** `search_hybrid` and `search_semantic` gain `passages_per_paper` (1 to 3, default 3). The tool description says when to use 1: a survey or "what does the base say about X" question, with `limit` 20 to 50. A separate `mode: "coverage"` preset (limit 20, one Passage per paper, `rerank: false`) is an option if a single switch is clearer for the agent.
- **CLI.** `merlit semantic --passages-per-paper N`.
- **Constraints kept.** Local, CPU-only, no LLM. No change to the Vector cache, so nothing new to write atomically. The core crate is untouched.
- **What it is not.** It is not a graph method and it does not claim to reproduce GraphRAG Zero.
- **What it does not solve.** It tells the agent which papers to open. It does not find the page that holds a value better than today's search does (section 5.3).

---

## 4. Evaluation plan

### 4.1 What is missing

`merlit semantic-eval` scores the rank of the first expected paper (recall@5, recall@10, MRR). A broad question has many right papers, and the question is how many of them fit in a context of fixed size.

### 4.2 Question kinds

Keep the 29 questions as the **specific** set and the guard against regression. Add a **broad** set with three sources of gold labels, none of which needs an LLM or hand labelling of Passages:

| Source of gold | Example question | Gold | Cost to label |
|---|---|---|---|
| Tags | "What methods exist to destroy perfluorinated pollutants?" | every paper carrying `pfas` | Write one question per tag or tag pair. The prototype has 16. |
| The records database | "Which papers report a G-value for hydrogen peroxide?" | papers with a record of `type = gvalue` and `species = H2O2` in `records.sqlite`, with the record's page | Write the question and the filter. Gold is page-level. The prototype has 15. |
| Synthesis pages | the page's own `question:` frontmatter | the Keys and records the page cites | Free, once pages exist. There is one page today, on 3 papers, so this source is for later. |

Tags are noisy gold (a paper about protons may not carry `proton`), so read tag-based numbers as comparisons between methods, not as absolute recall.

### 4.3 Metrics

All are computed for a budget B of Passages (10, 20, 50):

- **Gold-paper recall**: gold papers with at least one selected Passage, divided by min(gold papers, B).
- **Passage precision**: share of selected Passages that belong to a gold paper.
- **Gold-page recall** (records and synthesis questions): gold (Key, page) pairs with a selected Passage on that page, divided by min(gold pages, B). Foundry IQ calls its own measure of this kind evidence recall. It is strict: a value restated on another page does not count.
- **Tag-facet recall**: of the other tags that at least two gold papers carry, the share carried by a selected gold paper. It measures breadth inside the gold set.
- **Cluster recall and topical fidelity, after BenchmarkQED** (section 1.3): 40 k-means clusters of all Passages; recall is the share of clusters holding a relevant Passage that the selection reaches with a relevant Passage; fidelity is 1 minus the Jensen-Shannon distance between the two distributions. BenchmarkQED takes relevance from an LLM judge. Without one, relevance has to be a proxy: a Passage on a gold page, or a Passage of a gold paper among the 1,000 nearest. Use both as diagnostics only: the clusters come from the same embeddings as the search, so a method that spreads over embedding clusters scores well by construction.
- **Mean query time.**

What cannot be measured locally is the measure Microsoft leads with, the completeness of the generated answer, since it needs an LLM to write and to judge the answer.

### 4.4 In the code

- `eval/semantic-questions.yaml` in the Data root gains optional fields: `kind: broad`, and one of `gold_tag: [..]` or `gold_records: {type, species}`; `expected` stays for specific questions. The hand-written YAML subset parser in `eval.rs` grows by these fields.
- `eval.rs` gains a `BroadReport` next to `EvalReport`. `merlit semantic-eval` prints both tables.
- The template of the Data root that documents the eval file changes in the same commit.

---

## 5. Prototype results

### 5.1 What was run

`proto/` (in `.scratch/graphrag-zero/`, not committed) is a throwaway Rust binary outside the workspace. It uses `merlit-semantic` and `merlit-core` as they are, with hand-written kNN, Louvain, spherical k-means, recursive two-way k-means, MMR, proportional seat allocation, round-robin across topics, greedy facility location and personalised PageRank. No dependency was added.

Data, and what was touched:

- The dev state folder only holds caches made by tests with the fake embedder, and `tests/fixture/` has one paper, so neither can show clusters. The prototype therefore read a **copy** of the real Vector cache, placed in the session's temp folder, not in the repository.
- It read the Data root's cards, reference lists and `eval/semantic-questions.yaml` through `DiskSource`, and `records.sqlite` in read-only mode. It wrote nothing to the Data root, the User config or the state folder.
- The gold file of the records questions (Keys and pages) was written to the session's temp folder, not to the repository.
- Build artifacts went to the workspace `target/` folder.

Three question sets:

- **16 tag questions**: one per tag with 10 or more papers, worded without the tag's name; gold = the papers carrying the tag (10 to 38 papers each).
- **15 records questions**: gold = the pages on which a matching record was taken, from a filter on `records.sqlite` (for example, G-values of hydrogen peroxide; records with an oxygen condition). 5 to 73 papers and 10 to 124 pages each, 536 pages in all.
- **The 29 specific questions** of the eval set.

Two selection rules were added after reading what the products publish (section 1.4). They run on **topics of our own**, made by recursive two-way k-means, because the products' topic builders are not public:

- leaves of at most 100 Passages (129 topics), drop-off 0.2, pool of 1,000: the documented Foundry IQ defaults;
- leaves of at most 10 Passages (1,187 topics), drop-off 0.1, pool of 1,000: the values seen in the Repo Mind Light container.

Neither is a test of GraphRAG Zero.

### 5.2 Tag questions, 20 Passages

Cluster recall and topical fidelity are the BenchmarkQED-style diagnostics of section 4.3, with "a Passage of a gold paper among the 1,000 nearest" as relevance.

| Method | Gold-paper recall | Passage precision | Papers | Tag-facet recall | Cluster recall | Topical fidelity |
|---|---|---|---|---|---|---|
| top-k Passages (plain vector retrieval) | 0.42 | 0.71 | 11.3 | 0.86 | 0.22 | 0.52 |
| today's shape: Semantic search, 3 Passages per paper | 0.34 | 0.79 | 7.0 | 0.78 | 0.26 | 0.54 |
| **one per paper, Hybrid search ranking** | **0.76** | 0.62 | 20.0 | **0.96** | 0.24 | 0.54 |
| one per paper, Semantic search ranking | 0.74 | 0.60 | 20.0 | 0.94 | 0.23 | 0.54 |
| one per paper, nearest Passages first | 0.70 | 0.60 | 19.2 | 0.91 | 0.21 | 0.51 |
| MMR (lambda 0.7) | 0.50 | 0.68 | 13.4 | 0.91 | 0.30 | 0.53 |
| MMR, one per paper | 0.70 | 0.61 | 19.2 | 0.95 | 0.27 | 0.54 |
| cluster-balanced, Louvain clusters (resolution 1) | 0.43 | 0.71 | 11.7 | 0.84 | 0.23 | 0.53 |
| cluster-balanced, Louvain clusters (resolution 8) | 0.47 | 0.71 | 12.2 | 0.90 | 0.23 | 0.51 |
| cluster-balanced (resolution 8), one per paper | 0.70 | 0.60 | 19.2 | 0.94 | 0.24 | 0.55 |
| facility location | 0.48 | 0.71 | 12.4 | 0.85 | 0.26 | 0.54 |
| facility location, one per paper | 0.71 | 0.61 | 19.2 | 0.92 | 0.24 | 0.55 |
| Passage-graph PageRank, one per paper | 0.72 | 0.59 | 20.0 | 0.93 | 0.20 | 0.51 |
| paper-graph PageRank with Base citations, one per paper | 0.75 | 0.61 | 20.0 | 0.94 | 0.23 | 0.53 |
| round-robin across topics (leaves of 100, drop-off 0.2) | 0.46 | 0.61 | 13.8 | 0.90 | **0.33** | 0.56 |
| round-robin across topics (leaves of 10, drop-off 0.1) | 0.46 | 0.69 | 12.3 | 0.87 | 0.24 | 0.54 |
| round-robin (leaves of 100), one per paper | 0.61 | 0.51 | 20.0 | 0.94 | 0.32 | **0.59** |
| round-robin (leaves of 10), one per paper | 0.70 | 0.56 | 20.0 | 0.93 | 0.23 | 0.52 |

At 50 Passages:

| Method | Gold-paper recall | Passage precision | Cluster recall | Topical fidelity |
|---|---|---|---|---|
| top-k Passages | 0.59 | 0.72 | 0.35 | 0.60 |
| today's shape | 0.58 | 0.65 | 0.37 | 0.63 |
| one per paper, Hybrid search ranking | **0.89** | 0.38 | 0.32 | 0.59 |
| MMR | 0.63 | 0.67 | 0.42 | 0.63 |
| round-robin across topics (leaves of 100, drop-off 0.2) | 0.60 | 0.48 | **0.57** | **0.68** |
| round-robin (leaves of 100), one per paper | 0.83 | 0.35 | 0.43 | 0.64 |

At 10 Passages the order is the same as at 20. The full tables, per question, are in `proto/out/results.md`.

### 5.3 Records questions

Gold-page recall is the share of gold pages with a selected Passage on them (section 4.3).

| Method | Gold-paper recall, 20 | Gold-paper recall, 50 | Gold-page recall, 20 | Gold-page recall, 50 |
|---|---|---|---|---|
| top-k Passages | 0.43 | 0.55 | 0.16 | 0.20 |
| today's shape | 0.33 | 0.51 | 0.14 | 0.17 |
| **one per paper, Hybrid search ranking** | **0.68** | **0.93** | 0.17 | 0.18 |
| one per paper, Semantic search ranking | 0.66 | 0.92 | 0.16 | 0.17 |
| MMR | 0.47 | 0.57 | 0.14 | 0.20 |
| facility location | 0.47 | 0.57 | 0.15 | 0.19 |
| cluster-balanced, Louvain clusters (resolution 8) | 0.45 | 0.54 | 0.16 | 0.19 |
| paper-graph PageRank with Base citations, one per paper | 0.67 | 0.89 | 0.16 | 0.17 |
| round-robin across topics (leaves of 100, drop-off 0.2) | 0.46 | 0.65 | 0.14 | 0.15 |
| round-robin across topics (leaves of 10, drop-off 0.1) | 0.43 | 0.58 | 0.15 | **0.22** |
| round-robin (leaves of 100), one per paper | 0.60 | 0.91 | 0.12 | 0.15 |

Across all 21 methods and the three budgets, gold-page recall stays between 0.11 and 0.22.

### 5.4 What the numbers say

1. **Spreading over papers is the gain, on both question sets.** At 20 Passages, the methods with one Passage per paper reach 0.61 to 0.76 of the gold papers on tag questions and 0.60 to 0.68 on records questions. The methods with no cap per paper reach 0.34 to 0.50 and 0.33 to 0.47.
2. **The embedding graph adds nothing on top.** Among the one-per-paper methods, the two that use no graph and no cluster (the current rankings) are at the top. Cluster-balanced seats, facility location, PageRank and round-robin across topics do not beat them.
3. **Cluster-balanced seats over coarse clusters is top-k in disguise.** With 8 clusters, the 200 nearest Passages fall in one or two of them, and proportional seats then return almost the top-k list.
4. **Round-robin across topics reproduces the pattern Microsoft reports, on embedding-defined metrics only.** With leaves of 100 and drop-off 0.2, cluster recall rises from 0.22 to 0.33 at 20 Passages and from 0.35 to 0.57 at 50, while Passage precision falls from 0.71 to 0.61 and from 0.72 to 0.48. Higher cluster recall and topical fidelity with lower precision is what Microsoft reports for GraphRAG Zero against vector retrieval (section 1.2). On this base it did not turn into evidence:
   - gold-paper recall stays at the top-k level (0.46 against 0.42 at 20 Passages);
   - gold-page recall is not higher (0.14 against 0.16 at 20, 0.15 against 0.20 at 50);
   - on the specific questions it loses expected papers (0.78 against 0.88 at 20 Passages);
   - when relevance is "a Passage on a gold page" instead of "a Passage of a gold paper", its lead in cluster recall nearly disappears (0.11 against 0.13 at 20, 0.20 against 0.18 at 50).
5. **With very small topics the rule is close to top-k.** With leaves of 10 it scores like top-k on every column. Most of the nearest Passages are then each alone in their topic, so the first round returns them in rank order `[inference]`.
6. **No method finds the right page well.** Gold-page recall is 0.17 for Coverage search and 0.16 for top-k at 20 Passages. The measure is strict, and records are often taken from tables and figures, so read it as a lower bound `[inference]`. It still says that Coverage search answers "which papers" and not "which page". For a question of the form "which papers report X", the records database is the exact source.
7. **No regression on specific questions for one Passage per paper.** With 20 Passages it reaches 0.97 of the expected papers (Semantic search ranking), against 0.83 for today's shape.
8. **A side finding: 5.8% of Passages are pieces of reference lists**, and 5 to 8% of what each method selects is such a Passage. Dropping or down-weighting them is a cheap, separate improvement.

### 5.5 Limits of this evidence

- **No relevance judgments.** BenchmarkQED takes relevance from an LLM judge. Here relevance is a proxy (the paper carries a tag; the page holds a record). The cluster recall and topical fidelity above are therefore not comparable with Microsoft's, whose values are not published anyway.
- **Answer quality was not measured.** Microsoft's headline result is 4 points of answer completeness judged by an LLM. Whether the wider spread of the round-robin rule would give better answers from this base is unknown.
- **The topics are ours.** Recursive two-way k-means stands in for a topic builder that is not public. Each Passage belongs to its leaf; Foundry IQ assigns candidates to the closest topic centroid among the topics near the query. The documentation does not say how a round that overflows the budget is cut; the prototype keeps the most relevant.
- **The drop-off of 0.2 hardly bites on these scores.** Over the 60 questions the cosine to the query is 0.78 for the nearest Passage, 0.69 for the 200th and 0.64 for the 1,000th. About 900 of the 1,000 nearest Passages are within 20% of the best one, and about 155 within 10%. With the documented default, what was tested is therefore close to "one Passage per topic in rank order". A rescaled score would bring the rule closer to top-k `[inference]`.
- **Tag gold is at paper level**, which favours a method that spreads over papers, and it is incomplete. The head Card vector text contains the tags, which helps the rankings that use Card vectors. The records questions were added because their gold is at page level and does not come from tags; they give the same order for gold papers.
- **16 and 15 broad questions.** Differences of a few points are noise.
- **98 papers.** A budget of 20 already covers a fifth of the base. At 1,000 papers a broad question may have 300 relevant papers, and choosing which 20 to show becomes a harder problem that this base cannot test.
- **Not tested:** saturated coverage with a per-cluster reward (Lin–Bilmes), shared-neighbour and CSLS edge weights, mutual kNN with re-attachment. Parameters (pool sizes, lambda, resolutions, leaf sizes) were set once and not tuned.

---

## 6. Recommendation

**No-go** on an embedding-derived graph or topic clusters as a retrieval route, at this base size. Three reasons:

1. nothing built on a graph or on topics reached more gold papers than one Passage per paper from the existing ranking;
2. the one rule that did spread the selection as Microsoft describes reached no more gold pages, and cost precision on specific questions;
3. the gain Microsoft publishes is 4 points of LLM-judged answer completeness on other data, with an algorithm that is not public, so there is no method to port and no local way to check that gain.

**Go** on two small pieces of work:

1. broad questions and metrics in `semantic-eval`, with gold from tags and from the records database;
2. Coverage search: `passages_per_paper`, so that a survey question gets 20 to 50 papers with one Passage each.

**Revisit when** one of these holds:

- the base passes about 300 papers;
- the broad eval shows gold-paper recall under about 0.6 at 20 Passages for one Passage per paper;
- a small hand-labelled set of relevant Passages exists and shows that spreading over topics finds evidence that one Passage per paper misses;
- Microsoft publishes the algorithm.

Then rerun `proto/` (in `.scratch/graphrag-zero/`, not committed) first (it takes a cache copy, a Data root and the gold file).

### Ticket outline

| # | Ticket | Notes |
|---|---|---|
| 1 | Broad questions in the eval set | Question file fields, `BroadReport`, gold from tags; the 16 prototype questions as the starting set; Data root template updated. |
| 2 | `passages_per_paper` in the rankings | `rank::search` argument, CLI flag, test on the fake embedder. Default stays 3. |
| 3 | Coverage search over MCP and in the Dashboard | Tool parameter and description (when to use 1, with which `limit`), `rerank` default off in that case; Dashboard toggle if wanted. |
| 4 | Gold from the records database | Broad questions whose gold is a `records.sqlite` filter, with gold-page recall. The 15 prototype questions and `proto/make-records-gold.py` are the starting set. |
| 5 | Why gold pages are missed | Read the misses of ticket 4: table and figure pages, Passage windows, the strictness of the measure. Decide whether questions of the form "which papers report X" should be sent to the records database in the agent's rules. |
| 6 | Reference-list Passages | Detect them (the prototype's rule: 6 or more year-like numbers), measure the effect of dropping them on both eval sets. Independent of the rest. |
| 7 | ADR and glossary | The ADR below; a **Coverage search** entry in `.work/GLOSSARY.md`. |

Tickets 1 and 2 are independent. Ticket 3 needs 2. Ticket 4 needs 1. Ticket 5 needs 4.

---

## 7. Draft ADR

The answer on the graph is no-go, so this ADR records the decision that was taken instead.

> # Broad questions get one Passage per paper from the Hybrid search ranking, not an embedding graph
>
> _ADR 0020, drafted 2026-12-14._
>
> For survey questions, Merlit adds Coverage search: the papers of the Hybrid search ranking, each with one Passage instead of three, without the Reranker, so that a fixed number of Passages reaches more papers. A retrieval route modelled on Microsoft's GraphRAG Zero (a graph derived from embeddings, clusters, a representative selection) was prototyped and rejected for now. On the base of 98 papers and 5,173 Passages, one Passage per paper reached 76% of the gold papers in 20 Passages against 34% for three Passages per paper and 42% for the nearest Passages, on 16 broad questions whose gold set is the papers carrying a tag; on 15 questions whose gold comes from the records database the figures were 68%, 33% and 43%. A Passage kNN graph with Louvain communities, cluster-balanced selection, facility location, MMR and PageRank over Passages or over papers with Base citations did not improve on it. Round-robin selection across topics with a relative drop-off, the rule Azure AI Search documents for its topic graphs, spread the selection over more embedding clusters at a cost in precision, but reached no more gold papers and no more of the pages that hold a matching record. Microsoft has not published its algorithm, so the rejected prototype is our own reconstruction from open techniques, not a test of theirs, and the answer quality Microsoft reports cannot be checked without an LLM judge. Coverage search says which papers to open, not which page: every method tested reached under a quarter of the gold pages. Consequences: no new table in the Vector cache and no new dependency; `semantic-eval` gains broad questions with gold from tags and from the records database; the graph is reconsidered when the base passes about 300 papers, when the broad eval shows that one Passage per paper misses too many gold papers, when labelled Passages show that topic spreading finds evidence it misses, or when the algorithm is published.

Proposed glossary entry:

> **Coverage search**:
> Hybrid search asked for breadth: more papers, one Passage per paper, no Reranker, for a question that many papers answer.
> _Avoid_: global search, GraphRAG, survey mode
