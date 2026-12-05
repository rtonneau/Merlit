// Types of citations.js: the citations between the papers of the base (port of dashboard/src/citations.rs).
// citations.js stays JavaScript for now (it is replaced later): these declarations describe its exports.

import type { Citations as PaperCitations } from '../../generated/api.js';
import type { FileMap } from './files.js';

/** An entry of a paper's `references.md`, with the DOI and title of its `references.bib` block. */
export interface ReferenceEntry {
  n: number;
  dois: string[];
  /** The entry's text, reduced to lowercase alphanumerics (`normaliseTitle`). */
  text: string;
  bibTitle: string | null;
}

/** A paper of the base with a card: its DOI (normalised) and title come from the card. */
export interface BasePaper {
  folder: string;
  key: string;
  doi: string | null;
  title: string;
}

// The shape of a paper's citations is generated from the Rust DTO (src/generated/api.d.ts).
export type { Citations as PaperCitations } from '../../generated/api.js';

/** Lowercase alphanumerics only. */
export function normaliseTitle(t: string): string;
/** A DOI in its comparison form: lowercase, without the resolver prefix or `doi:`. */
export function normaliseDoi(d: string): string;
/** Every DOI written in `s` (`10.NNNN/suffix`), normalised and without repeats. */
export function findDois(s: string): string[];
/** The entries of `references.md`, with the DOI and title of the matching `references.bib` block. */
export function parseEntries(md: string, bib: string | null): ReferenceEntry[];
/** The base papers an entry cites: those with a DOI found in the entry, else those whose title matches. */
export function matchEntry(e: ReferenceEntry, base: BasePaper[], ownFolder: string): BasePaper[];
/** Every paper of the base with a card, in folder order. */
export function basePapers(files: FileMap): BasePaper[];
/** The citations of one folder. */
export function forPaper(files: FileMap, base: BasePaper[], folder: string): PaperCitations;
