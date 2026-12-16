// What the pane does with a document, without Word: the data of its citations, and how one is made. The format of
// the data is defined in Rust (crates/core/src/document_citation.rs). `wordAdapter.ts` is the document in Word,
// `fakeDocument.ts` the one of the tests.
import type { DocumentCitation, DocumentField, DocumentWork } from '../generated/api.js';
import type { Formatted, Hit, Run } from './service.js';

/** The first word of the code of our fields, after `ADDIN`. */
export const CITATION: DocumentField = 'MERLIT.CITE';
/** The newest format this Merlit reads, and the one it writes. The type is the version set in Rust. */
export const VERSION: DocumentCitation['version'] = 1;
/** shortcut: every document is in this style, until the user can choose one for each document (ticket 11). */
export const STYLE = 'apa';

/** The open document. Every change is whole: when one fails, the document is as before. */
export interface WordDocument {
  /** The data of the Merlit citations, in document order: a note counts where its mark is. */
  citations: () => Promise<string[]>;
  /** Put a citation at the cursor, in the text or in a note, after what is selected. */
  insert: (data: string, runs: Run[]) => Promise<void>;
}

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

/** What the pane says about the citations it leaves as they are. */
export function notices(data: string[]): string[] {
  const count = (state: Read['state']): number => data.filter((d) => readCitation(d).state === state).length;
  const of = (n: number): string => `${String(n)} ${n === 1 ? 'citation' : 'citations'} of this document`;
  const [newer, unreadable] = [count('newer'), count('unreadable')];
  const out: string[] = [];
  if (newer > 0) out.push(`Written by a newer version of Merlit and left unchanged: ${of(newer)}. Update Merlit to work with ${newer === 1 ? 'it' : 'them'}.`);
  if (unreadable > 0) out.push(`Data that Merlit cannot read, left unchanged: ${of(unreadable)}.`);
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

/** Put the chosen works at the cursor as one citation, formatted on its own. */
export async function insertCitation(
  doc: WordDocument,
  format: (style: string, citations: { items: DocumentWork[] }[]) => Promise<Formatted>,
  chosen: Chosen[],
): Promise<void> {
  const items = chosen.map(itemOf);
  const { citations, works } = await format(STYLE, [{ items }]);
  const written = citations.at(0);
  const text = written?.runs.map((r) => r.text).join('') ?? '';
  if (!written || !text.trim()) throw new Error('the style writes no text for this citation');
  const data: DocumentCitation = {
    version: VERSION,
    text,
    items: items.map((item, i) => {
      // the base may have the work under another key
      const work = works.find((w) => w.key === written.keys[i]);
      if (!work) throw new Error(`the Word service gave no details of ${item.key}`);
      return { ...item, key: work.key, work: { kind: work.kind, fields: work.fields } };
    }),
  };
  await doc.insert(JSON.stringify(data), written.runs);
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
