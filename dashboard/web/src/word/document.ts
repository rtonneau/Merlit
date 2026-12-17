// What the pane does with a document, without Word: the data of its citations, and how one is made. The format of
// the data is defined in Rust (crates/core/src/document_citation.rs). `wordAdapter.ts` is the document in Word,
// `fakeDocument.ts` the one of the tests.
import type { DocumentCitation, DocumentField, DocumentWork, Look } from '../generated/api.js';
import type { Formatted, Hit, Run } from './service.js';

/** The first word of the code of our fields, after `ADDIN`. */
export const CITATION: DocumentField = 'MERLIT.CITE';
/** The newest format this Merlit reads, and the one it writes. The type is the version set in Rust. */
export const VERSION: DocumentCitation['version'] = 1;
/** The tag of the content control that holds the bibliography, one paragraph per work. */
export const BIBLIOGRAPHY = 'MERLIT.BIBLIOGRAPHY';
/** The name of our settings in the document. */
export const SETTINGS = 'MERLIT.DOCUMENT';
/** The style of a document that names none, unless the user chose another one last. */
export const DEFAULT_STYLE = 'apa';

/** What the user set for this document. It is kept in the document. */
export interface Settings {
  /** The id of the style; null: none is chosen yet. Anybody can have written the document: this may be any text. */
  style: string | null;
  /** Update the document after each insert and edit. */
  automatic: boolean;
  /** Of the bibliography, the lines whose whole text the style gives a formatting, and which. */
  lines: [string, Look[]][];
}

/** What the document holds of Merlit. */
export interface DocumentState {
  /** The citations in document order: a note counts where its mark is. `text`: what is visible, empty when the user
   * deleted it with track changes on. */
  citations: { data: string; text: string }[];
  /** The citations with nothing between them and the one before. */
  touching: number[];
  /** The text of each paragraph of each bibliography: one bibliography, unless the user copied it. */
  bibliographies: string[][];
  /** Track changes is on. */
  tracked: boolean;
  settings: Settings;
}

/** The formatted text of a bibliography, one line per work. */
export type Lines = Run[][];

export interface Changes {
  /** For each citation read, what becomes of it; null: nothing. `runs` null: its visible text stays. `look`: what the
   * style made of the whole text that goes; any other formatting of the whole text is the user's and stays. */
  citations: ({ data: string; runs: Run[] | null; look: Look[] } | null)[];
  /** The citations to take out: their works are in the one before. */
  gone?: number[];
  /** The text of every bibliography; null: nothing changes. `looks`: the lines of now that the style formatted whole.
   * `anew`: also the lines whose text stays, for a formatting of their own. `hanging`: null: as it is. */
  bibliography: { lines: Lines; looks: Settings['lines']; anew: boolean; hanging: boolean | null } | null;
  /** A bibliography to make below the paragraph of the cursor. */
  added: { lines: Lines; hanging: boolean } | null;
  settings: Settings | null;
}

/** The citation at the cursor, among those of the document as it was then. */
export interface Place {
  seen: DocumentState['citations'];
  index: number;
}

/** The citation that the cursor touches. */
export interface Beside extends Place {
  /** The cursor is right before it, not in it or behind it. */
  before: boolean;
}

/** The open document. Every change is whole: when one fails, the document is as before. */
export interface WordDocument {
  read: () => Promise<DocumentState>;
  /** Write all changes at once, without marking them as tracked changes. False, and nothing written: the document is
   * no longer as `seen`. */
  write: (seen: DocumentState, changes: Changes) => Promise<boolean>;
  /** Put a citation at the cursor, in the text or in a note, after what is selected. */
  insert: (data: string, runs: Run[]) => Promise<void>;
  /** Keep these settings in the document. */
  configure: (change: Partial<Settings>) => Promise<void>;
  /** The citation that the cursor is in. */
  atCursor: () => Promise<Place | null>;
  /** The citation that a new one would touch: the cursor is in it, or there is nothing between them. */
  beside: () => Promise<Beside | null>;
  /** Call `moved` each time the cursor moved. */
  watch: (moved: () => void) => void;
  /** The document as Word would save it now, as a Word file. */
  file: () => Promise<Blob>;
  /** Open a Word file, in base64, as a new document that is not saved. */
  openCopy: (file: string) => Promise<void>;
}

export const textOf = (runs: Run[]): string => runs.map((r) => r.text).join('');

export const LOOKS: Look[] = ['italic', 'bold', 'superscript', 'small_caps'];

/** What a style makes of a whole text. */
export const lookOf = (runs: Run[]): Look[] => LOOKS.filter((name) => runs.length > 0 && runs.every((r) => r[name] === true));

const isLooks = (value: unknown): value is Look[] => Array.isArray(value) && value.every((v) => (LOOKS as unknown[]).includes(v));

/** The settings found in a document; what is not as Merlit writes it counts as not set. */
export function readSettings(value: unknown): Settings {
  const given = isRecord(value) ? value : {};
  const isLine = (v: unknown): v is [string, Look[]] => Array.isArray(v) && v.length === 2 && typeof v[0] === 'string' && isLooks(v[1]);
  return {
    style: typeof given.style === 'string' ? given.style : null,
    automatic: given.automatic !== false,
    lines: Array.isArray(given.lines) ? given.lines.filter(isLine) : [],
  };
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
  const { version, text, look = [], user_look = [], kept, items } = value;
  if (typeof version === 'number' && version > VERSION) return { state: 'newer' };
  const ours = isLooks(look) && isLooks(user_look) && (kept === undefined || typeof kept === 'string');
  const whole = version === VERSION && typeof text === 'string' && ours && Array.isArray(items) && items.length > 0 && items.every(isWork);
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
export function notices({ citations, bibliographies, settings }: DocumentState): string[] {
  const read = citations.filter((c) => c.text !== '').map((c) => ({ text: c.text, ...readCitation(c.data) }));
  const count = (state: Read['state']): number => read.filter((r) => r.state === state).length;
  const [newer, unreadable] = [count('newer'), count('unreadable')];
  const byHand = read.filter((r) => r.state === 'read' && r.citation.text !== r.text && r.citation.kept !== r.text).length;
  const kept = read.filter((r) => r.state === 'read' && r.citation.text !== r.text && r.citation.kept === r.text).length;
  const out: string[] = [];
  if (newer > 0) out.push(`Written by a newer version of Merlit and left unchanged: ${citationsOf(newer)}. Update Merlit to work with ${newer === 1 ? 'it' : 'them'}.`);
  if (unreadable > 0) out.push(`Data that Merlit cannot read, left unchanged: ${citationsOf(unreadable)}.`);
  // every other way to get a citation names the style of the document
  if (settings.style === null && read.length > 0 && newer + unreadable === 0) {
    out.push('The citations and the bibliography look as they did before Merlit converted them. Choose the style of this document below if it is not the one you want, then click Update.');
  }
  if (byHand > 0) out.push(`Text changed by hand: ${citationsOf(byHand)}. Update asks what to do with ${byHand === 1 ? 'it' : 'them'}.`);
  if (kept > 0) out.push(`Your own text is kept in ${citationsOf(kept)}: Merlit does not renumber or reformat ${kept === 1 ? 'it' : 'them'}. To change that, put the cursor in the citation and save it here.`);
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
  /** Of a work that the document cites: its key and details there. */
  held?: Pick<DocumentWork, 'key' | 'work'>;
}

/** Which details the type of a work needs and it lacks; null: none. */
export function missingText(hit: Hit): string | null {
  return hit.missing.length === 0 ? null : `Missing: ${hit.missing.join(', ')}. You can still insert it.`;
}

/** The works of a citation of the document, to change them in the pane. `shown`: what the service says of each. */
export function chosenFrom({ items }: DocumentCitation, shown: (Hit | undefined)[]): Chosen[] {
  return items.map(({ key, work, page = '', prefix = '', suffix = '', hide_author }, i) => {
    const field = (name: string): string | null => work?.fields[name]?.replace(/[{}]/g, '') ?? null;
    const own: Hit = { key, source: 'document', kind: work?.kind ?? '', authors: field('author'), title: field('title'), year: field('year'), container: field('journal'), missing: [] };
    return { hit: shown[i] ?? own, page, prefix, suffix, hideAuthor: hide_author === true, held: { key, work } };
  });
}

export function itemOf(c: Chosen): DocumentWork {
  const typed = (name: 'page' | 'prefix' | 'suffix'): Partial<DocumentWork> => (c[name].trim() ? { [name]: c[name].trim() } : {});
  return { key: c.hit.key, ...c.held, ...typed('page'), ...typed('prefix'), ...typed('suffix'), hide_author: c.hideAuthor };
}

/** The works of the citation beside the cursor with the chosen ones, each once: what the user typed for one that is
 * there already goes to it. `added`: something is new. Null: that citation stays as it is, and the works need one of
 * their own. */
export function joined({ seen, index, before }: Beside, chosen: Chosen[]): { items: DocumentWork[]; added: boolean } | null {
  const held = seen[index];
  const read = readCitation(held.data);
  // a text changed by hand is the user's
  if (read.state !== 'read' || read.citation.text !== held.text) return null;
  // beside one that cannot be read no citation can be changed, only inserted
  if (seen.some((c) => c.text !== '' && readCitation(c.data).state !== 'read')) return null;
  const items = [...read.citation.items];
  const more: DocumentWork[] = [];
  let added = false;
  for (const work of chosen) {
    const item = itemOf(work);
    const at = items.findIndex((i) => i.key === item.key);
    if (at < 0) more.push(item);
    else if (item.page || item.prefix || item.suffix || item.hide_author) items[at] = { ...items[at], ...item, hide_author: item.hide_author || items[at].hide_author };
    else continue;
    added = true;
  }
  return { items: before ? [...more, ...items] : [...items, ...more], added };
}

export type Format = (style: string, citations: { items: DocumentWork[] }[]) => Promise<Formatted>;

/** Citation `i` of a formatted document as it goes into a document; `old`: what it holds now. */
export function written(old: { items: DocumentWork[] }, { citations, works }: Formatted, i: number): { data: DocumentCitation; runs: Run[] } {
  const made = citations.at(i);
  const text = textOf(made?.runs ?? []);
  if (!made || !text.trim()) throw new Error(`the style writes no text for the citation of ${old.items.map((item) => item.key).join(', ')}`);
  const look = lookOf(made.runs);
  const data: DocumentCitation = {
    ...old,
    version: VERSION,
    text,
    // left out of the data when there is nothing to say
    look: look.length > 0 ? look : undefined,
    kept: undefined,
    items: old.items.map((item, n) => {
      // the base may have the work under another key
      const work = works.find((w) => w.key === made.keys[n]);
      if (!work) throw new Error(`the Word service gave no details of ${item.key}`);
      return { ...item, key: work.key, work: { kind: work.kind, fields: work.fields } };
    }),
  };
  return { data, runs: made.runs };
}

/** The data of a citation whose text had the formatting `users` from the user before it was written. */
export function withUserLook(data: string, users: Look[]): string {
  const { look = [], ...rest } = JSON.parse(data) as DocumentCitation;
  const both = look.filter((l) => users.includes(l));
  return JSON.stringify({ ...rest, look: look.length > 0 ? look : undefined, user_look: both.length > 0 ? both : undefined });
}

/** Put the chosen works at the cursor as one citation, formatted on its own: the first number, in a numeric style. */
export async function insertCitation(doc: WordDocument, format: Format, chosen: Chosen[], style = DEFAULT_STYLE): Promise<void> {
  const items = chosen.map(itemOf);
  const { data, runs } = written({ items }, await format(style, [{ items }]), 0);
  await doc.insert(JSON.stringify(data), runs);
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
