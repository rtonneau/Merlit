// Types of authors.js: the authors of the base (port of dashboard/src/authors.rs, read side).

import type { FileMap } from './files.js';
import type { Result } from './papers.js';

/** The details of one author in `authors.toml`: every field, "" when absent. */
export type AuthorDetails = Record<string, string>;

/** One author of `GET /api/authors`. */
export interface AuthorInfo {
  name: string;
  full_name: string | null;
  orcid: string | null;
  orcid_source: string | null;
  affiliation: string | null;
  affiliation_source: string | null;
  email: string | null;
  used: boolean;
  count: number;
  papers: { key: string; folder: string }[];
}

/** A card author as the database stores it: trimmed, inner white space collapsed. */
export function normalise(name: string): string;
/** Surname for comparing: diacritics, case, braces, spaces and punctuation ignored. */
export function fold(text: string): string;
export function isInitials(token: string): boolean;
/** 'da Silva G.' -> 'da Silva': the card name without its trailing initials. */
export function cardSurname(name: string): string;
/** `[surname, 'Surname, Given' as in the bib]` of a bib author value. */
export function bibAuthors(raw: string): [string, string][];
/** `Map{bib key -> raw author value}` of a BibTeX text. */
export function bibAuthorFields(text: string): Map<string, string>;
/** `[key, folder, [[name, full name or null]]]` for every card whose `authors` is a list, sorted by key. */
export function cardAuthors(files: FileMap): [string, string, [string, string | null][]][];
export const FIELDS: string[];
export function parseDetails(text: string): Result<Map<string, AuthorDetails>>;
/** The entries of authors.toml; empty when the file is missing or malformed. */
export function loadDetails(files: FileMap): Map<string, AuthorDetails>;
/** Every author of the base, sorted by name. */
export function list(files: FileMap): AuthorInfo[];
/** `GET /api/authors` */
export function getAuthors(files: FileMap): { authors: AuthorInfo[] };
