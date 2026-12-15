# Session: faster paper open from library

**Date:** 2026-12-12T14:07:26.736Z
**Status:** Grill phase complete
**Size:** Small

## Problem Statement

Opening a paper from the Library view of the Dashboard took about a second before it showed.

## Context & Constraints

- **Current behavior:** `GET /api/papers/{folder}` (`papers::detail`) rebuilt the "cited by" list on every request: it read every card and every reference list of the base, and normalised all base titles again for each of ~5,000 reference entries (~0.9–1 s on 98 papers; the text itself loads in 2 ms).
- **Pain point:** a noticeable delay on every paper open.
- **Dependencies:** "cited by" must stay correct when papers are added, removed or renamed, when a card's key, title or DOI changes, and when a reference list changes, including changes made by agents or by a OneDrive sync from another machine. The core stays free of file-system code.
- **Tech stack:** Rust (`merlit-core` citations and papers, the axum Dashboard server).

## Success Metrics

- Opening a paper after the first one takes well under 100 ms on the real base (measured: about 15 ms; first open 0.25 s).
- The detail answer is identical to the old server's (checked byte for byte).
- The cached graph is reused while nothing changes and rebuilt when a reference list or a paper is added (test `citegraph::tests::is_kept_until_a_file_it_reads_changes`).

## Architecture & Approach

1. Each base paper's title is normalised once (`BasePaper::norm_title`).
2. `merlit_core::citations::Graph` builds cites and cited-by of the whole base in one pass; `papers::detail_with` takes a graph.
3. The Dashboard keeps the graph (`dashboard/src/citegraph.rs`) with the modification time and size of every `card.md`, `assets/references.md` and `assets/references.bib`; a request that sees any change rebuilds it.

## Assumptions & Trade-offs

Chosen over computing "cited by" only at paper insertion (would go stale after card edits, reference fixes or OneDrive syncs) and over a generated file in the Data root (stale until rebuilt). Each open still stats ~300 files, which is cheap. The first open after start pays the full build.

## Open Questions

None.

## Notes

`cargo fmt --check` reports differences across nearly the whole repo, so formatting was left alone.
