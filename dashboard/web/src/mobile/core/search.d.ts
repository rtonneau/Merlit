// Types of search.js: the in-memory full-text index and the `/api/search` logic (port of dashboard/src/search.rs).

import type { FileMap } from './files.js';

export type SearchKind = 'card' | 'si' | 'lite' | 'note';

/** One indexed file. */
export interface SearchDoc {
  kind: SearchKind;
  paper: string | null;
  text: string;
  /** `[offset, page]` of each page marker. */
  markers: [number, number][];
  key: Uint32Array;
  spanStart: Uint32Array;
  spanEnd: Uint32Array;
  math: [number, number][];
}

/** The index of the base, ordered by path. */
export interface SearchIndex {
  docs: Map<string, SearchDoc>;
}

export interface SearchHit {
  file: string;
  paper: string | null;
  kind: SearchKind;
  page: number | null;
  offset: number;
  before: string;
  matched: string;
  after: string;
}

/** The body of `GET /api/search`. */
export interface SearchResult {
  query: string;
  total: number;
  indexed_files: number;
  hits: SearchHit[];
}

export const SEARCH_LIMIT: number;
export const SEARCH_LIMIT_MAX: number;
/** What a path relative to the root is in the index, if anything: `[kind, paper]`. */
export function classify(rel: string): [SearchKind, string | null] | null;
/** Index every file of the base in the file map. */
export function buildIndex(files: FileMap): SearchIndex;
export function fileCount(index: SearchIndex): number;
/** Plain-text, case-insensitive search. `limit` caps the hits returned, not `total`. */
export function search(index: SearchIndex, q: string, limit?: number): SearchResult;
