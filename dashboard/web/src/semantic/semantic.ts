// The Semantic view's pure parts: the requests it sends and the rows it shows.
// The server side is `GET /api/semantic` and `GET /api/related` (crates/server).

import type { PaperHit, RelatedResult, SemanticResult } from '../generated/api.js';

/** Most passages shown under a paper. */
export const PASSAGES_MAX = 3;
/** Most papers asked for. */
export const LIMIT = 10;

/** `GET /api/semantic` for a query; `hybrid` adds the BM25 term ranking, `rerank` the cross-encoder. */
export function semanticUrl(query: string, hybrid: boolean, limit: number = LIMIT, rerank = true): string {
  return `/api/semantic?q=${encodeURIComponent(query.trim())}&hybrid=${hybrid ? '1' : '0'}&rerank=${rerank ? '1' : '0'}&limit=${String(limit)}`;
}

/** `GET /api/related` for a paper key. */
export function relatedUrl(key: string, limit: number = LIMIT): string {
  return `/api/related?key=${encodeURIComponent(key.trim())}&limit=${String(limit)}`;
}

/** One passage line: where it is and how close. */
export interface PassageRow {
  /** "p. 7" or "SI p. 7". */
  where: string;
  page: number;
  si: boolean;
  /** Similarity to 2 decimals. */
  similarity: string;
  text: string;
}

/** One paper of the grouped results. */
export interface PaperRow {
  key: string;
  folder: string;
  title: string;
  score: string;
  /** The Card similarity to 2 decimals, or null for a paper found by its text only. */
  card: string | null;
  passages: PassageRow[];
}

const two = (x: number): string => x.toFixed(2);

/** The results grouped by paper: up to `PASSAGES_MAX` passages each, best first as the server sent them. */
export function groupResults(result: SemanticResult): PaperRow[] {
  return result.papers.map((p: PaperHit) => ({
    key: p.key,
    folder: p.folder,
    title: p.title,
    score: p.score.toFixed(4),
    card: p.card_similarity === null ? null : two(p.card_similarity),
    passages: p.passages.slice(0, PASSAGES_MAX).map((x) => ({
      where: (x.source === 'si' ? 'SI p. ' : 'p. ') + String(x.page),
      page: x.page,
      si: x.source === 'si',
      similarity: two(x.similarity),
      text: x.text,
    })),
  }));
}

/** One line of a Related papers list. */
export interface RelatedRow {
  key: string;
  folder: string;
  title: string;
  similarity: string;
}

export function relatedRows(result: RelatedResult): RelatedRow[] {
  return result.papers.map((p) => ({ key: p.key, folder: p.folder, title: p.title, similarity: two(p.similarity) }));
}

/** The text shown for a failed request: the server's `error`, else the HTTP status. */
export async function failureText(r: { status: number; json(): Promise<unknown> }): Promise<string> {
  const body = (await r.json().catch(() => null)) as { error?: string } | null;
  return body?.error ?? 'HTTP ' + String(r.status);
}
