// Types of papers.js: the library listing and the paper view (port of the read side of dashboard/src/papers.rs).

import type { Library, Paper, Detail as PaperDetail, PageText } from '../../generated/api.js';
import type { FileMap } from './files.js';

/** A `Result` is `{ok: value}` or `{err: message}`. */
export type Result<T> = { ok: T } | { err: string };

// The shapes of `/api/papers` are generated from the Rust DTOs (src/generated/api.d.ts).
export type { Library, Paper, Detail as PaperDetail } from '../../generated/api.js';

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
export function getPaperPage(files: FileMap, folder: string, si: boolean, pageNo: number): PageText | null;
/** `GET /api/papers/<folder>/text[?si=true]` */
export function getPaperText(files: FileMap, folder: string, si: boolean): { si: boolean; file: string; text: string | null } | null;
