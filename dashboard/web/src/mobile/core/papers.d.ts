// Types of papers.js: the library listing and the paper view (port of the read side of dashboard/src/papers.rs).

import type { PaperCitations } from './citations.js';
import type { FileMap } from './files.js';

/** A `Result` is `{ok: value}` or `{err: message}`. */
export type Result<T> = { ok: T } | { err: string };

/** One paper, from the frontmatter of its card. */
export interface Paper {
  folder: string;
  key: string;
  title: string;
  year: number | null;
  tags: string[];
  authors: string[];
  added: string | null;
}

/** `GET /api/papers` */
export interface Library {
  papers: Paper[];
  errors: { folder: string; error: string }[];
}

/** One paper for the paper view. */
export interface PaperDetail {
  paper: Paper;
  card: string;
  lite_file: string | null;
  pages: number[];
  si_file: string | null;
  si_pages: number[];
  references: string | null;
  citations: PaperCitations;
}

/** Build a `Paper` from a card's text, or say why it cannot be. */
export function parseCard(folder: string, doc: string): Result<Paper>;
/** Scan `papers/*\/card.md`: a card that cannot be parsed goes to `errors`. */
export function scan(files: FileMap): Library;
/** The supplement text of a folder (its repo-relative path), when it exists. */
export function siPath(files: FileMap, folder: string): string | null;
/** One paper for the paper view: null when the folder is not a plain name or has no card. */
export function detail(files: FileMap, folder: string): Result<PaperDetail> | null;
/** The text of one page of the main text (or of the supplement); null when missing. */
export function page(files: FileMap, folder: string, si: boolean, pageNo: number): string | null;
/** The whole main text (or supplement) of a paper: `[file name, body]`; null when missing. */
export function fullText(files: FileMap, folder: string, si: boolean): [string, string | null] | null;
/** A file directly under `papers/<folder>/assets/`: its path in the map; null when it is not there. */
export function assetPath(files: FileMap, folder: string, file: string): string | null;
/** `GET /api/papers/<folder>`: the Detail, or `{error}` for an unreadable card (a 422); null is a 404. */
export function getPaper(files: FileMap, folder: string): PaperDetail | { error: string } | null;
/** `GET /api/papers/<folder>/page?page=N[&si=true]` */
export function getPaperPage(files: FileMap, folder: string, si: boolean, pageNo: number): { page: number; si: boolean; text: string } | null;
/** `GET /api/papers/<folder>/text[?si=true]` */
export function getPaperText(files: FileMap, folder: string, si: boolean): { si: boolean; file: string; text: string | null } | null;
