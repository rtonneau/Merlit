// The Word service (crates/word), which also serves this page.
import type { ApiError, DocumentWork, WorkDetails } from '../generated/api.js';

/** `GET /api/health`. */
export interface Health {
  root: string | null;
  problem: string | null;
}

/** A work to cite. */
export interface Hit {
  key: string;
  source: 'paper' | 'listed';
  kind: string;
  authors: string | null;
  title: string | null;
  year: string | null;
  container: string | null;
  /** The details its type needs and it lacks. */
  missing: string[];
}

/** `GET /api/search`. */
export interface Hits {
  hits: Hit[];
  total: number;
  problems: string[];
}

/** A piece of text with one formatting. */
export interface Run {
  text: string;
  italic?: boolean;
  bold?: boolean;
  superscript?: boolean;
  small_caps?: boolean;
}

/** `POST /api/format`: one citation per citation sent, the bibliography, and the details of each work cited. */
export interface Formatted {
  citations: { runs: Run[]; keys: string[] }[];
  bibliography: { key: string; runs: Run[] }[];
  /** The lines of an entry after its first are indented. */
  hanging_indent: boolean;
  /** What of the base could not be read. */
  problems: string[];
  works: ({ key: string } & WorkDetails)[];
}

async function ask<T>(path: string, init?: RequestInit): Promise<T> {
  const res = await fetch(path, init);
  if (!res.ok) {
    const why = (await res.json().catch(() => null)) as ApiError | null;
    throw new Error(why?.error ?? `the Word service answered ${String(res.status)}`);
  }
  return (await res.json()) as T;
}

export const health = (): Promise<Health> => ask('/api/health');

export const search = (q: string): Promise<Hits> => ask(`/api/search?q=${encodeURIComponent(q)}`);

export const format = (style: string, citations: { items: DocumentWork[] }[]): Promise<Formatted> =>
  ask('/api/format', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ style, citations }) });
