// The Word service (crates/word), which also serves this page.
import type { ApiError, DocumentWork, Look, WorkDetails } from '../generated/api.js';

/** `GET /api/health`. */
export interface Health {
  root: string | null;
  problem: string | null;
}

/** A work to cite. */
export interface Hit {
  key: string;
  /** `document`: this base does not have it, the details are the document's. */
  source: 'paper' | 'listed' | 'document';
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
export type Run = { text: string } & Partial<Record<Look, boolean>>;

/** A style to choose. */
export interface StyleInfo {
  id: string;
  name: string;
  credit: string;
  bundled: boolean;
}

/** `GET /api/styles`; `unusable`: the files in the folder of the styles that Merlit cannot use. */
export interface Styles {
  styles: StyleInfo[];
  unusable: { file: string; why: string }[];
}

/** `POST /api/format`: one citation per citation sent, the bibliography, and the details of each work cited. */
export interface Formatted {
  citations: { runs: Run[]; keys: string[] }[];
  bibliography: { key: string; runs: Run[] }[];
  /** The lines of an entry after its first are indented. */
  hanging_indent: boolean;
  /** What of the base could not be read. */
  problems: string[];
  works: ({ key: string; shown: Hit } & WorkDetails)[];
}

/** Largest document that is converted: `FILE_MAX` in crates/word/src/docx.rs. */
export const DOCUMENT_MAX = 100 * 1024 * 1024;

/** `POST /api/convert/preview`: what the conversion of an EndNote document would do. */
export interface Preview {
  /** To confirm it with. */
  id: string;
  converted: number;
  /** `title`: as the document has it. `same_doi`: else the same title and year. */
  matched: { key: string; title: string; paper: boolean; same_doi: boolean }[];
  /** `fields`: every detail that will be added. */
  to_add: { key: string; kind: string; fields: [string, string][]; missing: string[] }[];
  left: { text: string; place: string; why: string }[];
  /** The texts that the first update asks about. */
  asks: string[];
  list_kept: string | null;
  problems: string[];
}

/** A refusal of the service; `likely`: the base seems to have the work, and the user may add it all the same. */
export class Refused extends Error {
  constructor(
    why: string,
    readonly likely: boolean,
  ) {
    super(why);
  }
}

async function ask<T>(path: string, init?: RequestInit): Promise<T> {
  const res = await fetch(path, init);
  if (!res.ok) {
    const why = (await res.json().catch(() => null)) as (ApiError & { likely?: boolean }) | null;
    throw new Refused(why?.error ?? `the Word service answered ${String(res.status)}`, why?.likely === true);
  }
  return (await res.json()) as T;
}

export const health = (): Promise<Health> => ask('/api/health');

export const search = (q: string): Promise<Hits> => ask(`/api/search?q=${encodeURIComponent(q)}`);

const send = <T>(path: string, value: unknown): Promise<T> => ask(path, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(value) });

export const format = (style: string, citations: { items: DocumentWork[] }[]): Promise<Formatted> => send('/api/format', { style, citations });

export const styles = (): Promise<Styles> => ask('/api/styles');

/** Keep a CSL file of the user in the library. */
export const addStyle = (file: File): Promise<StyleInfo> => ask(`/api/styles?file=${encodeURIComponent(file.name)}`, { method: 'POST', body: file });

export const previewConversion = (file: Blob): Promise<Preview> => ask('/api/convert/preview', { method: 'POST', body: file });

/** Add the works of a preview to the Listed references and give the converted copy, in base64. */
export const makeCopy = (file: Blob, preview: string): Promise<{ document: string }> => ask(`/api/convert?preview=${encodeURIComponent(preview)}`, { method: 'POST', body: file });

/** Show a work of the library in the Merlit window, which is started if needed. */
export const openWork = (key: string): Promise<null> => send('/api/open', { key });

/** Add a work that only the document has to the Listed references. */
export const addWork = (key: string, { kind, fields }: WorkDetails, accept_likely: boolean): Promise<string> => send('/api/references', { key, work: { kind, fields }, accept_likely });
