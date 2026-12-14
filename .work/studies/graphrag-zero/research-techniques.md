# LLM-free "relevant and representative" retrieval: open techniques and Rust building blocks

Research note, web sources accessed 2026-12-14. Scope: open literature and open-source building blocks for a
retrieval mode that, under a budget of N passages, covers the distinct sub-topics relevant to a broad query,
using chunk embeddings only (no LLM call at indexing or retrieval). Microsoft's unpublished "GraphRAG Zero" is
out of scope here (covered separately).

Target system assumed throughout: local, CPU-only, pure Rust; a few hundred papers, a few tens of thousands of
~200-word passages, 384-d L2-normalised vectors already stored; dense + BM25 + RRF + optional cross-encoder
already exist; 10x growth must stay cheap.

## How to read the tags

- `[sourced]` — I read the statement on the linked primary page during this session (abstract, paper HTML,
  official docs, crates.io API).
- `[sourced†]` — standard content of the linked primary source, written from prior knowledge of that source. The
  link or DOI was checked to resolve to the right paper, but the exact passage was **not re-read** this session.
  Treat formulas and constants under this tag as "verify before quoting".
- `[inference]` — my own reasoning or estimate, not a published result.
- "not verified" — I looked and could not confirm it.

Notation: n = number of passages (≈3·10⁴ now, 3·10⁵ at 10x), d = 384, k = neighbours per node, M = size of the
query-time candidate pool, N = passage budget.

---

## 1. Graphs over chunks built from embeddings

### 1.1 kNN, mutual-kNN and ε-graphs

- **kNN graph.** Connect each chunk to its k most similar chunks (cosine = dot product on normalised vectors).
  The directed kNN relation is asymmetric; it is symmetrised either by union ("i→j or j→i") or by intersection
  (mutual kNN: keep an edge only if each node is in the other's list). `[sourced†]`
  ([Ozaki et al. 2011](https://aclanthology.org/W11-0318/))
- **ε-graph** (similarity threshold). Connect all pairs with similarity ≥ ε. Degree then follows local density:
  dense topics become near-cliques and sparse topics fall apart, and a single global ε rarely suits both.
  `[inference]`
- **Cost.** Exact all-pairs kNN is n² dot products: 9·10⁸ at n = 3·10⁴ (≈3.5·10¹¹ multiply-adds, seconds to tens
  of seconds on a multi-core CPU with SIMD) and 9·10¹⁰ at n = 3·10⁵ (minutes to an hour). Adding m new chunks
  costs only m·n dot products, so incremental maintenance stays cheap even with brute force. `[inference]`
- **Approximate construction.** NN-Descent builds an approximate kNN graph without an index, by iteratively
  comparing neighbours of neighbours. `[sourced†]`
  ([Dong, Charikar, Li 2011](https://doi.org/10.1145/1963405.1963487)) HNSW indexes give the same lists by
  querying each point. `[inference]`
- **Prior use in RAG.** KET-RAG states that "some existing Graph-RAG systems construct KNN graphs based on text
  chunk relevance, but this coarse-grained approach fails to capture entity relationships within texts" and uses a
  kNN graph only as an intermediate structure (PageRank on it picks the "core" chunks). `[sourced]`
  ([KET-RAG](https://arxiv.org/abs/2502.09304))

### 1.2 Hubness and its remedies

- **The problem.** In high-dimensional data a few points ("hubs") appear in the kNN lists of very many others
  while many points ("anti-hubs") appear in none; this is a property of the dimensionality, not of a particular
  dataset. `[sourced†]` ([Radovanović, Nanopoulos, Ivanović 2010, JMLR](https://www.jmlr.org/papers/v11/radovanovic10a.html))
- **Shown on sentence embeddings.** Sentence-BERT spaces suffer from hubness; hubness reduction lowered hubness by
  about 75% and neighbourhood-classifier error by about 9% on one tested model. `[sourced]`
  ([Nielsen & Hansen 2023](https://arxiv.org/abs/2311.18364))
- **Remedy: mutual kNN.** Dropping non-reciprocal edges removes most hub edges, since a hub is in many lists but
  has only k slots of its own. It can leave nodes isolated; Ozaki et al. patch that by adding a spanning
  structure. `[sourced†]` ([Ozaki et al. 2011](https://aclanthology.org/W11-0318/))
- **Remedy: local scaling.** Rescale each pair distance by the two points' own neighbourhood radii,
  `exp(−d(i,j)² / (σ_i σ_j))` with σ_i = distance to the i-th point's k-th neighbour. `[sourced†]`
  ([Zelnik-Manor & Perona 2004](https://papers.nips.cc/paper/2004/hash/40173ea48d9567f1f393b20c855bb40b-Abstract.html))
- **Remedy: mutual proximity** (global scaling). Schnitzer et al. treat hubness as an asymmetry problem, link it to
  shared-neighbour methods and local scaling, and propose a probabilistic global variant. `[sourced]` (abstract via
  [Schnitzer et al. 2012, JMLR](https://www.jmlr.org/papers/v13/schnitzer12a.html))
- **Remedy: CSLS.** `CSLS(x,y) = 2·cos(x,y) − r(x) − r(y)`, where r(·) is the mean cosine to that point's k nearest
  neighbours. Introduced for bilingual lexicon induction. `[sourced†]`
  ([Conneau et al. 2018](https://arxiv.org/abs/1710.04087)) It needs only the kNN lists already computed, so it is
  nearly free as an edge re-weighting. `[inference]`
- **Which works best.** A broad empirical comparison found that scaling and density-gradient-flattening methods
  improve hubness and classification accuracy consistently across domains, while centring helps only in specific
  settings. `[sourced]` (abstract via [Feldbauer & Flexer 2019](https://doi.org/10.1007/s10115-018-1205-y))

### 1.3 Shared-nearest-neighbour (SNN) weighting

- **Idea.** Replace raw similarity by the overlap of two points' neighbour lists; two points are close if they
  share neighbours. `[sourced†]` ([Jarvis & Patrick 1973](https://doi.org/10.1109/T-C.1973.223640))
- **Standard recipe (single-cell analysis).** Build kNN, weight each edge by the Jaccard index of the two kNN sets,
  prune weak edges, then run Louvain or Leiden. `[sourced†]`
  ([PhenoGraph, Levine et al. 2015](https://doi.org/10.1016/j.cell.2015.05.047);
  [Seurat `FindNeighbors`](https://satijalab.org/seurat/reference/findneighbors))
- **Why it matters here.** SNN weights are rank-based, so they are insensitive to the compressed cosine range of
  small embedding models and they down-weight hub edges. `[inference]`

### 1.4 UMAP's fuzzy graph, and how BERTopic uses it

- **Fuzzy graph.** UMAP gives each point a local metric: ρ_i (distance to its nearest neighbour) and σ_i (chosen so
  the membership strengths of its k neighbours sum to log₂k), yielding directed weights
  `exp(−max(0, d_ij − ρ_i)/σ_i)`, symmetrised by the probabilistic union `A + Aᵀ − A∘Aᵀ`. `[sourced†]`
  ([McInnes, Healy, Melville 2018](https://arxiv.org/abs/1802.03426);
  [How UMAP works](https://umap-learn.readthedocs.io/en/latest/how_umap_works.html))
- **BERTopic.** Embeds documents, reduces them with UMAP, clusters the *reduced coordinates* with HDBSCAN, then
  builds topic descriptions with class-based TF-IDF. `[sourced]` ([Grootendorst 2022](https://arxiv.org/abs/2203.05794);
  [BERTopic algorithm page](https://maartengr.github.io/BERTopic/algorithm/algorithm.html))
  So BERTopic uses the fuzzy graph only as the input to UMAP's layout step, not as a graph to partition. `[inference]`
- **Graph-only alternative.** The fuzzy graph can be partitioned directly with Leiden, skipping the stochastic
  layout step entirely; this is the scanpy convention. `[sourced†]`
  ([scanpy `pp.neighbors`](https://scanpy.readthedocs.io/en/stable/api/generated/scanpy.pp.neighbors.html))
- **EVoC** (Tutte Institute) packages "kNN graph → low-dimensional node embedding → density clustering with
  multi-resolution layers" specifically for embedding vectors. `[sourced]`
  ([evoc repo](https://github.com/TutteInstitute/evoc); Rust port README on [crates.io](https://crates.io/crates/evoc))

### 1.5 Pros and cons for the target system

- **Pro:** needs nothing but the stored vectors; cheap at this scale; incremental for new chunks. `[inference]`
- **Con (important):** chunks of the same paper are each other's nearest neighbours (shared vocabulary, overlap),
  so an unconstrained kNN graph tends to recover *papers*, not *topics*. Mitigation: exclude or down-weight
  same-paper edges when building the topical graph, and keep same-paper adjacency as a separate edge type.
  `[inference]`
- **Recommended rule:** k ≈ 10–20, exclude same-paper neighbours, keep mutual edges (re-attach isolated nodes by
  their best edge), weight by SNN/Jaccard or CSLS. `[inference]`

---

## 2. Community detection and clustering

### 2.1 Louvain and Leiden

- **Louvain.** Greedy modularity optimisation: move nodes between communities while modularity improves, then
  aggregate communities into super-nodes and repeat. `[sourced]` ([Blondel et al. 2008](https://arxiv.org/abs/0803.0476))
- **Louvain's defect.** It "may yield arbitrarily badly connected communities"; up to 25% of communities were badly
  connected and up to 16% disconnected in the authors' experiments. `[sourced]`
  ([Traag, Waltman, van Eck 2019](https://arxiv.org/abs/1810.08473))
- **Leiden.** Three phases — local moving, refinement, aggregation — iterated to convergence; guarantees connected
  communities, and when iterated converges to a partition in which all subsets of all communities are locally
  optimally assigned. `[sourced]` ([Traag et al. 2019](https://arxiv.org/abs/1810.08473);
  [Sci. Rep. version](https://doi.org/10.1038/s41598-019-41695-z))
- **Quality functions.** Modularity has a resolution limit: it can fail to resolve communities below a size that
  depends on the whole graph. `[sourced†]` ([Fortunato & Barthélemy 2007](https://arxiv.org/abs/physics/0607100))
  The Constant Potts Model (CPM) is resolution-limit-free; its γ is a density threshold with a direct meaning
  (communities are denser than γ, sparser between each other). `[sourced†]`
  ([Traag, Van Dooren, Nesterov 2011](https://arxiv.org/abs/1104.3083))
- **Resolution parameter.** Both modularity (Reichardt–Bornholdt form) and CPM take a resolution γ; larger γ gives
  more, smaller communities. `[sourced†]` ([leidenalg reference](https://leidenalg.readthedocs.io/en/stable/reference.html))
- **Hierarchy as in Microsoft GraphRAG.** GraphRAG generates "a hierarchy of entity communities using the
  Hierarchical Leiden Algorithm", applying "a recursive community-clustering to our graph until we reach a
  community-size threshold". `[sourced]`
  ([GraphRAG dataflow](https://microsoft.github.io/graphrag/index/default_dataflow/)) The settings are
  `max_cluster_size`, `use_lcc` and a `seed` with a default "in order to guarantee clustering stability".
  `[sourced]` ([GraphRAG config](https://microsoft.github.io/graphrag/config/yaml/))
- **Two kinds of hierarchy.** (a) Leiden's own aggregation levels (bottom-up); (b) recursive re-clustering of
  oversized communities (top-down, GraphRAG style). Only (b) bounds community size. `[inference]`
- **Complexity.** Roughly linear in edges per pass. One Rust implementation reports 100k nodes / 840k edges in
  ≈110 ms single-threaded. `[sourced]` ([single-clustering README](https://crates.io/crates/single-clustering))
  A 3·10⁴-node, k = 15 graph is therefore a millisecond-scale job, and 3·10⁵ nodes well under a second. `[inference]`
- **Determinism.** Leiden is randomised (node order, refinement) but reproducible with a fixed seed in serial
  implementations. `[sourced]` (seeded results stated by [leiden-rs](https://crates.io/crates/leiden-rs),
  [rune-leiden](https://crates.io/crates/rune-leiden), [single-clustering](https://crates.io/crates/single-clustering))
  Parallel implementations with asynchronous moves give different labels per run. `[sourced]`
  ([clust-libreville-rs README](https://crates.io/crates/clust-libreville-rs), referring to
  [GVE-Leiden](https://arxiv.org/abs/2312.13936))
- **Stability.** A fixed seed gives reproducibility, not stability: adding a few nodes can still reshuffle
  communities. Report consensus over several seeds (ARI between runs) before trusting a partition. `[inference]`

### 2.2 Dynamic / incremental variants

- **Dynamic Leiden.** Naive-dynamic (ND: warm start from the previous partition), Delta-screening (DS) and Dynamic
  Frontier (DF: only re-process nodes touched by the batch update and their affected neighbours) were ported to
  Leiden; reported speed-ups over static Leiden are 1.37x / 1.47x / 1.98x in the first report and
  3.9x / 4.4x / 6.1x in the follow-up, on large graphs with a 64-core server. `[sourced]`
  ([Sahu 2024a](https://arxiv.org/abs/2405.11658); [Sahu 2024b](https://arxiv.org/abs/2410.15451))
- **Relevance here.** At 3·10⁴–3·10⁵ nodes a full re-run costs milliseconds, so dynamic Leiden buys nothing in time.
  What matters is *label stability* across updates, which a warm start (ND) gives for free. `[inference]`
- **Assigning new points to existing clusters.** HDBSCAN offers `approximate_predict`, which places new points in
  the existing condensed tree without re-clustering. `[sourced]`
  ([hdbscan prediction tutorial](https://hdbscan.readthedocs.io/en/latest/prediction_tutorial.html))
  For centroid methods, nearest-centroid assignment is the obvious equivalent; for graph communities, assigning a
  new chunk to the community holding the weighted majority of its k neighbours is one label-propagation step.
  `[inference]`

### 2.3 Label propagation and Chinese Whispers

- **Label propagation.** Every node starts with a unique label and repeatedly adopts the label most of its
  neighbours hold; near-linear time, no objective function, no parameters. `[sourced]`
  ([Raghavan, Albert, Kumara 2007](https://arxiv.org/abs/0709.2938)) Ties and update order are random, so results
  vary between runs. `[sourced†]` (same paper)
- **Chinese Whispers.** The same idea with edge weights, introduced for NLP graphs; linear in edges, randomised,
  no guarantee of convergence to a unique partition. `[sourced†]` ([Biemann 2006](https://aclanthology.org/W06-3812/))
- **For the target system:** trivial to write (≈50 lines) but non-deterministic and with no resolution control;
  useful only as a first experiment or as the incremental-assignment step above. `[inference]`

### 2.4 HDBSCAN

- **Idea.** Density-based hierarchy over mutual-reachability distances; extracts the most persistent clusters, needs
  no cluster count, labels low-density points as noise. `[sourced†]`
  ([Campello, Moulavi, Sander 2013](https://doi.org/10.1007/978-3-642-37456-2_14);
  [McInnes & Healy 2017](https://arxiv.org/abs/1705.07321))
- **Determinism.** Deterministic given the data and parameters (no random initialisation). `[sourced†]` (same sources)
- **Weakness for this use.** Noise points get no cluster, which is awkward when every passage must belong to a
  stratum; and in 384-d it is normally preceded by UMAP (as in BERTopic), which reintroduces randomness. `[inference]`

### 2.5 k-means, spherical k-means, agglomerative

- **Spherical k-means.** k-means with cosine similarity and re-normalised centroids ("concept vectors"); the natural
  form for L2-normalised text vectors. `[sourced†]` ([Dhillon & Modha 2001](https://doi.org/10.1023/A:1007612920971))
- **Cost.** O(n·K·d) per iteration: about 2·10⁹ multiply-adds per iteration at n = 3·10⁴, K = 170 — seconds in total.
  `[inference]`
- **Determinism.** Depends on initialisation; deterministic with a seeded k-means++ and fixed iteration order.
  `[inference]`
- **Incremental story.** Best of all options: assign new chunks to the nearest centroid, re-fit occasionally.
  `[inference]`
- **Agglomerative.** Deterministic and gives a full dendrogram, but needs the O(n²) condensed distance matrix
  (≈4.5·10⁸ entries at n = 3·10⁴), so it suits centroids or a query-time pool, not all chunks. `[inference]`
- **GMM** is what RAPTOR uses, on UMAP-reduced vectors with BIC model selection (section 4). `[sourced]`
  ([RAPTOR](https://arxiv.org/abs/2401.18059))

### 2.6 Pros and cons for the target system

| Method | Needs K? | Deterministic | Hierarchy | Incremental | Note |
|---|---|---|---|---|---|
| Leiden (CPM or modularity) on kNN/SNN graph | no (γ) | with seed, serial | yes | warm start / neighbour vote | best quality/cost; `[inference]` |
| Louvain | no (γ) | with seed | yes | warm start | may give disconnected communities `[sourced]` |
| Label propagation / Chinese Whispers | no | no | no | natural | no resolution control `[inference]` |
| HDBSCAN | no | yes | yes | `approximate_predict` | noise points; poor in 384-d without reduction `[inference]` |
| Spherical k-means | yes | with seed | by recursion | nearest centroid | simplest, fastest to maintain `[inference]` |
| Agglomerative | cut level | yes | yes | no | O(n²) memory `[inference]` |

---

## 3. Selection under a budget

All methods below work on a candidate pool of M passages (for example the top few hundred from RRF) and pick N.
None needs an LLM. `[inference]`

### 3.1 MMR

- **Rule.** Pick iteratively `argmax_d [ λ·sim(d, q) − (1−λ)·max_{s∈S} sim(d, s) ]`. `[sourced†]`
  ([Carbonell & Goldstein 1998](https://doi.org/10.1145/290941.291025))
- **Cost.** O(N·M) similarity evaluations with a cached running max. `[inference]`
- **Limits.** Penalises redundancy with what is already picked but has no notion of *covering* the rest of the pool;
  one λ to tune. `[inference]` The Dartboard authors and VRSD authors both name the hand-tuned parameter as MMR's
  main weakness. `[sourced]` ([Dartboard](https://arxiv.org/abs/2407.12101); [VRSD](https://arxiv.org/abs/2407.04573))

### 3.2 Cluster-stratified, round-robin and proportional selection (xQuAD, PM-2)

- **Stratified / round-robin.** Partition the pool (or the corpus) into clusters and take the best item of each
  cluster in turn. Simple, deterministic, guarantees breadth, but gives a marginal cluster the same share as a
  dominant one. `[inference]`
- **xQuAD** (explicit aspects). `score(d) = (1−λ)·P(d|q) + λ·Σ_i P(q_i|q)·P(d|q_i)·Π_{s∈S}(1 − P(s|q_i))`: a
  document is rewarded for aspects q_i that are important and not yet satisfied. Aspects were query reformulations
  in the original. `[sourced†]` ([Santos, Macdonald, Ounis 2010](https://doi.org/10.1145/1772690.1772780))
- **PM-2** (proportionality). Treat aspects as parties in an election: at each rank give the seat to the aspect with
  the largest Sainte-Laguë quotient `v_i / (2·s_i + 1)` (v_i = aspect weight, s_i = seats so far), then pick the
  document best for that aspect, partly crediting other aspects it covers. `[sourced†]`
  ([Dang & Croft 2012](https://doi.org/10.1145/2348283.2348296))
- **LLM-free aspects.** Both were defined with external aspects; with embedding clusters as aspects, set
  v_i = relevance mass of cluster i in the pool and P(d|aspect i) = membership or similarity to the centroid.
  `[inference]`
- **Result from the diversity track literature.** Zuccon et al. report significant improvements over the then
  state of the art on two TREC diversity collections with a facility-location formulation. `[sourced]` (abstract via
  [Zuccon et al. 2012](https://doi.org/10.1007/978-3-642-28997-2_26))

### 3.3 Submodular coverage: facility location and saturated coverage

- **Facility location.** `F(S) = Σ_{i∈V} w_i · max_{j∈S} sim(i, j)`: every pool item i is "served" by its most
  similar selected item. Selecting S maximises how well the whole pool is represented. Zuccon et al. frame top-k
  retrieval exactly this way: selected documents are facilities placed close to their customers, "a model that
  selects the best representatives of the relevant documents". `[sourced]` (abstract via
  [Zuccon et al. 2012](https://doi.org/10.1007/978-3-642-28997-2_26)) A follow-up proves submodularity and the
  1 − 1/e guarantee. `[sourced]` (search-result abstract of
  [Sha et al., "Optimizing top-k retrieval: submodularity analysis and search strategies"](https://pure.ecnu.edu.cn/en/publications/optimizing-top-k-retrieval-submodularity-analysis-and-search-stra/))
- **Lin & Bilmes objective.** `F(S) = L(S) + λ·R(S)` with
  - saturated coverage `L(S) = Σ_i min{ Σ_{j∈S} w_ij , α·Σ_{j∈V} w_ij }` (an item stops earning once it is
    "covered enough"), and
  - diversity reward `R(S) = Σ_k sqrt( Σ_{j∈S∩P_k} r_j )` over a partition P_1..P_K (k-means clusters in the
    paper): the square root gives diminishing returns for picking again from the same cluster.
  `[sourced†]` ([Lin & Bilmes 2011](https://aclanthology.org/P11-1052/))
- **Query-focused variant.** In the same paper the singleton reward r_j mixes the item's similarity to the query
  with its average similarity to the collection. `[sourced†]` ([Lin & Bilmes 2011](https://aclanthology.org/P11-1052/))
  This is the published template for "relevant and representative": relevance enters as r_j (and as w_i in the
  coverage term), representativeness as coverage of the pool, breadth as the per-cluster concave reward. `[inference]`
- **Guarantees.** Greedy maximisation of a monotone submodular function under a cardinality constraint is within
  1 − 1/e of optimal. `[sourced†]` ([Nemhauser, Wolsey, Fisher 1978](https://doi.org/10.1007/BF01588971))
  With a knapsack (token) budget, a cost-scaled greedy has a constant-factor guarantee. `[sourced†]`
  ([Lin & Bilmes 2010](https://aclanthology.org/N10-1134/))
- **Lazy greedy.** Keep marginal gains in a max-heap and re-evaluate only the top entry; valid because gains can
  only shrink. `[sourced†]` ([Minoux 1978](https://doi.org/10.1007/BFb0006528))
- **Cost.** One M×M similarity matrix (M²·d multiply-adds: ≈10⁸ for M = 500) plus greedy O(N·M²) worst case, far
  less with lazy evaluation. Milliseconds. `[inference]`
- **RAG use.** GeoRAG selects context with a "demand-weighted facility-location objective" that is monotone
  submodular with the 1 − 1/e guarantee and reports +6.5 to +7.5 exact-match points over top-k on six QA
  benchmarks, beating MMR, DPP, SMART-RAG and AdaGReS. `[sourced]` ([GeoRAG](https://arxiv.org/abs/2606.29328))
  Its demand distribution comes from generated sub-queries, i.e. an LLM. `[sourced]` (same abstract) The LLM-free
  analogue is to take the demand distribution from the candidate pool itself, weighted by retrieval score.
  `[inference]`

### 3.4 DPP and fast greedy MAP

- **Idea.** Build a kernel `L = diag(r)·S·diag(r)` (r = relevance, S = similarity); the determinant of the selected
  sub-matrix is large when items are relevant and mutually dissimilar. MAP inference is NP-hard; the usual answer
  is greedy. `[sourced]` ([Chen, Zhang, Zhou 2018](https://arxiv.org/abs/1709.05135))
- **Fast greedy.** Incremental Cholesky updates bring greedy MAP to O(N²·M) for N picks from M candidates, with a
  sliding-window variant when repulsion is only needed among recent picks. `[sourced†]` (same paper)
- **RAG use.** SMART-RAG uses a DPP to model relevance, diversity *and conflict*; it is "fully unsupervised and
  training-free" but its conflict term comes from an NLI model. `[sourced]` ([SMART-RAG](https://arxiv.org/abs/2409.13992);
  NLI detail per [GeoRAG's related work](https://arxiv.org/abs/2606.29328)) ScalDPP needs supervised training of an
  adapter, so it is out of scope. `[sourced]` ([ScalDPP](https://arxiv.org/abs/2604.03240))
- **Limit.** A DPP rewards *volume* (mutual dissimilarity), not coverage of the pool; an outlier is attractive to a
  DPP and unattractive to facility location. `[inference]`

### 3.5 RAG-specific selection papers

- **Dartboard.** Greedy maximisation of "relevant information gain" under a Gaussian model of query uncertainty
  (one parameter σ); it does not penalise similarity explicitly, diversity falls out of the objective; the paper
  shows it generalises kNN and MMR and gives a cross-encoder variant. `[sourced]`
  ([Dartboard](https://arxiv.org/abs/2407.12101), sections 2 and A.3–A.5) Exact benchmark numbers: not verified.
- **VRSD.** Selects the set whose *sum vector* is best aligned with the query, proves the joint
  similarity–diversity problem hard, and offers a parameter-free heuristic. `[sourced†]`
  ([VRSD](https://arxiv.org/abs/2407.04573); only the first part of the abstract was read this session)
- **AdaGReS.** Greedy selection under a token budget on "relevance minus intra-set redundancy", with a closed-form,
  per-query calibration of the trade-off and an ε-approximate submodularity argument. `[sourced]`
  ([AdaGReS](https://arxiv.org/abs/2512.25052))
- **MMR and farthest-point sampling in RAG.** Adding diversity "substantially increases the recall of selecting
  relevant sentences or chunks" before QA and summarisation. `[sourced]`
  ([Wang et al. 2025](https://arxiv.org/abs/2502.09017))
- **Controlled study.** Duplicates and LLM paraphrases of one document do not significantly improve answer
  correctness, whereas diverse documents are "highly beneficial". `[sourced]`
  ([Ross et al. 2026](https://arxiv.org/abs/2608.13956))
- **GIST.** Max-min diversification with a submodular utility (NeurIPS 2025), with (1/2 − ε) and (2/3 − ε) bounds
  for true metrics. `[sourced]` ([divsel README](https://crates.io/crates/divsel); original paper not read)
- **No head-to-head benchmark** of MMR vs facility location vs DPP vs Dartboard on *global/survey* questions was
  found. The comparisons above are on factoid or multi-hop QA. `[sourced]` (negative search result, 2026-12-14)

### 3.6 Graph random-walk selection (relevance + diversity on the graph itself)

- **LexRank.** Sentence salience as eigenvector centrality of a sentence-similarity graph. `[sourced]`
  ([Erkan & Radev 2004](https://arxiv.org/abs/1109.2128))
- **Biased LexRank.** The same walk with a restart distribution proportional to query relevance — a personalised
  PageRank over a passage-similarity graph, used for passage retrieval. `[sourced†]`
  ([Otterbacher, Erkan, Radev 2009](https://doi.org/10.1016/j.ipm.2008.06.004))
- **GRASSHOPPER.** Rank by a random walk with a prior; after each pick turn the picked node into an absorbing
  state, so its neighbourhood loses mass and the next pick comes from elsewhere. One framework for centrality,
  prior (query) and diversity. `[sourced†]` ([Zhu et al. 2007](https://aclanthology.org/N07-1013/))
- **DivRank.** Vertex-reinforced random walk: visited nodes attract more mass, so one representative per
  neighbourhood wins. `[sourced†]` ([Mei, Guo, Radev 2010](https://doi.org/10.1145/1835804.1835931))
- **For the target system.** These are the LLM-free, published form of "kNN graph + PageRank" and work directly on
  the chunk graph of section 1. GRASSHOPPER needs a matrix inverse per pick in its textbook form, which is fine on
  a pool of a few hundred nodes and not on the whole corpus. `[inference]`

### 3.7 Pros and cons for the target system

- All of section 3 is query-time only, needs no index, is deterministic, and costs milliseconds on a pool of a few
  hundred passages — negligible next to a cross-encoder pass. `[inference]`
- Cross-encoder scores can replace cosine as the relevance term in every objective above; they need a monotone
  squashing (sigmoid) before being mixed with cosine similarities. `[inference]`
- The pool is the weak point: if the top-M pool is itself dominated by one sub-topic, no selection rule can recover
  the missing ones. That is the argument for an offline partition (section 2) or a graph expansion (section 5.6).
  `[inference]`

---

## 4. Tree and hierarchy approaches

### 4.1 RAPTOR

- **Idea.** Recursively embed, cluster and summarise chunks, building a tree bottom-up; retrieve from all levels.
  `[sourced]` ([RAPTOR](https://arxiv.org/abs/2401.18059))
- **Steps.**
  1. Embed chunks.
  2. Reduce with UMAP; cluster with a Gaussian mixture, soft assignment (a chunk may sit in several clusters),
     number of clusters by BIC; first global clusters, then local clusters inside them.
  3. Summarise each cluster with an LLM; embed the summary; it becomes a parent node.
  4. Repeat on the parents until clustering is no longer possible.
  5. Query by **tree traversal** (layer by layer) or **collapsed tree** (all nodes of all layers in one flat
     index, top nodes until the token budget).
  `[sourced]` ([RAPTOR paper HTML](https://arxiv.org/html/2401.18059v1))
- **Where the LLM is.** Only step 3. Embedding, UMAP, GMM and both retrieval modes are LLM-free. `[sourced]` (same)
- **Reported results.** State of the art on QA tasks needing multi-step reasoning at the time; the abstract cites
  a 20-point absolute gain on QuALITY when coupled with GPT-4. `[sourced†]` (abstract tail not re-read)
- **Balanced-tree ablation.** The paper's appendix compares its clustering with summarising contiguous chunks and
  finds clustering better — still with LLM summaries. `[sourced]` (search-result summary of RAPTOR Appendix B)

### 4.2 What happens without LLM summaries

- **NavTree (2026).** Builds a deterministic balanced binary segment tree over chunks; each internal node holds a
  deterministic concatenation of representative sentences from its descendants ("no LLM calls at indexing");
  internal nodes are used only for routing and only leaf chunks are returned. `[sourced]`
  ([NavTree](https://arxiv.org/abs/2610.06902))
- **Its baseline "RAPTOR-Extractive"** is RAPTOR's collapsed tree with GMM + BIC but deterministic extractive
  cluster summaries instead of GPT-3.5. `[sourced]` (same paper)
- **Finding.** "The main benefit of summary trees in long-document QA can come from navigation rather than the
  generated summary content"; NavTree is the strongest matched-cost hierarchical retriever in their grid and ties
  the strongest flat baseline. `[sourced]` (abstract) This is a single recent preprint on long-document QA, not on
  corpus-level survey questions. `[sourced]` (scope stated in the abstract)
- **Centroid or medoid nodes.** No paper was found that tests "parent node = cluster centroid, returned text =
  medoid chunk". `[sourced]` (negative search result) Consequences by reasoning:
  - a centroid has no text, so it can route but cannot be returned;
  - a medoid chunk is already a leaf, so a collapsed tree over leaves + medoids only duplicates leaves — the
    collapsed tree adds nothing without new text;
  - what survives is the *tree as a partition*: use levels as strata for section 3.2 and centroids for routing.
  `[inference]`
- **Other 2025–2026 summary-free hierarchies.** ContextRAG builds its graph topology with residual-quantisation
  k-means and fuzzy Formal Concept Analysis over chunk embeddings, with no LLM extraction, but still spends 30 LLM
  calls on cluster-summary nodes. `[sourced]` ([ContextRAG](https://arxiv.org/abs/2605.19735)) E²GraphRAG keeps an
  LLM summary tree and builds only the entity graph with NLP tools. `[sourced]`
  ([E²GraphRAG](https://arxiv.org/abs/2505.24226))

### 4.3 Pros and cons for the target system

- **Pro:** hierarchical spherical k-means gives a deterministic, incremental tree with no UMAP and no LLM. `[inference]`
- **Con:** without generated text, a tree is just a multi-resolution partition; expect the gain to come from
  stratified selection, not from "summary nodes". `[inference]`

---

## 5. Graph RAG systems and what they need an LLM for

| System | Index | Query | LLM-free variant |
|---|---|---|---|
| GraphRAG (standard) | LLM: entities, relations, summaries, community reports | LLM map-reduce over reports | no |
| GraphRAG (`--method fast`) | NLP noun phrases + co-occurrence; **LLM** community reports | LLM | graph + communities only |
| LazyGraphRAG | **none** (noun phrases, co-occurrence, communities) | LLM: query refinement, relevance tests, map, reduce | index yes; query partly |
| LightRAG | LLM entity/relation extraction | LLM keyword extraction | no |
| HippoRAG / HippoRAG 2 | LLM OpenIE | LLM NER / triple filter; PPR is LLM-free | PPR step only |
| KET-RAG | LLM on "core" chunks; keyword–chunk bipartite graph without LLM | local search | bipartite half |
| nano-graphrag | as GraphRAG | as GraphRAG | no |
| GRAG, G-Retriever | given textual graph; trained GNN | LLM generation | retrieval step |
| PathRAG | LLM-built graph | path pruning (LLM-free), LLM generation | no |
| LinearRAG | **none** (NER + embeddings) | **none** for retrieval (PPR) | yes |
| SPRIG | **none** (NER co-occurrence) | **none** (PPR) | yes |
| LiteSemRAG, NoLLMRAG, TIGRAG | **none** | **none** for retrieval | yes |
| GAR / LADR | corpus kNN graph | adaptive re-ranking | yes |

Sources for each row are in the paragraphs below.

### 5.1 Microsoft GraphRAG (standard and fast)

- **Standard.** An LLM extracts entities and relationships, summarises them, communities are found with
  hierarchical Leiden, an LLM writes a report per community, and global queries are answered by map-reduce over
  community reports. `[sourced]` ([GraphRAG paper](https://arxiv.org/abs/2404.16130);
  [indexing methods](https://microsoft.github.io/graphrag/index/methods/))
- **FastGraphRAG.** "Entities are noun phrases extracted using NLP libraries such as NLTK and spaCy";
  "relationships are defined as text unit co-occurrence between entity pairs"; community reports are still
  written by an LLM from the raw text units. Chunks are made much smaller (50–100 tokens) for a better
  co-occurrence graph; the graph "tends to be quite a bit noisier". Graph extraction is estimated at roughly 75%
  of standard indexing cost. `[sourced]` ([indexing methods](https://microsoft.github.io/graphrag/index/methods/))
- **Evaluation.** LLM-judged head-to-head comparisons on comprehensiveness, diversity and empowerment for global
  "sensemaking" questions, where there is no ground-truth answer. `[sourced]`
  ([GraphRAG paper](https://arxiv.org/html/2404.16130v2))

### 5.2 LazyGraphRAG

- **Index (no LLM).** "Uses NLP noun phrase extraction to extract concepts and their co-occurrences", then "uses
  graph statistics to optimize the concept graph and extract hierarchical community structure". Summarise index:
  "None — the 'lazy' approach defers all LLM use until query time". `[sourced]`
  ([LazyGraphRAG blog](https://www.microsoft.com/en-us/research/blog/lazygraphrag-setting-a-new-standard-for-quality-and-cost/))
- **Query steps and where the LLM is.**
  1. *Refine query* — LLM: identify sub-queries, recombine, refine with matching concepts from the graph.
  2. *Match query*, per sub-query — **no LLM**: "uses text chunk embeddings and chunk-community relationships to
     first rank text chunks by similarity to the query, then rank communities by the rank of their top-k text
     chunks (best first)".
  3. *Relevance test* — LLM: sentence-level relevance assessor rates the top-k untested chunks of each community in
     rank order (breadth first); recurse into sub-communities after z successive communities yield nothing
     (iterative deepening); stop when the relevance test budget is spent.
  4. *Map* — concept sub-graph of relevant chunks and community grouping (no LLM), then LLM claim extraction.
  5. *Reduce* — LLM answer.
  `[sourced]` (same blog, Table 1)
- **Results.** On 5,590 AP news articles and 100 synthetic queries (50 local, 50 global), with LLM-judged
  comprehensiveness, diversity and empowerment: at a budget of 100 relevance tests it beats all conditions except
  GraphRAG global search on global queries; at 500 (4% of the query cost of GraphRAG global search at level C2) it
  significantly outperforms all conditions on local and global queries. `[sourced]` (same blog)
- **What is reusable without an LLM.** Step 2 is exactly an embedding-only "best-first over communities" ranking;
  the breadth-first/iterative-deepening schedule can be driven by a cross-encoder instead of an LLM relevance
  test. `[inference]`
- **Open-source status.** Whether LazyGraphRAG is in the public GraphRAG library: not verified (only a third-party
  claim was found).

### 5.3 LightRAG, nano-graphrag, PathRAG

- **LightRAG.** LLM-built entity/relation graph plus vectors; "dual-level retrieval" for low-level (specific) and
  high-level (thematic) discovery. `[sourced]` ([LightRAG](https://arxiv.org/abs/2410.05779);
  [repo](https://github.com/HKUDS/LightRAG)) Query-time keyword extraction also uses the LLM. `[sourced†]`
- **nano-graphrag.** A small re-implementation of GraphRAG; same LLM requirements. `[sourced†]`
  ([repo](https://github.com/gusye1234/nano-graphrag))
- **PathRAG.** Argues the weakness of graph RAG is *redundancy* of retrieved information; retrieves key relational
  paths and prunes them. `[sourced]` ([PathRAG](https://arxiv.org/abs/2502.14902)) The index graph is LLM-built.
  `[sourced†]`

### 5.4 HippoRAG and HippoRAG 2

- **HippoRAG.** LLM OpenIE turns passages into triples forming a knowledge graph; query entities seed a
  Personalized PageRank; passages are ranked by the PPR mass of their nodes. `[sourced]`
  ([HippoRAG](https://arxiv.org/abs/2405.14831))
- **HippoRAG 2.** Same offline OpenIE (LLM) with embedding-based synonym detection; adds *passage nodes* linked by
  "contains" edges to their phrases, seeds PPR with both passages and triples scored by the embedding model, and
  uses an LLM "recognition memory" step to filter triples online. `[sourced]`
  ([HippoRAG 2 HTML](https://arxiv.org/html/2502.14802v2))
- **Results.** HippoRAG 2 claims to beat standard RAG on factual, sense-making and associative tasks, where earlier
  graph methods fell below standard RAG on factual memory. `[sourced]` ([HippoRAG 2](https://arxiv.org/abs/2502.14802))
- **LLM-free part.** PPR itself and the passage-node construction. Replace OpenIE by NER or keywords and one gets
  LinearRAG/SPRIG (5.6). `[inference]`

### 5.5 KET-RAG, GRAG, G-Retriever

- **KET-RAG.** (1) Build a kNN graph over chunks; (2) PageRank on it selects "core" chunks; (3) LLM builds a
  knowledge-graph *skeleton* from those only; (4) a text–keyword bipartite graph over all chunks, linking keywords
  to the chunks containing them, is "a lightweight alternative to a full knowledge graph"; (5) retrieval runs local
  search on both. Claims retrieval quality comparable to Microsoft Graph-RAG with indexing cost over an order of
  magnitude lower. `[sourced]` ([KET-RAG](https://arxiv.org/html/2502.09304v2))
- **GRAG.** Retrieves textual sub-graphs with a divide-and-conquer strategy in linear time and feeds text and graph
  views to the LLM; assumes a networked corpus such as a citation graph. `[sourced]`
  ([GRAG](https://arxiv.org/abs/2405.16506))
- **G-Retriever.** Question answering over a given textual graph; retrieval is posed as a Prize-Collecting Steiner
  Tree over nodes/edges scored by embedding similarity, followed by a GNN and an LLM. `[sourced†]`
  ([G-Retriever](https://arxiv.org/abs/2402.07630)) The PCST step is LLM-free but targets entity graphs. `[inference]`

### 5.6 LLM-free graph indexing for RAG (2025–2026)

- **LinearRAG (ICLR 2026).** "Tri-Graph" of passages, sentences and entities; entities come from lightweight NER
  (spaCy), edges are "passage contains entity" and "sentence mentions entity"; no relation extraction, zero LLM
  tokens, linear in corpus size, incremental (only new passages are processed). Retrieval: entity activation by
  semantic bridging, then passage ranking by Personalized PageRank. Reported as the fastest whole pipeline with
  "zero token usage". `[sourced]` ([LinearRAG HTML](https://arxiv.org/html/2510.10114v4);
  [repo](https://github.com/DEEP-PolyU/LinearRAG))
- **SPRIG.** "CPU-only, linear-time, token-free GraphRAG pipeline": NER-driven co-occurrence graph plus PPR. Its
  conclusion is cautious: it characterises "when CPU-friendly graph retrieval helps multi-hop recall and when
  strong lexical hybrids (RRF) are sufficient". `[sourced]` ([SPRIG](https://arxiv.org/abs/2602.23372))
- **NexusRAG.** Extends the Tri-Graph with an entity neighbourhood structure from co-occurrence and semantic
  similarity. `[sourced]` ([NexusRAG](https://arxiv.org/abs/2609.37661))
- **LiteSemRAG.** "Fully LLM-free": heterogeneous graph from contextual token-level embeddings, co-occurrence
  weighting at query time; best MRR@10 on three datasets against LLM-based graph RAG, zero LLM tokens. `[sourced]`
  ([LiteSemRAG](https://arxiv.org/abs/2604.16350))
- **NoLLMRAG.** Three-layer heterogeneous index built without LLMs, graph-statistics keyword extraction; under
  double-blind review when found. `[sourced]` ([OpenReview PDF](https://openreview.net/pdf/4b649c41d5b890df69d61e2d741ff34599431c36.pdf),
  via search summary)
- **TIGRAG.** Token co-occurrence graph from sliding-window statistics, graph expansion plus neural reranking.
  `[sourced]` ([TIGRAG](https://arxiv.org/abs/2606.30093))
- **TERAG.** Low-token graph plus PPR; reaches "at least 80% of the accuracy" of popular graph RAG with 3–11% of
  the output tokens (still uses an LLM). `[sourced]` ([TERAG](https://arxiv.org/abs/2509.18667))
- **Common pattern.** All of these replace LLM extraction by *lexical* units (NER, noun phrases, keywords, tokens)
  linked to passages, then propagate with PPR. All are evaluated on multi-hop QA recall, **not** on global/coverage
  questions. `[sourced]` (evaluation sets named in each abstract)
- **Sobering context.** LinearRAG's authors note that "recent studies reveal that GraphRAG models frequently
  underperform even naive RAG approaches on many real-world applications". `[sourced]`
  ([LinearRAG HTML](https://arxiv.org/html/2510.10114v4), citing
  [Han et al. 2025](https://arxiv.org/abs/2502.11371), [Xiang et al. 2025](https://arxiv.org/abs/2506.05690),
  [Zhou et al. 2025](https://arxiv.org/abs/2503.04338))

### 5.7 Graph-based re-ranking over a corpus graph

- **GAR.** Pre-compute a corpus kNN graph. While re-ranking a candidate pool in batches, alternately take the next
  batch from the initial ranking and from the *graph neighbours of the best-scored documents so far*. This lifts the
  recall ceiling of the pool; on MS MARCO passage ranking it improved nDCG of a BM25 pool by up to 8% with a monoT5
  ranker, at minimal cost. `[sourced]` ([MacAvaney, Tonellotto, Macdonald 2022](https://arxiv.org/abs/2208.08942))
- **LADR.** Seeds a dense-retrieval exploration of a document proximity graph with lexical results, in proactive
  and adaptive variants. `[sourced]` ([Kulkarni et al. 2023](https://arxiv.org/abs/2307.16779))
- **For the target system.** GAR is the cheapest published way to use a chunk kNN graph: it reuses the existing
  cross-encoder, needs no communities, and directly addresses "the pool is the weak point" (3.7). It improves
  recall of relevant items, not diversity by itself. `[inference]`

### 5.8 Pros and cons for the target system

- A lexical-unit graph (noun phrases / keywords ↔ chunks) is complementary to an embedding kNN graph: it links
  passages that share a rare term but are not close in embedding space. The system already has a BM25 index, so
  the vocabulary side exists. `[inference]`
- NER or noun-phrase extraction in pure Rust is an extra dependency question; a keyword graph from BM25 statistics
  (high-IDF terms shared between chunks) avoids it. `[inference]`
- None of the LLM-free graph systems above reports results on global questions, so their benefit for this feature
  is unproven. `[sourced]` (see 5.6)

---

## 6. Citation graph + embedding hybrids for scientific literature

### 6.1 Evidence from scientometrics

- **Citation-only comparison.** On 2.15 million biomedical articles, bibliographic coupling slightly outperformed
  co-citation, and direct citation was the least accurate; a bibliographic-coupling + text hybrid was slightly
  better still. `[sourced]` (abstract of [Boyack & Klavans 2010](https://doi.org/10.1002/asi.21419); ranking detail
  from the search-result summary of the same paper)
- **Text-only comparison.** Nine text-based similarity approaches were compared on the same corpus. `[sourced]`
  ([Boyack et al. 2011](https://doi.org/10.1371/journal.pone.0018029))
- **Principled evaluation.** With BM25 text relatedness as the criterion, "bibliographic coupling relations yield
  more accurate clustering solutions than direct citation relations and cocitation relations"; extended direct
  citation is similar or slightly better. `[sourced]` ([Waltman et al. 2020](https://doi.org/10.1162/qss_a_00035))
- **Hybrid at scale.** On nine million documents, "a hybrid relatedness measure based equally on direct citation
  and PubMed-related article scores gives more accurate clusters (in the aggregate) than the other relatedness
  measures tested", and the differences in cluster *contents* between models are larger than the differences in
  accuracy — text and citation logics are complementary. `[sourced]`
  ([Boyack & Klavans 2020](https://doi.org/10.1162/qss_a_00085))
- **Enhancing direct citation.** Seven approaches compared with a MeSH-based criterion; co-citation performs worst.
  `[sourced]` ([Ahlgren et al. 2020](https://doi.org/10.1162/qss_a_00027)) Which enhanced variant ranked best: not
  verified (abstract truncated).
- **Small-corpus hybrid.** A linear combination of citation similarity (bibliographic coupling + co-citation) and
  text similarity, clustered with Louvain, to detect research topics. `[sourced]`
  ([Yu et al. 2017](https://doi.org/10.1371/journal.pone.0187164))
- **Earlier hybrid work.** Ahlgren & Colliander compared five document–document similarity approaches including
  citation/text combinations. `[sourced]` (title only; [doi](https://doi.org/10.1016/j.joi.2008.11.003))
  Janssens, Glänzel & De Moor's hybrid mapping papers: DOI not verified.

### 6.2 Citations inside the embedding

- **SPECTER.** Trains a document encoder on "a powerful signal of document-level relatedness: the citation graph".
  `[sourced]` ([Cohan et al. 2020](https://arxiv.org/abs/2004.07180))
- **SciNCL.** Samples contrastive pairs from citation-graph embeddings instead of discrete citation links.
  `[sourced]` ([Ostendorff et al. 2022](https://arxiv.org/abs/2202.06671))
- **SciRepEval** is the benchmark for such representations. `[sourced]` ([Singh et al. 2023](https://arxiv.org/abs/2211.13308))
- **Implication.** Citation signal improves *paper-level* topical similarity; the target system's vectors are a
  general-purpose passage model without that signal, so adding citation edges explicitly is the available route.
  `[inference]`

### 6.3 Comparing emergent clusters with curated labels

- **ARI** — pair-counting agreement corrected for chance. `[sourced†]` ([Hubert & Arabie 1985](https://doi.org/10.1007/BF01908075))
- **NMI / AMI** — information shared between two partitions; AMI corrects for chance and is preferred when clusters
  are many and small. `[sourced†]` ([Vinh, Epps, Bailey 2010](https://www.jmlr.org/papers/v11/vinh10a.html))
- **V-measure** — harmonic mean of homogeneity and completeness; identical to NMI with arithmetic normalisation.
  `[sourced†]` ([Rosenberg & Hirschberg 2007](https://aclanthology.org/D07-1043/))
- **Purity** rises trivially with the number of clusters; report it only next to the cluster count. `[inference]`
- **Multi-label caveat.** Curated tags are multi-label and passages inherit them from papers, so compare at paper
  level (majority community of a paper's chunks vs its primary tag) and expect only moderate agreement. `[inference]`

### 6.4 Pros and cons for the target system

- **Evidence says mixing helps at paper level**, and that text and citation clusters differ substantially. `[sourced]`
  (6.1) No study was found for *passage-level* graphs with paper-level curated edges. `[sourced]` (negative result)
- **Practical design.** Two layers: (a) a paper graph mixing embedding similarity of paper centroids, bibliographic
  coupling / direct citation, shared tags and shared authors; (b) the chunk graph of section 1. Paper communities
  then act as a second stratification key at selection time. `[inference]`
- **Risk.** A few hundred papers with curated links give a small, dense citation graph where coupling counts are
  noisy; normalise (cosine of reference lists) and cap the edge weight relative to text edges. `[inference]`

---

## 7. Evaluating global / coverage retrieval without an LLM judge at eval time

### 7.1 Microsoft BenchmarkQED

- **AutoQ** generates synthetic queries "ranging from local queries ... to global queries (requiring reasoning over
  large portions or the entirety of a dataset)"; four classes from a 2×2 of source and scope. `[sourced]`
  ([README](https://github.com/microsoft/benchmark-qed);
  [blog](https://www.microsoft.com/en-us/research/blog/benchmarkqed-automated-benchmarking-of-rag-systems/))
  Class names (data-local, activity-local, data-global, activity-global): `[sourced†]`.
- **AutoE** compares answers pairwise with an LLM judge on relevance, comprehensiveness, diversity and
  empowerment, and "supports assertion-based scoring using either manually-authored assertions or those generated
  by AutoQ". `[sourced]` (README)
- **Retrieval metrics (the part relevant here).** `generate-retrieval-reference` clusters text units into semantic
  groups and, for each question, assesses chunk relevance with an LLM (UMBRELA-style 0–3 scale); `retrieval-scores`
  then computes "precision, recall, and fidelity metrics against the reference data", with fidelity as
  Jensen–Shannon or total-variation distance, at several cluster counts (10/20/40), with significance tests.
  `[sourced]` ([retrieval metrics docs](https://microsoft.github.io/benchmark-qed/cli/retrieval_scores/))
- **Reading.** Fidelity presumably compares the distribution of retrieved relevant chunks over clusters with the
  reference distribution — a published precedent for "representative" as a measurable property. Exact formula: not
  verified. `[inference]`
- **LLM dependence.** The reference is built once with an LLM; scoring later runs still configure an LLM for
  chunks not in the reference. For the target system, freeze the qrels so scoring is LLM-free. `[inference]`
- A `chunk-assertion-scores` command exists; its semantics: not verified. `[sourced]` (CLI listing on the
  [AutoE page](https://microsoft.github.io/benchmark-qed/cli/autoe/))

### 7.2 TREC diversity-track metrics (all computable without an LLM once subtopics are labelled)

- **Subtopic recall (S-recall@k).** Fraction of a query's subtopics covered by the top k. `[sourced†]`
  ([Zhai, Cohen, Lafferty 2003](https://doi.org/10.1145/860435.860440))
- **α-nDCG.** nDCG where the gain of a document for a nugget/subtopic is discounted by (1−α)^(times already seen).
  `[sourced†]` ([Clarke et al. 2008](https://doi.org/10.1145/1390334.1390446))
- **Intent-aware measures** (e.g. Precision-IA, MAP-IA): average a standard measure over intents weighted by intent
  probability. `[sourced†]` ([Agrawal et al. 2009](https://doi.org/10.1145/1498759.1498766))
- **ERR-IA.** Intent-aware version of Expected Reciprocal Rank. `[sourced†]`
  (ERR: [Chapelle et al. 2009](https://doi.org/10.1145/1645953.1646033); the IA extension paper's DOI: not verified)
- **Track definition.** The TREC 2009 Web track diversity task defined topics with explicit subtopics and used
  these measures. `[sourced†]` ([overview](https://trec.nist.gov/pubs/trec18/papers/WEB09.OVERVIEW.pdf))
- **Fit.** With a fixed budget N and no meaningful order inside the context, S-recall@N and a set-level
  "proportionality" score matter more than rank-discounted measures. `[inference]`

### 7.3 Nugget-based evaluation

- **TREC 2024 RAG / AutoNuggetizer.** Refactors the 2003 nugget methodology: LLMs create nuggets and assign them to
  answers; on 21 topics and 45 runs the fully automatic scores correlate strongly with (mostly) manual ones.
  `[sourced]` ([Pradeep et al. 2024](https://arxiv.org/abs/2411.09607); extended as
  [The Great Nugget Recall](https://arxiv.org/abs/2504.15068))
- **Use without an LLM at eval time.** Nuggets are created and matched to *passages* once (by a person or a one-off
  LLM pass), stored as a qrels file "passage → nuggets", and retrieval is then scored by nugget recall@N and
  α-nDCG with no model in the loop. `[inference]`
- **SummHay.** Synthetic "haystacks" where known insights repeat across documents, giving exact coverage and
  citation scores. `[sourced]` ([Laban et al. 2024](https://arxiv.org/abs/2407.01370))
- **BERDS.** Benchmark for retrieving a set that covers diverse perspectives; existing retrievers cover all
  perspectives on only 40% of examples. `[sourced]` ([Chen & Choi 2024](https://arxiv.org/abs/2409.18110))

### 7.4 Cheap subtopic labels for a small corpus

All `[inference]`:

1. **Paper as subtopic.** For a survey question, the relevant *papers* are the subtopics; S-recall over distinct
   relevant papers needs only paper-level judgements (a few hundred papers is hand-labelable per question).
2. **Curated tags as subtopics.** Intent set = tags of the relevant papers; α-nDCG over tags.
3. **Structured records as nuggets.** Each numeric record (quantity, material, energy, ...) that a question should
   surface is a ready-made nugget tied to a source passage.
4. **Planted fixture.** A synthetic base with K planted sub-topics per question gives exact ground truth for unit
   tests of the selection code.
5. **One-off assisted labelling**, frozen as qrels, for 20–50 real questions.

Report, per mode: nugget/subtopic recall@N, α-nDCG@N, mean relevance of the selected set (to show breadth was not
bought with irrelevance), and number of distinct papers.

---

## 8. Pure-Rust building blocks

All versions, dates, licences and direct dependencies below were read from the crates.io API on 2026-12-14
(`[sourced]`: `https://crates.io/crates/<name>`). "Date" is the publication date of the listed version.
"Pure Rust" is judged from **direct** dependencies and build-dependencies only; transitive dependencies were not
audited (not verified). API remarks come from each crate's README on crates.io.

### 8.1 kNN / ANN

| Crate | Version (date) | Licence | Pure Rust? | State and fit |
|---|---|---|---|---|
| `hnsw_rs` | 0.3.5 (2026-10-09) | MIT/Apache-2.0 | yes by direct deps (`anndists`, `mmap-rs`, `rayon`) | Maintained; cosine and custom distances; multithreaded insert/search. Good for 10x scale. |
| `instant-distance` | 0.6.1 (2023-06-26) | MIT OR Apache-2.0 | yes | Small HNSW; no release since 2023. |
| `usearch` | 2.26.6 (2026-10-25) | Apache-2.0 | **no** (`cxx`, `cxx-build`: C++) | Excluded by the pure-Rust rule. |
| `kiddo` | 6.4.0 (2026-12-14) | MIT OR Apache-2.0 | build-dep `cc` | k-d tree; not suited to 384-d `[inference]`. |
| `arroy` | 0.9.0 (2026-10-22) | MIT | **no** (`heed` = LMDB, C) `[sourced†]` | Annoy-like on LMDB; excluded. |
| `rinnd-core` | 0.5.2-alpha.2 (2026-12-13) | BSD-2-Clause | yes by direct deps | NN-Descent port of PyNNDescent (kNN-graph construction is its purpose); pre-release. |
| `ann-search-rs` | 0.15.0 (2026-12-11) | MIT | not verified | Exhaustive, HNSW, IVF, NN-Descent, Vamana; aimed at single-cell data. |
| `linfa-nn` | 0.9.0 (2026-11-23) | MIT OR Apache-2.0 | yes | k-d/ball tree; low-dimensional use. |
| `simsimd` | 6.5.16 (2026-03-07) | Apache-2.0 | **no** (build-dep `cc`) | SIMD distance kernels in C. |
| brute force | `rayon` 1.12.0 (2026-04-14), `wide` 1.8.0 (2026-12-13) or `pulp` 0.22.3 (2026-06-20) | MIT/Apache family | yes | See below. |

- **Recommendation: brute force now.** A blocked, `rayon`-parallel dot-product top-k over 3·10⁴ × 384 is seconds
  and about 60 lines; it is exact, deterministic and has no index to keep in sync. Incremental updates are m·n.
  `[inference]`
- **At 10x**, a full rebuild is 100x the work (minutes to an hour, not seconds); switch the *rebuild* to `hnsw_rs`
  or NN-Descent, keep brute force for incremental inserts. `[inference]`

### 8.2 Graph and community detection

| Crate | Version (date) | Licence | Pure Rust? | State and fit |
|---|---|---|---|---|
| `petgraph` | 0.8.3 (2025-09-30) | MIT OR Apache-2.0 | yes | Graph types, `page_rank`; **no** Louvain/Leiden in `petgraph::algo` (docs.rs index checked). |
| `rustworkx-core` | 0.18.1 (2026-07-29) | Apache-2.0 | yes by direct deps | No Louvain/Leiden item found in the docs.rs item list (weakly verified). |
| `graphrs` | 0.12.0 (2026-08-24) | MIT | yes by default (`lapack-sys` optional) | Has `algorithms::community::{leiden, louvain, partitions}`; name-keyed generic graph, heavier API. |
| `leiden-rs` | 0.8.1 (2026-05-15) | MIT OR Apache-2.0 | yes | Leiden with modularity, CPM, RB; seeded; hierarchical levels; resolution profile; optional `petgraph` adapter. First published 2026-04; repository on gitcode.com. |
| `rune-leiden` | 0.3.0 (2026-11-13) | MIT | yes, **zero dependencies** | Leiden and Louvain; modularity with γ or CPM; deterministic per seed; partition at every level. New, few downloads. |
| `single-clustering` | 0.7.0 (2026-08-04) | "non-standard" on crates.io (not verified) | yes by direct deps (`nalgebra-sparse`) | Leiden (RB and CPM) on CSR; "bit-for-bit identical" with a seed; 100k nodes/840k edges ≈110 ms; README warns the API may change. |
| `fa-leiden-cd` | 0.1.0 (2025-08-27) | "non-standard" (not verified) | yes | Single release; hierarchy output. |
| `clust-libreville-rs` | 0.1.1 (2026-10-26) | MIT | yes (`rayon`; `cubecl` optional) | Parallel *and* deterministic Leiden for kNN graphs; pre-release. |
| `graphina` | 0.4.0-alpha.6 (2026-09-07) | MIT OR Apache-2.0 | yes by direct deps | Alpha; community detection as an extension. |
| `infomap-rs` | 0.1.1 (2026-04-20) | MIT OR Apache-2.0 | yes | Infomap (map equation), hierarchical, seeded. |
| `xgraph` | 3.0.0 (2026-08-25) | MIT | yes | General graph library including community detection. |
| `rust-igraph` | 0.7.0 (2026-06-08) | **GPL-2.0-or-later** | yes | Licence likely unsuitable. |
| `network-partitions`, `louvain` | — | — | — | No crate of either name on crates.io (API 404). The Rust Leiden behind `graspologic` is not published under that name: not verified. |

- **Recommendation: hand-write or vendor.** Louvain is ~150 lines and Leiden ~400 over a CSR graph; at tens of
  thousands of nodes performance is irrelevant, and owning the code gives exact control of tie-breaking and seed,
  which is what determinism in tests needs. If a crate is preferred, `rune-leiden` (zero deps, MIT, seeded,
  hierarchical) and `leiden-rs` (more features, more users) are the candidates; both are less than a year old, so
  pin the version and keep a golden-partition test. `[inference]`
- **Personalized PageRank**: 40 lines of power iteration over CSR; no crate needed. `[inference]`

### 8.3 Clustering on vectors

| Crate | Version (date) | Licence | Pure Rust? | State and fit |
|---|---|---|---|---|
| `linfa-clustering` | 0.9.0 (2026-11-23) | MIT OR Apache-2.0 | yes (BLAS support removed/optional) | K-Means, DBSCAN, GMM listed in the README; OPTICS in 0.9.0: not verified. Pulls `ndarray` + `linfa`. |
| `hdbscan` | 0.12.0 (2025-11-24) | MIT OR Apache-2.0 | yes (`kdtree`, `num-traits`) | "Only supports the K-d Tree nearest neighbours algorithm" — slow in 384-d `[inference]`. |
| `hdbscan-rs` | 0.6.1 (2026-03-13) | MIT OR Apache-2.0 | yes by direct deps | scikit-learn-compatible HDBSCAN. |
| `petal-clustering` | 0.14.0 (2026-09-29) | Apache-2.0 | yes by direct deps | DBSCAN, HDBSCAN, OPTICS on `ndarray`. |
| `kmeans` | 2.0.2 (2026-03-03) | Apache-2.0 | yes | SIMD k-means; stable-toolchain support: not verified. |
| `kentro` | 0.2.1 (2025-06-18) | Apache-2.0 | yes | Standard, **spherical**, balanced k-means and k-medoids. |
| `clustering` | 0.2.2 (2025-11-21) | MIT | yes | Minimal k-means. |
| `kodama` | 0.3.0 (2023-01-04) | MIT | yes, zero deps | Agglomerative (fastcluster port); stable but O(n²) input. |
| `linfa-hierarchical` | 0.9.0 (2026-11-23) | MIT OR Apache-2.0 | yes | Wrapper around `kodama`. |
| `evoc` | 0.0.1 (2026-05-29) | BSD-2-Clause | **no** (build-dep `cc`) | Rust port of EVoC; first release. |

- **Recommendation: hand-write spherical k-means** (seeded k-means++, ~100 lines, reuses the dot-product kernel).
  HDBSCAN is not recommended at 384-d without dimension reduction. `[inference]`

### 8.4 Selection / diversity

| Crate | Version (date) | Licence | Note |
|---|---|---|---|
| `rankops` | 0.5.1 (2026-11-04) | MIT OR Apache-2.0 | RRF, CombMNZ, **MMR**, IR evaluation metrics; all deps optional. Whether it has DPP or α-nDCG: not verified. |
| `mmr-rerank` | 0.1.0 (2026-05-16) | MIT OR Apache-2.0 | Zero deps; 23 downloads. |
| `divsel` | 0.1.0 (2026-09-03) | Apache-2.0 | GIST max-min diversification with submodular utility; 15 downloads. |
| `mnem-graphrag` | 0.1.7 (2026-05-21) | Apache-2.0 | "LLM-free GraphRAG": extractive community summarisation as `α·cos(s, centroid) + β·cos(s, query) + γ·centrality` plus MMR; Leiden and PPR listed as not yet done in its README. Tied to its own ecosystem. |

- **No established crate** for facility location, saturated coverage or DPP MAP was found. `[sourced]` (crates.io
  searches for "submodular", "facility location", "determinantal")
- **Recommendation: hand-write.** MMR is 30 lines, lazy-greedy facility location / Lin–Bilmes ~100 lines with a
  `BinaryHeap`, PM-2 ~60 lines, fast greedy DPP ~80 lines. `[inference]`

---

## Comparison of candidate pipelines

No pipeline below needs an LLM. Costs are for n = 3·10⁴, d = 384, pool M ≈ 300–1000, budget N ≈ 20–40, and are
`[inference]` estimates unless a row cites a source in the sections above.

| # | Graph rule × clustering × selection | Index cost | Query cost | Deterministic | Incremental update | Strengths | Weaknesses |
|---|---|---|---|---|---|---|---|
| P0 | none × none × MMR on RRF pool | none | <1 ms | yes | n/a | 30 lines; baseline every paper compares against | no coverage notion; λ tuning; limited by the pool |
| P1 | none × query-time clusters of the pool × Lin–Bilmes (saturated coverage + per-cluster √ reward), lazy greedy | none | M² sims ≈ 5–30 ms | yes | n/a | relevance and representativeness in one objective with a 1−1/e guarantee; no index to maintain | limited by the pool; two weights (α, λ) |
| P2 | mutual-kNN + SNN/CSLS weights, same-paper edges excluded × Leiden (CPM, seeded, 2 levels) × rank communities by relevance mass, PM-2 quotas, MMR inside each | kNN seconds; Leiden ms | pool + lookup, <5 ms | yes with seed, serial | m·n kNN insert; neighbour-vote assignment; periodic re-run with warm start | corpus-level breadth prior (GraphRAG/LazyGraphRAG shape); communities are inspectable and comparable with tags | partition may shift on re-run; resolution γ to choose; more code and stored state |
| P3 | none × hierarchical spherical k-means × stratified/proportional quotas + MMR | seconds | <5 ms | yes with seed | nearest centroid; occasional re-fit | simplest offline partition; best incremental story | K to choose; spherical clusters cut across elongated topics |
| P4 | kNN graph × none × GAR-style pool expansion with the cross-encoder, then P1 | kNN seconds | extra reranker batches | yes | m·n kNN insert | raises pool recall, which P0–P1 cannot | costs cross-encoder calls; recall, not diversity, by itself |
| P5 | kNN graph × none × biased PageRank from seeds + GRASSHOPPER/DivRank picks | kNN seconds | PPR over sub-graph, ms | yes | m·n kNN insert | relevance, centrality and diversity in one walk | diffusion blurs relevance; damping to tune; matrix inverse per pick in textbook GRASSHOPPER |
| P6 | none × HDBSCAN × stratified | minutes at 384-d | <5 ms | yes | `approximate_predict` | no K; noise detection | noise points have no stratum; weak in high dimension |
| P7 | none × RAPTOR-style GMM tree with medoid nodes × collapsed-tree retrieval | seconds–minutes | <5 ms | only without UMAP | re-fit | familiar shape | without generated text the collapsed tree duplicates leaves |
| P8 | P2 with a second, paper-level graph mixing embeddings + bibliographic coupling + tags | + ms | as P2 | as P2 | as P2 | uses curated edges; scientometric evidence that hybrids cluster better | evidence is paper-level and large-scale; small citation graph is noisy |
| P9 | keyword/noun-phrase ↔ chunk bipartite graph × Leiden × PPR (LinearRAG/LazyGraphRAG shape) | linear | PPR ms | yes | linear | links passages sharing rare terms | needs phrase extraction; evaluated only on multi-hop QA |

---

## Ranked shortlist for the target system

**1. P1 — query-time submodular selection over a widened pool (with P0 as the baseline it must beat).**
- No index, no stored state, deterministic, a few milliseconds, ~150 lines of Rust.
- It is the one published objective that states "relevant *and* representative" directly: relevance in the
  rewards, coverage of the pool in the saturated term, breadth in the per-cluster concave term, with a greedy
  guarantee. `[sourced†]` ([Lin & Bilmes 2011](https://aclanthology.org/P11-1052/))
- Facility-location selection has direct evidence in both IR diversity and RAG context selection. `[sourced]`
  ([Zuccon et al. 2012](https://doi.org/10.1007/978-3-642-28997-2_26); [GeoRAG](https://arxiv.org/abs/2606.29328))
- It reuses everything that exists (RRF pool, cross-encoder scores as rewards). `[inference]`
- Ship it first; it also produces the evaluation harness (section 7) that any later pipeline needs. `[inference]`

**2. P2 — offline mutual-kNN/SNN chunk graph + seeded Leiden + proportional (PM-2) allocation; optionally P8's
paper-level hybrid edges.**
- This is the only family that supplies a *corpus-level* notion of breadth, i.e. it can notice that a relevant
  community is missing from the pool. It is the LLM-free core that GraphRAG and LazyGraphRAG share (communities;
  best-first ranking of communities by their chunks' ranks). `[sourced]`
  ([LazyGraphRAG blog](https://www.microsoft.com/en-us/research/blog/lazygraphrag-setting-a-new-standard-for-quality-and-cost/))
- Index cost is seconds and stays cheap at 10x with an ANN rebuild; Leiden itself is negligible. `[inference]`
- Communities are a by-product worth having: they can be shown, compared with curated tags (AMI/ARI), and mixed
  with citation edges, where the scientometric evidence favours hybrids. `[sourced]`
  ([Boyack & Klavans 2020](https://doi.org/10.1162/qss_a_00085))
- Build it only if P1 plateaus on subtopic recall, because it adds stored state, a resolution parameter and a
  stability question. `[inference]`

**3. P4 — GAR-style pool expansion over the same kNN graph, feeding P1.**
- Cheapest use of the graph (no communities), published and measured, and it attacks the actual ceiling of P1:
  relevant sub-topics that never enter the pool. `[sourced]` ([GAR](https://arxiv.org/abs/2208.08942))
- It shares the kNN graph with P2, so it is a stepping stone rather than a detour. `[inference]`

Not shortlisted: P3 is the fallback if Leiden's instability on updates proves annoying (same selection code,
different partition). P5 and P9 are plausible but have no evidence on global questions. P6 and P7 are poor fits
(noise points; nothing to gain from a tree without generated text).

**Main open risk, whatever the pipeline:** no source found evaluates LLM-free selection on *global/survey*
questions; all quantitative evidence is on factoid, multi-hop or web-diversity tasks. The evaluation set of
section 7.4 is therefore part of the work, not an afterthought. `[inference]`

---

## Sources (accessed 2026-12-14)

### Graph construction, hubness
- Radovanović, Nanopoulos, Ivanović 2010, "Hubs in Space", JMLR — https://www.jmlr.org/papers/v11/radovanovic10a.html
- Schnitzer et al. 2012, "Local and Global Scaling Reduce Hubs in Space", JMLR — https://www.jmlr.org/papers/v13/schnitzer12a.html
- Feldbauer & Flexer 2019, hubness reduction comparison, KAIS — https://doi.org/10.1007/s10115-018-1205-y
- Nielsen & Hansen 2023, "Hubness Reduction Improves Sentence-BERT Semantic Spaces" — https://arxiv.org/abs/2311.18364
- Ozaki et al. 2011, mutual kNN graphs — https://aclanthology.org/W11-0318/
- Zelnik-Manor & Perona 2004, "Self-Tuning Spectral Clustering" — https://papers.nips.cc/paper/2004/hash/40173ea48d9567f1f393b20c855bb40b-Abstract.html
- Conneau et al. 2018 (CSLS) — https://arxiv.org/abs/1710.04087
- Jarvis & Patrick 1973 (SNN) — https://doi.org/10.1109/T-C.1973.223640
- Levine et al. 2015 (PhenoGraph) — https://doi.org/10.1016/j.cell.2015.05.047
- Seurat `FindNeighbors` — https://satijalab.org/seurat/reference/findneighbors
- Dong, Charikar, Li 2011 (NN-Descent) — https://doi.org/10.1145/1963405.1963487
- McInnes, Healy, Melville 2018 (UMAP) — https://arxiv.org/abs/1802.03426 ; https://umap-learn.readthedocs.io/en/latest/how_umap_works.html
- Grootendorst 2022 (BERTopic) — https://arxiv.org/abs/2203.05794 ; https://maartengr.github.io/BERTopic/algorithm/algorithm.html
- scanpy `pp.neighbors` — https://scanpy.readthedocs.io/en/stable/api/generated/scanpy.pp.neighbors.html
- EVoC — https://github.com/TutteInstitute/evoc

### Community detection and clustering
- Blondel et al. 2008 (Louvain) — https://arxiv.org/abs/0803.0476
- Traag, Waltman, van Eck 2019 (Leiden) — https://arxiv.org/abs/1810.08473 ; https://doi.org/10.1038/s41598-019-41695-z
- Traag, Van Dooren, Nesterov 2011 (CPM) — https://arxiv.org/abs/1104.3083
- Fortunato & Barthélemy 2007 (resolution limit) — https://arxiv.org/abs/physics/0607100
- leidenalg reference — https://leidenalg.readthedocs.io/en/stable/reference.html
- Sahu 2024, dynamic Leiden — https://arxiv.org/abs/2405.11658 ; https://arxiv.org/abs/2410.15451
- Sahu 2023, GVE-Leiden — https://arxiv.org/abs/2312.13936
- Raghavan, Albert, Kumara 2007 (label propagation) — https://arxiv.org/abs/0709.2938
- Biemann 2006 (Chinese Whispers) — https://aclanthology.org/W06-3812/
- Campello, Moulavi, Sander 2013 (HDBSCAN) — https://doi.org/10.1007/978-3-642-37456-2_14
- McInnes & Healy 2017 (accelerated HDBSCAN) — https://arxiv.org/abs/1705.07321
- hdbscan prediction tutorial — https://hdbscan.readthedocs.io/en/latest/prediction_tutorial.html
- Dhillon & Modha 2001 (spherical k-means) — https://doi.org/10.1023/A:1007612920971

### Selection under a budget
- Carbonell & Goldstein 1998 (MMR) — https://doi.org/10.1145/290941.291025
- Santos, Macdonald, Ounis 2010 (xQuAD) — https://doi.org/10.1145/1772690.1772780
- Dang & Croft 2012 (PM-2) — https://doi.org/10.1145/2348283.2348296
- Zuccon et al. 2012, "Top-k Retrieval Using Facility Location Analysis" — https://doi.org/10.1007/978-3-642-28997-2_26
- Sha et al., "Optimizing top-k retrieval: submodularity analysis and search strategies" — https://pure.ecnu.edu.cn/en/publications/optimizing-top-k-retrieval-submodularity-analysis-and-search-stra/
- Lin & Bilmes 2011 — https://aclanthology.org/P11-1052/ ; Lin & Bilmes 2010 — https://aclanthology.org/N10-1134/
- Nemhauser, Wolsey, Fisher 1978 — https://doi.org/10.1007/BF01588971
- Minoux 1978 (lazy greedy) — https://doi.org/10.1007/BFb0006528
- Chen, Zhang, Zhou 2018 (fast greedy MAP DPP) — https://arxiv.org/abs/1709.05135
- Pickett et al. 2024 (Dartboard) — https://arxiv.org/abs/2407.12101
- Gao, Deng, Zhang 2024 (VRSD) — https://arxiv.org/abs/2407.04573
- Li, Hu, Wan 2024 (SMART-RAG) — https://arxiv.org/abs/2409.13992
- Peng et al. 2025 (AdaGReS) — https://arxiv.org/abs/2512.25052
- Zhang, Jia, Zhu 2026 (GeoRAG) — https://arxiv.org/abs/2606.29328
- Sun et al. 2026 (ScalDPP) — https://arxiv.org/abs/2604.03240
- Wang et al. 2025, "Diversity Enhances an LLM's Performance in RAG and Long-context Task" — https://arxiv.org/abs/2502.09017
- Ross et al. 2026, "How retriever redundancy and diversity impact RAG effectiveness" — https://arxiv.org/abs/2608.13956
- Erkan & Radev 2004 (LexRank) — https://arxiv.org/abs/1109.2128
- Otterbacher, Erkan, Radev 2009 (Biased LexRank) — https://doi.org/10.1016/j.ipm.2008.06.004
- Zhu et al. 2007 (GRASSHOPPER) — https://aclanthology.org/N07-1013/
- Mei, Guo, Radev 2010 (DivRank) — https://doi.org/10.1145/1835804.1835931

### Trees and graph RAG
- Sarthi et al. 2024 (RAPTOR) — https://arxiv.org/abs/2401.18059 ; https://github.com/parthsarthi03/raptor
- Jayraj, Goyal, Goyal 2026 (NavTree) — https://arxiv.org/abs/2610.06902
- Edge et al. 2024 (GraphRAG) — https://arxiv.org/abs/2404.16130 ; https://github.com/microsoft/graphrag
- GraphRAG docs: methods — https://microsoft.github.io/graphrag/index/methods/ ; dataflow — https://microsoft.github.io/graphrag/index/default_dataflow/ ; config — https://microsoft.github.io/graphrag/config/yaml/
- LazyGraphRAG blog — https://www.microsoft.com/en-us/research/blog/lazygraphrag-setting-a-new-standard-for-quality-and-cost/
- Guo et al. 2024 (LightRAG) — https://arxiv.org/abs/2410.05779 ; https://github.com/HKUDS/LightRAG
- nano-graphrag — https://github.com/gusye1234/nano-graphrag
- Gutiérrez et al. 2024 (HippoRAG) — https://arxiv.org/abs/2405.14831 ; 2025 (HippoRAG 2) — https://arxiv.org/abs/2502.14802 ; https://github.com/OSU-NLP-Group/HippoRAG
- Huang, Zhang, Xiao 2025 (KET-RAG) — https://arxiv.org/abs/2502.09304
- Hu et al. 2024 (GRAG) — https://arxiv.org/abs/2405.16506
- He et al. 2024 (G-Retriever) — https://arxiv.org/abs/2402.07630
- Chen et al. 2025 (PathRAG) — https://arxiv.org/abs/2502.14902
- Zhuang et al. 2025 (LinearRAG) — https://arxiv.org/abs/2510.10114 ; https://github.com/DEEP-PolyU/LinearRAG
- Wang 2025 (SPRIG) — https://arxiv.org/abs/2602.23372
- Liu & Wei 2026 (NexusRAG) — https://arxiv.org/abs/2609.37661
- Yue, Qu, Gan 2026 (LiteSemRAG) — https://arxiv.org/abs/2604.16350
- NoLLMRAG (under review) — https://openreview.net/pdf/4b649c41d5b890df69d61e2d741ff34599431c36.pdf
- Bonifazi et al. 2026 (TIGRAG) — https://arxiv.org/abs/2606.30093
- Xiao, Tsang, Bai 2025 (TERAG) — https://arxiv.org/abs/2509.18667
- Prosvirnin, Kuznetsov, Jin 2026 (ContextRAG) — https://arxiv.org/abs/2605.19735
- Zhao et al. 2025 (E²GraphRAG) — https://arxiv.org/abs/2505.24226
- MacAvaney, Tonellotto, Macdonald 2022 (GAR) — https://arxiv.org/abs/2208.08942
- Kulkarni et al. 2023 (LADR) — https://arxiv.org/abs/2307.16779
- Han et al. 2025, "RAG vs. GraphRAG" — https://arxiv.org/abs/2502.11371
- Xiang et al. 2025, "When to use Graphs in RAG" — https://arxiv.org/abs/2506.05690
- Zhou et al. 2025, "In-depth Analysis of Graph-based RAG in a Unified Framework" — https://arxiv.org/abs/2503.04338

### Scientometrics and scientific-document embeddings
- Boyack & Klavans 2010 — https://doi.org/10.1002/asi.21419
- Boyack et al. 2011 — https://doi.org/10.1371/journal.pone.0018029
- Waltman et al. 2020 — https://doi.org/10.1162/qss_a_00035
- Boyack & Klavans 2020 — https://doi.org/10.1162/qss_a_00085
- Ahlgren et al. 2020 — https://doi.org/10.1162/qss_a_00027
- Ahlgren & Colliander 2009 — https://doi.org/10.1016/j.joi.2008.11.003
- Yu et al. 2017 — https://doi.org/10.1371/journal.pone.0187164
- Cohan et al. 2020 (SPECTER) — https://arxiv.org/abs/2004.07180
- Ostendorff et al. 2022 (SciNCL) — https://arxiv.org/abs/2202.06671
- Singh et al. 2023 (SciRepEval) — https://arxiv.org/abs/2211.13308
- Hubert & Arabie 1985 (ARI) — https://doi.org/10.1007/BF01908075
- Vinh, Epps, Bailey 2010 (AMI) — https://www.jmlr.org/papers/v11/vinh10a.html
- Rosenberg & Hirschberg 2007 (V-measure) — https://aclanthology.org/D07-1043/

### Evaluation
- BenchmarkQED — https://github.com/microsoft/benchmark-qed ; docs https://microsoft.github.io/benchmark-qed/ ; retrieval metrics https://microsoft.github.io/benchmark-qed/cli/retrieval_scores/ ; AutoE https://microsoft.github.io/benchmark-qed/cli/autoe/ ; blog https://www.microsoft.com/en-us/research/blog/benchmarkqed-automated-benchmarking-of-rag-systems/
- Zhai, Cohen, Lafferty 2003 (subtopic recall) — https://doi.org/10.1145/860435.860440
- Clarke et al. 2008 (α-nDCG) — https://doi.org/10.1145/1390334.1390446
- Agrawal et al. 2009 (intent-aware) — https://doi.org/10.1145/1498759.1498766
- Chapelle et al. 2009 (ERR) — https://doi.org/10.1145/1645953.1646033
- TREC 2009 Web track overview — https://trec.nist.gov/pubs/trec18/papers/WEB09.OVERVIEW.pdf
- Pradeep et al. 2024 (AutoNuggetizer) — https://arxiv.org/abs/2411.09607 ; 2025 — https://arxiv.org/abs/2504.15068
- Laban et al. 2024 (SummHay) — https://arxiv.org/abs/2407.01370
- Chen & Choi 2024 (BERDS) — https://arxiv.org/abs/2409.18110

### Rust crates (crates.io API, 2026-12-14)
`https://crates.io/crates/<name>` for: hnsw_rs, instant-distance, usearch, kiddo, arroy, rinnd-core, ann-search-rs,
linfa-nn, simsimd, rayon, wide, pulp, petgraph, rustworkx-core, graphrs, leiden-rs, rune-leiden, single-clustering,
fa-leiden-cd, clust-libreville-rs, graphina, infomap-rs, xgraph, rust-igraph, linfa-clustering, hdbscan, hdbscan-rs,
petal-clustering, kmeans, kentro, clustering, kodama, linfa-hierarchical, evoc, rankops, mmr-rerank, divsel,
mnem-graphrag. docs.rs pages checked: https://docs.rs/petgraph/latest/petgraph/algo/index.html ,
https://docs.rs/graphrs/latest/graphrs/algorithms/community/index.html ,
https://docs.rs/rustworkx-core/latest/rustworkx_core/all.html
