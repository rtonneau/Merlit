// What the References view works out from the data: the types of the form, the fields it shows, the
// body a save sends, the filter and the links. No fetch and no DOM here.

import type { ReferenceField, ReferenceImportEntry, ReferenceView } from '../generated/api.js';

/** A type of work the form offers: `kind` is the BibTeX type a new one gets. */
export interface RefType {
  name: string;
  kind: string;
  kinds: string[];
  required: string[];
}

// A copy of `TYPES` in crates/core/src/references.rs; test/references.test.ts fails when they differ.
export const TYPES: RefType[] = [
  { name: 'article', kind: 'article', kinds: ['article'], required: ['author', 'title', 'journal', 'year'] },
  { name: 'book', kind: 'book', kinds: ['book'], required: ['author', 'title', 'publisher', 'year'] },
  { name: 'chapter', kind: 'incollection', kinds: ['incollection', 'inbook'], required: ['author', 'title', 'booktitle', 'publisher', 'year'] },
  { name: 'thesis', kind: 'phdthesis', kinds: ['phdthesis', 'mastersthesis'], required: ['author', 'title', 'school', 'year'] },
  { name: 'report', kind: 'techreport', kinds: ['techreport'], required: ['author', 'title', 'institution', 'year'] },
  { name: 'web page', kind: 'misc', kinds: ['misc'], required: ['title', 'url', 'year'] },
];

/** Details a form offers besides the ones its type needs. */
const OPTIONAL = ['doi', 'url', 'pages', 'volume', 'number'];

export const typeOf = (kind: string): RefType | undefined => TYPES.find((t) => t.kinds.includes(kind));

/** The names of the form's fields: the type's details, the optional ones, then any other the reference has. */
export function formFields(kind: string, present: string[]): string[] {
  const names = [...(typeOf(kind)?.required ?? []), ...OPTIONAL, ...present];
  return names.filter((n, i) => names.indexOf(n) === i);
}

export type Values = Record<string, string>;

export const valuesOf = (fields: ReferenceField[]): Values => Object.fromEntries(fields.map((f) => [f.name, f.value]));

/** The fields a save sends: those of the form that are filled, in the form's order. */
export function fieldsOf(kind: string, values: Values): ReferenceField[] {
  return formFields(kind, Object.keys(values))
    .map((name) => ({ name, value: (values[name] ?? '').trim() }))
    .filter((f) => f.value !== '');
}

/** The text a reference is searched in: its key and the values of its fields. */
export function matches(r: ReferenceView, text: string): boolean {
  const words = text.toLowerCase().split(/\s+/).filter(Boolean);
  const hay = [r.key, ...r.fields.map((f) => f.value)].join(' ').toLowerCase();
  return words.every((w) => hay.includes(w));
}

const field = (r: ReferenceView, name: string) => r.fields.find((f) => f.name === name)?.value ?? '';

/** One line for the list: authors, year and title. */
export const summary = (r: ReferenceView) => ({ authors: field(r, 'author'), year: field(r, 'year'), title: field(r, 'title') });

/** Largest file to import (`IMPORT_FILE_MAX` in dashboard/src/references.rs). */
export const IMPORT_FILE_MAX = 5 * 1024 * 1024;

/**
 * What an entry of a file to import is: new; the work of one already there (same DOI), which is never
 * imported; or likely one (same title and year), for the user to tick.
 */
export function importState(e: ReferenceImportEntry): 'new' | 'duplicate' | 'likely' {
  const same = e.duplicate ?? e.twin;
  if (!same) return 'new';
  return same.same_doi ? 'duplicate' : 'likely';
}

/** The work an entry already is, in words; empty for a new one. */
export function importNote(e: ReferenceImportEntry): string {
  const what = (e.duplicate ?? e.twin)?.same_doi ? 'same DOI as ' : 'same title and year as ';
  if (e.duplicate) return what + (e.duplicate.paper ? 'the paper ' + e.duplicate.paper : 'the listed reference ' + e.duplicate.key);
  return e.twin ? `${what}line ${String(e.twin.line)} of this file` : '';
}

/**
 * The ticks of a preview, one per entry. First, the new entries; after the base changed (`before`), the
 * user's ticks, without the entries that are no longer what the user saw when ticking them.
 */
export function importTicks(now: ReferenceImportEntry[], before?: { entries: ReferenceImportEntry[]; ticks: boolean[] }): boolean[] {
  return now.map((e, i) => {
    const state = importState(e);
    return before ? before.ticks[i] && (state === 'new' || (state === 'likely' && importState(before.entries[i]) === 'likely')) : state === 'new';
  });
}

/** The ticked entries as the import sends them. */
export const importBody = (entries: ReferenceImportEntry[], ticks: boolean[]) =>
  entries
    .filter((_, i) => ticks[i])
    .map((e) => ({ kind: e.reference.kind, fields: e.reference.fields, accept_likely: importState(e) === 'likely' }));

/** The address to link to for a url a reference holds: only http(s), never another scheme. */
export function safeHref(url: string): string | null {
  try {
    const u = new URL(url.trim());
    return u.protocol === 'https:' || u.protocol === 'http:' ? u.href : null;
  } catch {
    return null;
  }
}

/** The link of a DOI: its text may be a bare DOI or a doi.org address; null when it makes no http(s) link. */
export function doiHref(doi: string): string | null {
  const d = doi.trim();
  if (/^https?:\/\//i.test(d)) return safeHref(d);
  return d.startsWith('10.') ? safeHref('https://doi.org/' + encodeURI(d)) : null;
}
