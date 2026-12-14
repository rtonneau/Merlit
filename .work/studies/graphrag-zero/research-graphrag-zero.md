# GraphRAG Zero: what is public, and what is not

Research date: 2026-12-14. Web research only; no code from any downloaded artifact was run.

**How to read this file**

- `[sourced]` = the statement is in the linked source; quotes are exact.
- `[inference]` = my reading or deduction; not stated by any source.
- `[hint]` = seen in a public artifact of a product that ships GraphRAG Zero (or a related tool). A hint is
  not Microsoft Research's published description of the method.
- "Story" = the Microsoft Research article of 2026-11-17 (source S1). It is the only primary source that
  describes GraphRAG Zero by name with evaluation results.

**The one-paragraph answer.** Microsoft Research has published *what GraphRAG Zero achieves* and *in which
products it ships*, but **not how it works**. There is no paper, no open-source code and no algorithm
description. The words "embedding-derived graph" are the whole public description of the mechanism.
Everything more specific (k-nearest-neighbour graph, cluster size, drop-off sampling, topic centroids)
comes from product artifacts and product documentation, which never state that they describe the
configuration Microsoft Research evaluated.

---

## 1. Confirmed facts

All quotes in 1.1 to 1.6 are from the Story unless another source is named:
<https://www.microsoft.com/en-us/research/story/the-evolution-of-graphrag-advancing-systems-and-evaluation-together/>
(published 2026-11-17, modified 2026-11-18, no author byline).

### 1.1 What it is

- `[sourced]` It is presented as the latest version of GraphRAG and as a product-grade technology:
  "Together, they have now brought a new and lightweight version of GraphRAG – GraphRAG Zero – into
  products."
- `[sourced]` Purpose: "GraphRAG Zero gives AI agents the connected context they need to reason, make
  decisions, and act, built and updated continuously at interactive speed."
- `[sourced]` The only statement about the mechanism: "GraphRAG Zero addresses this with an
  embedding-derived graph that assembles relevant, representative context."
- `[sourced]` It relies on embeddings only: "delivering sub-second retrieval latency powered entirely by the
  geometry of text embeddings."
- `[sourced]` Meaning of the name: "That is the practical meaning of "Zero": retrieval at the pace of an
  interactive conversation."
- `[sourced]` Two design goals named: "relevant diversity, varied query-relevant content, and representative
  diversity, coverage reflecting the topical structure of the relevant data".
- `[sourced]` GitHub Next calls it the third generation: "GraphRAG Zero is the third generation in a family
  of GraphRAG retrieval approaches from Microsoft Research."
  (<https://githubnext.com/projects/repo-mind-light/>, page dated 2026-04-24)
- `[sourced]` The Story's Figure 1 places it as the third column, "GraphRAG Zero — Realtime preparation of
  representative context", under "PRODUCT ADOPTION", after GraphRAG ("Whole-dataset sensemaking") and
  LazyGraphRAG ("Affordable querying from local to global"), and before "Agent memory" ("ONGOING
  RESEARCH"). (Text read from the figure image.)

### 1.2 Indexing cost

- `[sourced]` No LLM at index time: "Compared to the original GraphRAG, this version eliminates LLM calls at
  index time".
- `[sourced]` The claim is about LLM calls. An embedding model is still needed: the Story says both systems
  in the study "used the same embedding model".
- `[sourced]` No cost figure (money, tokens, time per document) is given for GraphRAG Zero indexing. The only
  cost figure in the Story is for LazyGraphRAG: "In our evaluation, this reduced indexing cost to 0.1
  percent of full GraphRAG's."
- `[sourced]` Updates: the index is "built and updated continuously at interactive speed" (Story). How
  updates are done is not described.

### 1.3 Retrieval steps

- `[sourced]` Optional LLM-free retrieval: it "can be configured to retrieve relevant context without LLM
  calls at query time either".
- `[sourced]` Real-time configuration: "In its real-time configuration, generative-model processing is
  reserved for the final response."
- `[sourced]` Other configurations exist: "Optional reasoning extensions improve global answer coverage with
  additional model processing." They are not described.
- `[sourced]` A mode with cluster summaries exists, because Repo Mind Light is said not to use it: "In Repo
  Mind Light it is used in a mode without cluster summarization: retrieval stays grounded in embeddings and
  chunk retrieval, with graph structure guiding candidate selection rather than relying on precomputed
  cluster summaries." (<https://githubnext.com/projects/repo-mind-light/>)
- `[sourced]` **No source describes the retrieval steps of GraphRAG Zero itself** (what is a node, what is an
  edge, how candidates are ranked or sampled). See sections 3 and 4.

### 1.4 Benchmark numbers and setup

- `[sourced]` Data and questions: "we applied these measures to podcast transcripts and news articles using
  200 synthetic questions, split equally between multi-hop and global queries."
- `[sourced]` Main result: "At a 50-chunk retrieval budget, global answer assertion coverage increased from
  53.4 percent with vector RAG to 57.4 percent with GraphRAG Zero."
  `[inference]` The difference is 4.0 percentage points; the Story does not print this number or any
  significance test.
- `[sourced]` Controls: "Both used the same embedding model and answer generator, producing one response per
  query."
- `[sourced]` Retrieval metrics, direction only: "GraphRAG Zero achieved higher cluster recall and topical
  fidelity, while vector RAG retained higher chunk precision."
- `[sourced]` Interpretation by Microsoft: "More representative evidence supported more complete global
  answers, showing why the relevant-chunk fraction alone was insufficient to guide development."
- `[sourced]` Scope warning by Microsoft: "The research evaluation below helps explain the approach behind
  today's release; these results are not measurements of the Foundry IQ service."
- `[sourced]` The baseline is plain vector RAG. No comparison of GraphRAG Zero against GraphRAG or
  LazyGraphRAG is reported in the Story.
- `[sourced]` **Not published** (checked in the Story text and its three figures): the values of cluster
  recall, topical fidelity and chunk precision; any result for the 100 multi-hop questions; the embedding
  model; the answer generator; the judge model; the chunk size; the number of reference clusters; variance or
  significance.
- `[inference]` "Podcast transcripts and news articles" match the two datasets shipped with BenchmarkQED
  ("Transcripts of 70 episodes of the Behind the Tech podcast series" and "A collection of 1,397
  health-related news articles from the Associated Press",
  <https://github.com/microsoft/benchmark-qed/blob/main/README.md>). The Story does not name the datasets,
  so this identification is likely but not confirmed.

### 1.5 Latency

- `[sourced]` "GraphRAG Zero prepared the answer context in 0.93 seconds on average, including query
  embedding and excluding answer generation."
- `[sourced]` Comparison given only in words: "LazyGraphRAG and deep-research-style workflows can spend a
  minute or more gathering and analyzing evidence".
- `[sourced]` Not stated: hardware, corpus size, embedding service (local or remote), percentile values, and
  the vector RAG latency under the same conditions.

### 1.6 Availability, licence, roadmap

- `[sourced]` Foundry IQ: "GraphRAG Zero is now available as an option within Foundry IQ (Azure AI Search),
  bringing graph-guided retrieval to applications that need relevant, representative evidence at
  interactive speeds."
- `[sourced]` Microsoft Discovery: "Microsoft Discovery is also committing to adopt GraphRAG Zero through
  Foundry IQ to support scientific research."
- `[sourced]` Repo Mind Light: "GitHub Next's Repo Mind Light, a tool for repository understanding, ships
  with GraphRAG Zero and is available as a public container integrated with GitHub Agentic Workflows."
- `[sourced]` Internal use: "GraphRAG Zero is already widely used across Microsoft."
- `[sourced]` Licence of the implementation: "The current GraphRAG Zero implementation is proprietary." and
  "The source repository remains private because the current GraphRAG Zero implementation is proprietary.
  The public Docker image exposes the practical interface to Repo Mind Light without exposing that source."
  (<https://githubnext.com/projects/repo-mind-light/>)
- `[sourced]` Foundry IQ knowledge graphs are in public preview: "Knowledge graph retrieval is in Public
  Preview" (<https://learn.microsoft.com/en-us/azure/search/knowledge-graph-features-overview>, updated
  2026-12-02); API version `2026-11-01-preview`
  (<https://learn.microsoft.com/en-us/azure/search/vector-search-how-to-topic-graph>).
- `[sourced]` It is **not** in the open-source GraphRAG library: a search of the `microsoft/graphrag`
  repository at commit `51363e0` (2026-12-09) for "graphrag zero", "graphrag-zero", "graphrag_zero" and
  "GraphRAGZero" returns nothing; the latest release is v3.3.0 (2026-10-08).
  (<https://github.com/microsoft/graphrag>)
- `[sourced]` No paper: the arXiv API returns 0 results for the exact phrase "GraphRAG Zero" (2026-12-14).
  The Story links no paper for GraphRAG Zero.
- `[sourced]` Roadmap: no statement found about a paper, an open-source release or general availability of
  GraphRAG Zero. The Story's forward-looking text is about agent memory: "Our ongoing research explores
  methods for preparing useful context efficiently as knowledge changes ... This includes configurations
  that work with or without embeddings".

### 1.7 Relation to GraphRAG, fast NLP indexing and LazyGraphRAG

- `[sourced]` Fast indexing (first extension): "Our first extension of the original GraphRAG approach reduced
  this cost by constructing a concept-co-occurrence graph using conventional natural language processing
  methods, then generating community reports from the associated source text. It is available as the fast
  indexing option in the Microsoft GraphRAG library." (Story)
- `[sourced]` The library documents it: "entities are noun phrases extracted using NLP libraries such as NLTK
  and spaCy"; "relationships are defined as text unit co-occurrence between entity pairs"; command
  `graphrag index --method fast`.
  (<https://github.com/microsoft/graphrag/blob/main/docs/index/methods.md>)
- `[sourced]` LazyGraphRAG (second generation): "The second-generation system, LazyGraphRAG, extended the
  idea by deferring all generative-model use until query time." (Story). Its own blog (2024-11-25):
  "LazyGraphRAG data indexing costs are identical to vector RAG and 0.1% of the costs of full GraphRAG."
  and its index "Uses NLP noun phrase extraction to extract concepts and their co-occurrences".
  (<https://www.microsoft.com/en-us/research/blog/lazygraphrag-setting-a-new-standard-for-quality-and-cost/>)
- `[sourced]` Why a third generation: "LazyGraphRAG reduced preparation costs by moving language-model work
  to query time. The resulting delay before answer generation, however, remained a constraint for
  interactive applications." (Story)
- `[inference]` The three generations move the LLM work as follows: GraphRAG uses an LLM at index and query
  time; LazyGraphRAG at query time only; GraphRAG Zero, in its real-time configuration, only for the final
  answer. Each sentence of this summary is sourced above; the table form is mine.
- `[inference]` The graph of GraphRAG Zero is built from embeddings, not from noun phrases or LLM-extracted
  entities. This follows from "embedding-derived graph" and "powered entirely by the geometry of text
  embeddings"; no source states the contrast with the noun-phrase graph in those words.
- `[sourced]` A sibling technology exists: "WikiKB is fast and efficient, leveraging Self-Organizing Memory
  for Agents (SOMA) from the GraphRAG Zero project at Microsoft Research. SOMA uses a small, static, local
  embedding model running on the CPU for efficient indexing and retrieval. No LLM provider is required to
  add documents to the knowledge base or search it." (<https://githubnext.com/posts/wikikb/>, 2026-08-23).
  SOMA is a different retrieval engine from GraphRAG Zero (see 3.1), from the same project.

---

## 2. BenchmarkQED retrieval metrics

Repository: <https://github.com/microsoft/benchmark-qed>, read at commit `9f1a1cd` (2026-11-05). Code licence:
MIT (`LICENSE`). The Story says the measures are "implemented in BenchmarkQED" and links
<https://microsoft.github.io/benchmark-qed/notebooks/retrieval_metrics/>.

### 2.1 Definitions as Microsoft states them (Story, Table 1, read from the image)

| Measure | Definition (exact) | Quality it stands for (exact) |
|---|---|---|
| Chunk precision | "Fraction of retrieved text chunks judged relevant to the query" | "Relevance of the selected evidence" |
| Cluster recall | "Fraction of reference topical clusters judged relevant to the query that are represented in the retrieved evidence" | "Coverage across relevant topics" |
| Topical fidelity | "Similarity between the distribution of retrieved relevant evidence across topical clusters and the reference distribution" | "Representation of topics in their relevant proportions" |

- `[sourced]` "Precision uses LLM-judged chunks as its unit; our recall measure uses relevant topical
  clusters, measuring breadth rather than conventional document-level recall." (Story)
- `[sourced]` Table footnote: "Reference clusters and relevance assessments are constructed for each
  evaluation corpus and query set. These measures complement assertion-based evaluation of generated
  answers."

### 2.2 Definitions in the code

Base path: `benchmark_qed/autoe/retrieval_metrics/`
(<https://github.com/microsoft/benchmark-qed/tree/main/benchmark_qed/autoe/retrieval_metrics>).

- **Relevance judgment** `[sourced]` `relevance_assessment/bing_rater.py`: an LLM rates each (query, chunk)
  pair on a 0 to 3 scale with "the DNA prompt from the UMBRELA paper" (0 = nothing to do with the query,
  3 = dedicated to the query and contains the exact answer). A second rater exists
  (`rationale_rater.py`). A chunk is relevant when its score is at least `relevance_threshold`, default 2.
- **Chunk precision** `[sourced]` `scoring/precision.py`, `calculate_binary_precision(batch_result,
  relevance_threshold=2)`: per query, number of retrieved chunks judged relevant divided by the number of
  retrieved chunks; reported as macro average (mean over queries) and micro average. A graded variant is
  also there: `P_graded = (1/N_retrieved) * Σ(rel(i) - R_min)/(R_max - R_min)`, with 0 and 3 as bounds.
- **Reference clusters** `[sourced]` `reference_gen/cluster_relevance.py` (`ClusterRelevanceRater`): the
  whole corpus is clustered once with k-means (`KmeansClustering(random_seed=42)` by default). For each
  query and each cluster, the rater takes the chunks of the cluster most similar to the query
  (`semantic_neighbors`) plus the chunks nearest the centroid (`centroid_neighbors`), and the LLM rates
  them. `reference_gen/reference_context.py`: a cluster is relevant to a query if at least one rated chunk
  reaches the threshold; the number of such chunks is kept as the cluster's weight.
  K-means is in `benchmark_qed/autod/sampler/clustering/kmeans.py` (scikit-learn `KMeans`, `MiniBatchKMeans`
  above 20,000 samples; k tuned by silhouette score when not given).
- **Cluster recall** `[sourced]` `scoring/recall.py`: "Recall = number of retrieved relevant clusters / total
  number of relevant clusters". A cluster counts as retrieved when it contains at least one retrieved chunk
  that is itself judged relevant. The code also reports a "cluster classification error" (retrieved clusters
  that are not in the reference set).
- **Topical fidelity** `[sourced]` `scoring/fidelity.py`: "Fidelity = 1 - distance_metric". The reference
  distribution is the count of relevant chunks per reference cluster; the query distribution is the count
  of retrieved relevant chunks per cluster; both are normalised. Two distances: `FidelityMetric.JENSEN_SHANNON
  = "js"` (default, `jensenshannon(prob1, prob2, base=2)` from SciPy) and `TOTAL_VARIATION = "tvd"`
  ("TVD = 0.5 * Σ|p1_i - p2_i|").
  `[inference]` SciPy's `jensenshannon` returns the Jensen-Shannon *distance* (square root of the
  divergence), while the notebook text says "Jensen-Shannon divergence (default)". A reimplementation must
  follow the code, not the wording.
- **Defaults in the public example** `[sourced]` `docs/notebooks/retrieval_metrics.ipynb`: `NUM_CLUSTERS =
  40`, `SEMANTIC_REPRESENTATIVES = 50`, `CENTROID_REPRESENTATIVES = 10`, `RELEVANCE_THRESHOLD = 2`; "The
  precomputed references were generated with gpt-5.2 using temperature=0.0 and seed=42".
  `[inference]` Nothing says the GraphRAG Zero study used these values.
- **Commands** `[sourced]` `docs/cli/retrieval_scores.md`: `benchmark_qed autoe generate-retrieval-reference
  <config>` and `benchmark_qed autoe retrieval-scores <config>`; input is a JSON of `question_id` and
  `retrieved_chunks[{chunk_id, text, score}]`; options include `fidelity_metric: "js"|"tvd"`,
  `assessor_type: bing|rationale`, `run_significance_test`, `significance_correction: "holm"`.

### 2.3 Assertion scores (the 53.4 % and 57.4 % numbers)

- `[sourced]` Assertions are generated with the questions: "AutoQ's data-driven query synthesis enabled
  systematic generation of source-grounded assertions alongside questions" (Story).
- `[sourced]` Scoring is LLM-as-a-judge: `docs/cli/autoe.md` describes "evaluating generated answers against
  predefined assertions using the LLM-as-a-Judge approach" (`pass_threshold` default 0.5).
- `[sourced]` `benchmark_qed/autoe/assertion/aggregation.py` computes two aggregates for standard
  assertions: `overall_accuracy` (passed assertions / all assertions) and `avg_question_pass_rate` (pass
  rate per question, then mean over questions). For hierarchical (global) assertions it computes
  `global_pass_rate` and `avg_global_pass_rate`, plus `supporting_pass_rate`.
- `[inference]` The Story does not say which of these aggregates is called "global answer assertion
  coverage". The term "assertion coverage" does not map to one named field that I could find.
- `[sourced]` A separate, newer measure is described as ongoing research, not as the measure of the study:
  "An LLM judges each chunk's support for an assertion as full (1), partial (0.5), or absent (0). We take
  the best support across retrieved chunks, then average across assertions within each query and across
  queries." (Story; CLI `autoe chunk-assertion-scores`,
  <https://microsoft.github.io/benchmark-qed/cli/autoe/#autoe-chunk-assertion-scores>)

### 2.4 Is it public and can it run without an LLM?

- `[sourced]` Public: yes. Code under MIT. The retrieval metrics entered the repository on 2026-04-15
  (commit `2d13608a`, "feat: Add retrieval metrics, hierarchical assertion scoring, and data-linked
  questions (#52)"); CHANGELOG 0.4.0: "Add retrieval metrics evaluation pipeline with CLI, caching, TVD
  metric, and significance testing".
- `[sourced]` The datasets have a different licence: `datasets/LICENSE` is "MICROSOFT RESEARCH LICENSE TERMS",
  use "solely for non-commercial, non-revenue generating, research purposes".
- `[sourced]` Without an LLM: **no, not end to end.** The arithmetic (precision, recall, fidelity) is plain
  Python, but it needs two sets of LLM judgments: the reference (relevant chunks per cluster per query) and
  the relevance of every retrieved chunk. Assertion scoring also needs an LLM judge.
- `[inference]` A partial LLM-free run is possible only when all needed judgments already exist in a cache.
  The repository ships a precomputed reference (`docs/notebooks/example_answers/retrieval_reference.7z`),
  but a new retriever returns chunks that may not be in it, so new judgments are needed. I did not run it.
- `[sourced]` The repository holds no GraphRAG Zero result: a search for "graphrag zero", "graphrag_zero",
  "graphrag-zero" and "grzero" returns nothing. The example answers are for `vector_rag_short_context` and
  `vector_rag_long_context` only, with question sets `data_local`, `data_linked` and `data_global`.
  `[inference]` The shipped example sets are smaller than the 100 + 100 questions of the study, so the study
  cannot be reproduced from the public files.

---

## 3. Behaviour visible from public artifacts

Everything in this section is a **hint**. It shows what shipped products do. It does not show what Microsoft
Research evaluated, and Microsoft has not said the two are the same.

### 3.1 Repo Mind Light public image (GitHub Next)

Artifact: `ghcr.io/githubnext/repo-mind-light`, tag `v0.10.1` (= `latest`), created 2026-05-19, linux/amd64
digest `sha256:c842a9ae79df1c0ee34d62e4560933b5235fd2da2d7cb5beec4e40f3574eaa3b`.
Package page: <https://github.com/orgs/githubnext/packages/container/package/repo-mind-light>.

**What I looked at and what I did not.** I read the registry metadata, the licence layer and the layer that
holds the plain-text Python wrapper files. The GraphRAG Zero core is a **compiled** module
(`grz/indexer.cpython-312-x86_64-linux-gnu.so`); I did not disassemble or decompile it. I did not download
the `soma` binary. Nothing from the image was executed.

**Licence tension (decide before relying on this).** The image is labelled
`org.opencontainers.image.licenses=MIT` and contains `/opt/repo-mind-light/LICENSE` ("MIT License / Copyright
(c) 2026 GitHub"). The project page says "The current GraphRAG Zero implementation is proprietary" and that
the image is public "without exposing that source". The names and default values below are therefore facts
about a public interface; they are not a licence to copy the method or the code.

- `[hint]` Version and date: v0.10.1 was built six months before the announcement. Its defaults may differ
  from the evaluated configuration and from Foundry IQ.
- `[hint]` Configuration of the GraphRAG Zero backend (`repo_mind_light/config.py`, class
  `GraphRagZeroConfig`): `top_k_initial = 1000`, `max_chunks = 200`, `relative_dropoff_threshold = 0.1`,
  `knn_neighbors = 5`, `knn_query_batch_size = 8192`, `max_cluster_size = 10`.
- `[hint]` The compiled module exports four names: `KnowledgeGraph`, `build_knowledge_graph`,
  `build_ranked_candidates`, `sample_chunks`.
- `[hint]` Build step (`grz/retrieval.py`): `build_knowledge_graph(index, knn_neighbors, knn_query_batch_size,
  max_cluster_size)` returns an object with a `faiss_index` and a `cluster_lookup.clusters`. The comment says:
  "Knowledge graphs are built lazily on the first query and then cached for all subsequent calls."
- `[hint]` Query step (same file), three calls in order: (1) nearest-neighbour search of the query embedding
  with `k = min(top_k_initial, ntotal)`; (2) `build_ranked_candidates(initial, graph.cluster_lookup)`, logged
  as "%d initial chunks -> %d clusters"; (3) `sample_chunks(candidates, max_chunks, relative_dropoff_threshold)`.
  No LLM is called in these three steps. A query embedding is required ("GraphRAG Zero retrieval requires a
  query embedding").
- `[hint]` Vector index (`util/faiss.py`): "Nearest-neighbor index backed by FAISS IndexFlatIP. Vectors are
  L2-normalised before insertion/query, so inner-product scores are equivalent to cosine similarity."
- `[hint]` Chunking (`util/chunk.py`): 2,800 characters per chunk, 320 characters overlap.
- `[hint]` Embedding model (`util/connector.py`): `text-embedding-3-small` through the Copilot API; chat model
  default `claude-sonnet-4.6`.
- `[hint]` Stored index (`util/store.py`): one `.rmx` file (compressed), holding chunks with their embeddings.
  `[inference]` The graph is not stored; it is rebuilt in memory from the embeddings at first query.
- `[hint]` MCP server (`mcp/server.py`): two tools, `search(query)` ("Retrieve the most relevant repository
  chunks for a question. Uses query rewriting plus the configured retrieval sources, but does not generate a
  final answer.") and `query(query)` (same retrieval, then an AI-generated answer). Served at `/mcp`,
  port 8000.
- `[hint]` Repo Mind Light adds an LLM step before retrieval: a query rewrite (`query/service.py`,
  `prompts/query_rewrite.prompt`). So the product's `search` tool is not LLM-free, although the GraphRAG Zero
  call inside it is.
- `[hint]` Backends (`docker/help_resources/docker-snippets.md`): "`graph_rag_zero` — embedding-based
  retrieval over the local index. Always available in the public image. Enabled by default."; "`soma` —
  embedding-free, graph-structural retrieval that shells out to the `soma` CLI. Disabled by default.";
  "`graph_rag_zero` and `soma` are mutually exclusive".
- `[inference]` From the parameter names only: a k-nearest-neighbour graph over chunk embeddings (k = 5),
  grouped into small clusters (at most 10 chunks), then a selection across clusters that stops on a relative
  score drop. The parameter names support this reading, but the actual rules are inside the compiled module.
  Unknown from this artifact: whether edges are mutual or weighted, how clusters are formed, how clusters
  are ranked, and what exactly the drop-off compares.
- `[sourced]` Index size, from the project page: "Even for repositories with thousands of issues and pull
  requests, the Repo Mind Light index is only around 100 MB".

### 3.2 Foundry IQ topic graphs (Azure AI Search)

**Naming caveat.** No Foundry IQ page uses the name "GraphRAG Zero". The two announcement posts and the four
Learn pages below contain zero occurrences of "GraphRAG". The link between them is: (a) the Story says
"GraphRAG Zero is now available as an option within Foundry IQ (Azure AI Search)"; (b) Microsoft's Foundry IQ
skills plugin labels the topic-graph workflow "GraphRAG": "| GraphRAG | `topic-graph-skills` | A hierarchy of
topics built from chunk vectors in a Search index, written to a separate topic index. Preview |"
(<https://github.com/microsoft/azure-skills/blob/main/.github/plugins/foundry-iq-skills/skills/foundry-iq/workflows/graph/graph-guide/references/decision-guide.md>).
`[inference]` So "GraphRAG Zero in Foundry IQ = the topic graph feature" is well supported but never stated
in one sentence by Microsoft.

- `[sourced]` What it is: "Topic graphs broaden evidence across themes, while entity graphs follow
  connections between specific entities." and "Topic-aware retrieval samples evidence across themes using
  representative topic vectors." "No ontology required."
  (<https://learn.microsoft.com/en-us/azure/search/knowledge-graph-features-overview>)
- `[sourced]` How the hierarchy is built: "Graph algorithms use similarity between passage embeddings to
  build a topic hierarchy."
  (<https://learn.microsoft.com/en-us/azure/foundry/responsible-ai/search/transparency-note>, updated
  2026-11-24). The algorithm is not named.
- `[sourced]` Retrieval procedure, published in full
  (<https://learn.microsoft.com/en-us/azure/search/vector-search-how-to-topic-graph>, dated 2026-12-01):
  "A topic index stores one document per topic. Each document has a topic identifier and a centroid vector
  that represents the topic's content." Then Foundry IQ: "Retrieves an oversampled pool of candidate
  documents from the content index. The pool has at least the minimum diversity pool size, or twice k if
  that number is larger." "Finds the topics in the topic index whose centroids are most similar to the query
  vector, and assigns each candidate to its closest topic." "Selects results across topics. In each round,
  the topic with the most relevant remaining candidate contributes that candidate. Each other topic
  contributes its best remaining candidate if that candidate's relevance is within the diversity factor of
  the leading topic's next candidate." "The diversity factor is a relative drop-off from 0 to 1. A higher
  factor admits less relevant candidates from more topics."
- `[sourced]` Settings: kinds `balanced` ("Interleaves topic-sampled results with the most similar results.
  Uses a fixed diversity factor of 0.2."), `diverse`, `none`; `diversityFactor` 0 to 1, default 0.2 ("A
  factor of 0 returns results in similarity order."); `minDiversityPoolSize` 250 to 10000, default 1000.
- `[sourced]` The query is not classified automatically: "During preview, a knowledge base doesn't
  automatically identify a query as diverse. For a diverse query, set topicGraph.kind to diverse in the
  retrieval request."
  (<https://learn.microsoft.com/en-us/azure/search/agentic-knowledge-source-how-to-topic-graph>)
- `[sourced]` The topic index is built on the customer's machine by a binary tool: "`topic-graph-build`
  downloads and verifies the native **topicGraphBuildTool** binary on first use ... It comes from the public
  GitHub repository `Azure/foundry-iq-tool-releases`; the Python wheels have no clustering fallback and
  bundle no executable." (plugin file `topic-graph-build/references/native-runtime.md`). The release
  repository is binary-only, with no licence file (<https://github.com/Azure/foundry-iq-tool-releases>,
  release v1.0.10 of 2026-11-12). I did not download the binary.
- `[hint]` Build parameters visible in the MIT-licensed plugin wheel (`topicgraph_skills-0.1.0`, file
  `topicgraph_build/profiles/build-config.json`): `"max_leaf_size": 100`, `"sampling_percentage": 4`,
  `"minimum_sample_count": 30000`, `"probe_seed": 1234`. Graph contract: types `TopicGraph` and `Topic`,
  predicates `HasRootTopic` and `HasSubTopic`.
  `[inference]` The names suggest a recursive split of the vector set down to leaves of at most 100 chunks,
  working from a sample of the vectors; the algorithm itself is in the binary.
- `[sourced]` Topic labels use a language model, optionally: "An optional language model uses representative
  passages to generate labels and, depending on configuration, descriptions." (transparency note).
  `[hint]` The plugin plans about ten labelling calls per leaf topic (`MODEL_CALLS_PER_LEAF = 10`).
  `[inference]` So the Foundry IQ topic build is "no LLM" only when labelling is turned off; this does not
  contradict the Story, which speaks of GraphRAG Zero, not of the Foundry IQ packaging.
- `[sourced]` Foundry IQ's own evaluation (different datasets, different metric, not the BenchmarkQED study):
  "On thematic questions, topic graph search improved evidence recall by up to 13.2 percentage points over
  classic vector search."; overall, query-weighted, 71.2 % (classic) against 79.1 % (topic graph); "topic
  graph search retrieves 19.8%–43.1% more distinct source documents within the same evidence budget";
  "Because the topic groups are precomputed, it avoids MMR's passage-to-passage comparisons." Setup: "The
  topic graph search pipeline used the search API with balanced topic retrieval to enable topic-guided
  retrieval with reranking enabled. Selected passages were packed into a 10,000-token evidence budget".
  (<https://techcommunity.microsoft.com/blog/azure-ai-foundry-blog/knowledge-graphs-in-foundry-iq-improve-evidence-recall-with-fewer-tokens/4573663>,
  2026-11-18, "By: the Foundry IQ knowledge graph team")
- `[inference]` Similarity between the two products: both take an oversampled candidate pool (default 1000 in
  both), group candidates by a precomputed cluster or topic, and select across groups with a relative
  drop-off (0.1 in Repo Mind Light, 0.2 in Foundry IQ). The published Foundry IQ procedure is the closest
  public text to a GraphRAG Zero selection rule. The differences are also visible: Foundry IQ uses a topic
  hierarchy with centroid vectors and leaves of up to 100; Repo Mind Light uses a neighbour graph with
  clusters of up to 10 and no centroid index that I could see.

### 3.3 SOMA and WikiKB (sibling, not GraphRAG Zero)

- `[sourced]` `githubnext/wikikb` ships "SOMA 0.3.0, the Self-Organizing Memory for Agents CLI, as binary-only
  platform archives." and states: "Microsoft has authorized the WikiKB maintainer to redistribute these
  unchanged compiled SOMA binaries with WikiKB. The executable remains a separately licensed component:
  WikiKB's MIT license does not grant source, modification, or relicensing rights for SOMA. Runtime source
  is not included." (<https://github.com/githubnext/wikikb/blob/main/vendor/soma/README.md>)
- `[hint]` Its manifest names the model `minishlab/potion-retrieval-32M` (a static embedding model).
- `[inference]` Two descriptions of SOMA disagree: Repo Mind Light's help file calls it "embedding-free,
  graph-structural", the WikiKB post says it "uses a small, static, local embedding model". They may refer to
  different versions (May against August 2026). Unresolved.

### 3.4 Microsoft Discovery (user reports, not Microsoft statements)

- `[hint]` Two forum posts by users show GraphRAG Zero inside the Microsoft Discovery app before the
  announcement, under the short name "GRZ": "Bookshelf provider: GraphRAG Zero", "GraphRAG Zero package:
  0.9.0-ci.20261006.4211.1.abbf9992", "Reindexing completed successfully with 111 chunks and a graph index",
  "the active router binds grz-embed to a local ONNX embedding deployment".
  (<https://techcommunity.microsoft.com/t5/microsoft-discovery-discussions/bug-0-15-19-windows-cp932-graphrag-zero-ask-returns-an-empty/m-p/4565484#M6>,
  2026-10-17; and
  <https://techcommunity.microsoft.com/t5/microsoft-discovery-discussions/bookshelf-search-blocked-by-smart-app-control-unsigned-grz/m-p/4556563#M2>,
  2026-09-15)
- `[hint]` The same post says the worker source was not found in the public `microsoft/discovery` tree. I did
  not check that repository myself.

---

## 4. Unknowns

"No public source" means: not in the Story, the GitHub Next pages, the Foundry IQ posts, the Learn pages, the
`microsoft/graphrag` and `microsoft/benchmark-qed` repositories, or arXiv, as of 2026-12-14.

| # | Unknown | Does any source hint at it? |
|---|---|---|
| 1 | What a node is | Hint: chunks in Repo Mind Light; "passages" grouped into topics in Foundry IQ. Not stated for the method. |
| 2 | How edges are built (neighbour count, threshold, mutual or not, weighted or not) | Hint: `knn_neighbors = 5`, cosine similarity (Repo Mind Light). Learn says only "similarity between passage embeddings". |
| 3 | Community or clustering algorithm | No name anywhere. Hints: `max_cluster_size = 10` (Repo Mind Light); `max_leaf_size = 100`, sampling and a seed (Foundry IQ builder). |
| 4 | Whether there is a hierarchy and how deep | Foundry IQ has one (topics and subtopics). Repo Mind Light shows only flat clusters in the wrapper code. Unknown for the evaluated system. |
| 5 | Query-time ranking and selection rule | Foundry IQ's round-by-round rule is published for that product (section 3.2). Repo Mind Light shows only function names and `relative_dropoff_threshold`. Not stated for the method. |
| 6 | How the 50-chunk budget was filled in the study | No hint. |
| 7 | What "representative" means operationally | Only through the metrics (cluster recall, topical fidelity). The selection mechanism that produces it is not described. |
| 8 | The "optional reasoning extensions" | Named in the Story, not described. |
| 9 | The cluster-summarization mode | Its existence is implied by GitHub Next ("a mode without cluster summarization"). Not described. Whether summaries need an LLM is not stated. |
| 10 | Embedding model, answer generator and judge of the study | No hint for the study. (Repo Mind Light uses `text-embedding-3-small`; the BenchmarkQED example reference used gpt-5.2. Neither is tied to the study.) |
| 11 | Values of cluster recall, topical fidelity, chunk precision | Direction only ("higher", "higher", vector RAG "retained higher"). |
| 12 | Results on the 100 multi-hop questions | Not reported. The 53.4 % and 57.4 % are for global questions only. |
| 13 | Which aggregate "assertion coverage" is, number of assertions, significance | Not stated. BenchmarkQED has several candidates (section 2.3). |
| 14 | Number of reference clusters, fidelity distance (JS or TVD), relevance threshold used in the study | Not stated. Public example: 40 clusters, JS, threshold 2. |
| 15 | Chunk size and corpus size in the study | Not stated. BenchmarkQED datasets: 70 podcast episodes, 1,397 news articles (identification is itself an inference). |
| 16 | Hardware and conditions of the 0.93 s measurement | Not stated. |
| 17 | Index build time and memory | No figure. Repo Mind Light rebuilds the graph at first query, which suggests a fast build for thousands of chunks (inference). |
| 18 | How incremental updates work | Story: "updated continuously". Repo Mind Light: "incremental indexing" of issues, with the graph rebuilt in memory. Method not described. |
| 19 | Comparison with GraphRAG or LazyGraphRAG on the same questions | Not reported. |
| 20 | Whether the Foundry IQ topic graph, the Repo Mind Light backend and the evaluated system are the same algorithm | Not stated. Artifacts show different parameters (section 3.2, last bullet). |
| 21 | Authors and team | The Story has no byline. The BenchmarkQED retrieval metrics were committed by Ha Trinh. No author list for GraphRAG Zero found. |
| 22 | Plans for a paper, open-source release, or inclusion in the `graphrag` library | No statement found. No issue or release note in `microsoft/graphrag` mentions it. |
| 23 | Patents | Not searched. |

---

## 5. Secondary commentary

No third-party source I read gives mechanism details that go beyond the primary sources. None claims access
to the implementation.

- **Donghun Ryou, 2026-11-19**,
  <https://doinghun.com/en/microsoft-graphrag-zero-connected-document-retrieval/>. Faithful paraphrase of the
  Story and the Repo Mind Light page. Adds the computed "4.0 percentage points" (correct arithmetic, not a
  Microsoft figure). Its cautions ("An embedding model is still needed"; assertion coverage "is not overall
  question-answering accuracy") are the author's own and agree with the primary text. Nothing found that
  contradicts a primary source.
- **Koki Takeishi (Zenn, Headwaters), 2026-11-26**, <https://zenn.dev/headwaters/articles/af33c5e50285ff>
  (Japanese). Summary of the Story with comparison tables against GraphRAG, LazyGraphRAG and graph
  databases. Beyond the primary sources: a concept diagram of the embedding graph, which the author marks as
  not an exact reproduction of the internal structure; a statement that GraphRAG Zero does not replace an
  explicit knowledge graph or a graph database (author's opinion); a proposed agent architecture, marked by
  the author as a design idea and not the standard architecture. It writes the gain as "4.0%"; the correct
  reading is 4.0 percentage points. I read the sections on mechanism and evaluation, not the whole article.
- **Geert Baeke, 2026-11-20**, <https://baeke.info/2026/11/20/how-knowledge-graphs-work-in-foundry-iq>. About
  Foundry IQ entity graphs. On topic graphs only: "The preview also has topic graphs, which cluster passages
  into themes and need no ontology. I leave those out here." Own test figures (not about GraphRAG Zero).
- **Microsoft Research on X, 2026-11-17**, <https://x.com/MSFTResearch/status/2122779387888103867>
  (Microsoft's own channel, but marketing text, truncated by the embed API): "GraphRAG Zero solves a
  fundamental challenge that has limited AI agents' ability to reach their full potential. It's a technology
  for holistic discovery that reflects years of Microsoft research, transforming graph-based retrieval from
  an experimental technique into a deployable…". No technical content.
- **Steve Hedden, issue of 2026-11-18**, <https://github.com/SteveHedden/open-knowledge-graphs/issues/293>. A
  catalogue-review ticket. Useful only as an independent reading of the licence situation: "Do not transfer
  the Microsoft GraphRAG repository's license to GraphRAG Zero or Repo Mind Light."
- **Found by search, not read**: a Medium article (blocked, see section 6); pages on letsdatascience, agihunt,
  windowsforum, graphlit, uptodatewebdesign (Dutch); Baeke's "notes of the week" of 2026-11-23;
  <https://github.com/Rahilyw/foundry-iq-agentic-retrieval>. Their claims are unverified here. Any mechanism
  detail quoted from them later should be traced to a primary source first.
- **Search for discussion**: a web search restricted to Hacker News, Reddit and X found no thread on
  "GraphRAG Zero".

---

## 6. Sources that failed and what was tried

| Source | Problem | What was tried | Result |
|---|---|---|---|
| techcommunity.microsoft.com blog pages (both Foundry IQ posts, and `aka.ms/FoundryIQ-KG-evals`) | HTTP 403, JavaScript challenge | Browser-like headers; Wayback Machine (no snapshot, then 429); archive.ph (empty page); a reader proxy (401); Google cache | Solved another way: the site's RSS search feed returns the full post bodies. Text obtained; images and charts of the posts were not seen. |
| Medium, "GraphRAG Zero: Microsoft's new approach to RAG…" | HTTP 403 | Wayback Machine (no snapshot); a Medium mirror (page without article text) | Not read. |
| YouTube video `40EmWY5nBYo`, "The evolution of GraphRAG" (Microsoft Research, 2026-11-17, 109 s) | Caption track URL returned an empty body | Direct request of the caption URL listed in the page | Transcript not obtained. Only the description was read; it has no technical detail. Only auto-generated captions exist. |
| YouTube video `jCjyaQL-7mA`, "GraphRAG (v4) demo" | Not needed | — | Uploaded 2024-04-24; it is the original GraphRAG demo, not about GraphRAG Zero. |
| Semantic Scholar API | HTTP 429 | One attempt | Not searched. |
| arXiv API, author query (Edge and Larson) | 0 results, query form probably wrong | Not retried | Authors' recent papers not checked. The phrase query "GraphRAG Zero" worked and returned 0 results. |
| `githubnext/repo-mind-light` source repository | Private | — | Only the public image was available. |
| GitHub Discussions of `microsoft/graphrag` | Needs authenticated or HTML access | Issues and releases were searched instead (no mention) | Discussions not searched. |
| MSR GraphRAG project page <https://www.microsoft.com/en-us/research/project/graphrag/> | Loaded fine | — | Last modified 2026-11-11; contains no occurrence of "Zero". |
| Not attempted | — | — | Patent search; Ignite session recordings (BRK307 "Foundry IQ: Knowledge graphs for better enterprise context"); the `microsoft/discovery` repository; the compiled `grz` module, the `soma` binary and the `topicgraph` binary (deliberately not inspected). |

---

## 7. Source list

All accessed 2026-12-14.

**Primary, Microsoft Research**

- S1. "The evolution of GraphRAG: Advancing systems and evaluation together", published 2026-11-17, modified
  2026-11-18.
  <https://www.microsoft.com/en-us/research/story/the-evolution-of-graphrag-advancing-systems-and-evaluation-together/>
- S2. "LazyGraphRAG: Setting a new standard for quality and cost", 2024-11-25.
  <https://www.microsoft.com/en-us/research/blog/lazygraphrag-setting-a-new-standard-for-quality-and-cost/>
- S3. Project GraphRAG page, modified 2026-11-11. <https://www.microsoft.com/en-us/research/project/graphrag/>
- S4. BenchmarkQED repository, commit `9f1a1cd` (2026-11-05). <https://github.com/microsoft/benchmark-qed>
  - Notebook: <https://microsoft.github.io/benchmark-qed/notebooks/retrieval_metrics/>
  - CLI: <https://microsoft.github.io/benchmark-qed/cli/autoe/#autoe-chunk-assertion-scores>
  - Files read: `benchmark_qed/autoe/retrieval_metrics/scoring/{precision,recall,fidelity}.py`,
    `.../reference_gen/{cluster_relevance,reference_context}.py`, `.../relevance_assessment/bing_rater.py`,
    `benchmark_qed/autod/sampler/clustering/kmeans.py`, `benchmark_qed/autoe/assertion/aggregation.py`,
    `docs/cli/retrieval_scores.md`, `docs/cli/autoe.md`, `docs/notebooks/retrieval_metrics.ipynb`,
    `README.md`, `CHANGELOG.md`, `LICENSE`, `datasets/LICENSE`.
- S5. GraphRAG repository, commit `51363e0` (2026-12-09). <https://github.com/microsoft/graphrag>; file
  `docs/index/methods.md`.
- S6. Microsoft Research on X, 2026-11-17. <https://x.com/MSFTResearch/status/2122779387888103867>
- S7. YouTube, Microsoft Research, "The evolution of GraphRAG", 2026-11-17.
  <https://www.youtube.com/watch?v=40EmWY5nBYo> (description only)

**Primary, GitHub Next**

- S8. Repo Mind Light project page, dated 2026-04-24. <https://githubnext.com/projects/repo-mind-light/>
- S9. Container package `ghcr.io/githubnext/repo-mind-light`, tag v0.10.1, created 2026-05-19.
  <https://github.com/orgs/githubnext/packages/container/package/repo-mind-light>
- S10. "WikiKB" post, 2026-08-23. <https://githubnext.com/posts/wikikb/>
- S11. WikiKB repository, `vendor/soma/README.md`. <https://github.com/githubnext/wikikb>

**Primary, Foundry IQ and Azure AI Search**

- S12. "Foundry IQ: Introducing knowledge graphs, engineered for agents", Pablo Castro, 2026-11-17.
  <https://techcommunity.microsoft.com/blog/azure-ai-foundry-blog/foundry-iq-introducing-knowledge-graphs-engineered-for-agents/4572683>
- S13. "Knowledge graphs in Foundry IQ improve evidence recall with fewer tokens", Foundry IQ knowledge graph
  team, 2026-11-18.
  <https://techcommunity.microsoft.com/blog/azure-ai-foundry-blog/knowledge-graphs-in-foundry-iq-improve-evidence-recall-with-fewer-tokens/4573663>
- S14. Learn, knowledge graph overview, updated 2026-12-02.
  <https://learn.microsoft.com/en-us/azure/search/knowledge-graph-features-overview>
- S15. Learn, "Diversify vector query results with a topic graph (preview)", 2026-12-01.
  <https://learn.microsoft.com/en-us/azure/search/vector-search-how-to-topic-graph>
- S16. Learn, topic graph knowledge source, 2026-11-07.
  <https://learn.microsoft.com/en-us/azure/search/agentic-knowledge-source-how-to-topic-graph>
- S17. Learn, transparency note, updated 2026-11-24.
  <https://learn.microsoft.com/en-us/azure/foundry/responsible-ai/search/transparency-note>
- S18. Foundry IQ skills plugin (MIT), repository commit `6ba8673` (2026-12-10).
  <https://github.com/microsoft/azure-skills/tree/main/.github/plugins/foundry-iq-skills>
- S19. Topic graph build tool releases (binary only), v1.0.10 of 2026-11-12.
  <https://github.com/Azure/foundry-iq-tool-releases>

**User reports**

- S20. Microsoft Discovery forum, 2026-10-17.
  <https://techcommunity.microsoft.com/t5/microsoft-discovery-discussions/bug-0-15-19-windows-cp932-graphrag-zero-ask-returns-an-empty/m-p/4565484#M6>
- S21. Microsoft Discovery forum, 2026-09-15.
  <https://techcommunity.microsoft.com/t5/microsoft-discovery-discussions/bookshelf-search-blocked-by-smart-app-control-unsigned-grz/m-p/4556563#M2>

**Secondary**

- S22. Donghun Ryou, 2026-11-19. <https://doinghun.com/en/microsoft-graphrag-zero-connected-document-retrieval/>
- S23. Koki Takeishi, Zenn, 2026-11-26. <https://zenn.dev/headwaters/articles/af33c5e50285ff>
- S24. Geert Baeke, 2026-11-20. <https://baeke.info/2026/11/20/how-knowledge-graphs-work-in-foundry-iq>
- S25. Steve Hedden, issue 293, 2026-11-18. <https://github.com/SteveHedden/open-knowledge-graphs/issues/293>
- S26. Medium article, not read (403).
  <https://medium.com/ai-all-in/graphrag-zero-microsofts-new-approach-to-rag-that-connects-the-dots-without-expensive-llm-9567fa024d0a>
