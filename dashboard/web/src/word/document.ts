// What the pane does with a document, without Word: the data of its citations, and how one is made. The format of
// the data is defined in Rust (crates/core/src/document_citation.rs). `wordAdapter.ts` is the document in Word,
// `fakeDocument.ts` the one of the tests.
import type { DocumentCitation, DocumentField, DocumentWork } from '../generated/api.js';
import type { Formatted, Hit, Run } from './service.js';

/** The first word of the code of our fields, after `ADDIN`. */
export const CITATION: DocumentField = 'MERLIT.CITE';
/** The newest format this Merlit reads, and the one it writes. The type is the version set in Rust. */
export const VERSION: DocumentCitation['version'] = 1;
/** The tag of the content control that holds the bibliography, one paragraph per work. */
export const BIBLIOGRAPHY = 'MERLIT.BIBLIOGRAPHY';
/** shortcut: every document is in this style, until the user can choose one for each document (ticket 11). */
export const STYLE = 'apa';

/** What the document holds of Merlit. */
export interface DocumentState {
  /** The citations in document order: a note counts where its mark is. `text`: what is visible, empty when the user
   * deleted it with track changes on. */
  citations: { data: string; text: string }[];
  /** The text of each paragraph of each bibliography: one bibliography, unless the user copied it. */
  bibliographies: string[][];
  /** Track changes is on. */
  tracked: boolean;
}

/** The formatted text of a bibliography, one line per work. */
export type Lines = Run[][];

export interface Changes {
  /** For each citation read, what becomes of it; null: nothing. `runs` null: its visible text stays. */
  citations: ({ data: string; runs: Run[] | null } | null)[];
  /** The text of every bibliography; null: nothing changes. */
  bibliography: Lines | null;
  /** A bibliography to make below the paragraph of the cursor. */
  added: { lines: Lines; hanging: boolean } | null;
}

/** The open document. Every change is whole: when one fails, the document is as before. */
export interface WordDocument {
  read: () => Promise<DocumentState>;
  /** Write all changes at once, without marking them as tracked changes. False, and nothing written: the document is
   * no longer as `seen`. */
  write: (seen: DocumentState, changes: Changes) => Promise<boolean>;
  /** Put a citation at the cursor, in the text or in a note, after what is selected. */
  insert: (data: string, runs: Run[]) => Promise<void>;
}

export const textOf = (runs: Run[]): string => runs.map((r) => r.text).join('');

/** Is this the code of a Merlit citation? The fields of other tools are never touched. */
export function isCitation(code: string): boolean {
  const [kind, name] = code.trim().split(/\s+/);
  return kind.toUpperCase() === 'ADDIN' && name === CITATION;
}

export type Read = { state: 'read'; citation: DocumentCitation } | { state: 'newer' } | { state: 'unreadable' };

/** The data of a citation. `newer`: a newer Merlit wrote it, so this one leaves it as it is, as it does with data it
 * cannot read. */
export function readCitation(data: string): Read {
  let value: unknown;
  try {
    value = JSON.parse(data);
  } catch {
    return { state: 'unreadable' };
  }
  if (!isRecord(value)) return { state: 'unreadable' };
  const { version, text, items } = value;
  if (typeof version === 'number' && version > VERSION) return { state: 'newer' };
  const whole = version === VERSION && typeof text === 'string' && Array.isArray(items) && items.length > 0 && items.every(isWork);
  return whole ? { state: 'read', citation: value as unknown as DocumentCitation } : { state: 'unreadable' };
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function isWork(value: unknown): boolean {
  if (!isRecord(value) || typeof value.key !== 'string' || !isRecord(value.work)) return false;
  const { kind, fields } = value.work;
  const texts = [value.page, value.prefix, value.suffix].every((t) => t === undefined || typeof t === 'string');
  return texts && typeof kind === 'string' && isRecord(fields) && Object.values(fields).every((f) => typeof f === 'string');
}

const citationsOf = (n: number): string => `${String(n)} ${n === 1 ? 'citation' : 'citations'} of this document`;

/** What the pane says about what it leaves as it is. */
export function notices({ citations, bibliographies }: DocumentState): string[] {
  const read = citations.filter((c) => c.text !== '').map((c) => ({ text: c.text, ...readCitation(c.data) }));
  const count = (state: Read['state']): number => read.filter((r) => r.state === state).length;
  const [newer, unreadable] = [count('newer'), count('unreadable')];
  const byHand = read.filter((r) => r.state === 'read' && r.citation.text !== r.text).length;
  const out: string[] = [];
  if (newer > 0) out.push(`Written by a newer version of Merlit and left unchanged: ${citationsOf(newer)}. Update Merlit to work with ${newer === 1 ? 'it' : 'them'}.`);
  if (unreadable > 0) out.push(`Data that Merlit cannot read, left unchanged: ${citationsOf(unreadable)}.`);
  if (byHand > 0) out.push(`Text changed by hand, left unchanged: ${citationsOf(byHand)}.`);
  if (bibliographies.length > 1) out.push(`This document has ${String(bibliographies.length)} copies of its bibliography. Delete those you do not need.`);
  return out;
}

/** A work chosen in the pane, with what the user typed for it. */
export interface Chosen {
  hit: Hit;
  page: string;
  prefix: string;
  suffix: string;
  hideAuthor: boolean;
}

/** Which details the type of a work needs and it lacks; null: none. */
export function missingText(hit: Hit): string | null {
  return hit.missing.length === 0 ? null : `Missing: ${hit.missing.join(', ')}. You can still insert it.`;
}

function itemOf(c: Chosen): DocumentWork {
  const typed = (name: 'page' | 'prefix' | 'suffix'): Partial<DocumentWork> => (c[name].trim() ? { [name]: c[name].trim() } : {});
  return { key: c.hit.key, ...typed('page'), ...typed('prefix'), ...typed('suffix'), hide_author: c.hideAuthor };
}

export type Format = (style: string, citations: { items: DocumentWork[] }[]) => Promise<Formatted>;

/** Citation `i` of a formatted document as it goes into a document; `old`: what it holds now. */
export function written(old: { items: DocumentWork[] }, { citations, works }: Formatted, i: number): { data: string; text: string; runs: Run[] } {
  const made = citations.at(i);
  const text = textOf(made?.runs ?? []);
  if (!made || !text.trim()) throw new Error(`the style writes no text for the citation of ${old.items.map((item) => item.key).join(', ')}`);
  const data: DocumentCitation = {
    ...old,
    version: VERSION,
    text,
    items: old.items.map((item, n) => {
      // the base may have the work under another key
      const work = works.find((w) => w.key === made.keys[n]);
      if (!work) throw new Error(`the Word service gave no details of ${item.key}`);
      return { ...item, key: work.key, work: { kind: work.kind, fields: work.fields } };
    }),
  };
  return { data: JSON.stringify(data), text, runs: made.runs };
}

/** Put the chosen works at the cursor as one citation, formatted on its own. */
export async function insertCitation(doc: WordDocument, format: Format, chosen: Chosen[]): Promise<void> {
  const items = chosen.map(itemOf);
  const { data, runs } = written({ items }, await format(STYLE, [{ items }]), 0);
  await doc.insert(data, runs);
}

/** One list in document order from two that are. `before` tells, for each pair, whether the first stands before the
 * second: many pairs at once, since Word answers a batch as fast as one question. */
export async function merged<T>(list: T[], more: T[], before: (pairs: [T, T][]) => Promise<boolean[]>): Promise<T[]> {
  const ranges = more.map((item) => ({ item, from: 0, to: list.length }));
  for (;;) {
    const open = ranges.filter((r) => r.from < r.to).map((range) => ({ range, middle: (range.from + range.to) >> 1 }));
    if (open.length === 0) break;
    const answers = await before(open.map(({ range, middle }) => [range.item, list[middle]]));
    open.forEach(({ range, middle }, i) => {
      if (answers[i]) range.to = middle;
      else range.from = middle + 1;
    });
  }
  const at = (i: number): T[] => ranges.filter((r) => r.from === i).map((r) => r.item);
  return [...list.flatMap((item, i) => [...at(i), item]), ...at(list.length)];
}
