// Bring the whole document up to date: the citations in document order, and the bibliography. All of it is computed
// before anything is written, and only what changed is written.
import {
  DEFAULT_STYLE,
  lookOf,
  readCitation,
  textOf,
  written,
  type Changes,
  type DocumentState,
  type Format,
  type Lines,
  type Place,
  type Settings,
  type WordDocument,
} from './document.js';
import type { DocumentCitation, DocumentWork } from '../generated/api.js';
import type { Formatted } from './service.js';

/** A citation whose visible text was changed by hand: the user keeps that text or lets Merlit replace it. */
export interface HandEdit {
  /** To answer with. Citations with the same data and the same text have one answer. */
  id: string;
  text: string;
  /** What Merlit would write. */
  next: string;
  count: number;
}

export type Answer = 'keep' | 'replace';

export interface Options {
  /** Also make a bibliography at the cursor. */
  add?: boolean;
  /** The style of a document that names none. */
  fallback?: string;
  /** Change the document to this style. */
  style?: string;
  /** What to do with the texts changed by hand, by the id of each; the others stay and are asked about. */
  answers?: Partial<Record<string, Answer>>;
  /** Give a citation these works. `only`: write nothing but this citation. */
  edit?: Place & { items: DocumentWork[]; only: boolean };
}

export interface Updated {
  /** Something in the document was not up to date. */
  changed: boolean;
  /** What the user has to know of it. */
  notes: string[];
  asked: HandEdit[];
  /** The works that this library does not have. */
  unknown: Formatted['works'];
}

/** Update the document. Fails with the reason, with nothing written. */
export async function updateDocument(doc: WordDocument, format: Format, options: Options = {}): Promise<Updated> {
  for (let tries = 0; tries < 3; tries++) {
    const seen = await doc.read();
    const { changes, ...found } = await plan(seen, format, options);
    const changed = (changes.gone ?? []).length > 0 || [...changes.citations, changes.bibliography, changes.added, changes.settings].some((c) => c !== null);
    if (!changed) return { changed, ...found };
    if (await doc.write(seen, changes)) {
      if (seen.tracked) found.notes.push('Track changes is on. What Merlit updated is not marked as a change.');
      return { changed, ...found };
    }
  }
  throw new Error('the document kept changing meanwhile. Try again.');
}

const same = (a: unknown, b: unknown): boolean => JSON.stringify(a) === JSON.stringify(b);

/** The works of two citations that touch, as one: each once, unless both have something typed, and not the same. */
function together(items: DocumentWork[], more: DocumentWork[]): DocumentWork[] {
  const out = [...items];
  const typed = ({ page, prefix, suffix, hide_author }: DocumentWork): unknown[] => [page ?? '', prefix ?? '', suffix ?? '', hide_author === true];
  const bare = (item: DocumentWork): boolean => same(typed(item), ['', '', '', false]);
  for (const item of more) {
    const twins = out.filter((i) => i.key === item.key);
    if (twins.length > 0 && (bare(item) || twins.some((t) => same(typed(t), typed(item))))) continue;
    const plain = twins.find(bare);
    if (plain) out[out.indexOf(plain)] = item;
    else out.push(item);
  }
  return out;
}

/** Where the citation of `place` is now. Never a guess: another one could be changed. */
function locate({ seen, index }: Place, now: DocumentState['citations']): number {
  if (same(seen, now)) return index;
  const found = now.flatMap((c, i) => (same(c, seen[index]) ? [i] : []));
  // twins in `seen`: one of them may be the one that was deleted
  if (found.length !== 1 || seen.filter((c) => same(c, seen[index])).length !== 1) throw new Error('the citation was changed, moved or deleted meanwhile. Put the cursor in it again.');
  return found[0];
}

async function plan(seen: DocumentState, format: Format, options: Options): Promise<{ changes: Changes } & Omit<Updated, 'changed'>> {
  const { add = false, edit, answers = {} } = options;
  const style = options.style ?? seen.settings.style ?? options.fallback ?? DEFAULT_STYLE;
  const switched = options.style !== undefined && options.style !== seen.settings.style;
  const listed = seen.bibliographies.length > 0;
  if (add && listed) throw new Error('This document already has a bibliography. Delete it first to put it elsewhere.');
  const edited = edit ? locate(edit, seen.citations) : -1;

  const cited = new Map<number, DocumentCitation>();
  seen.citations.forEach((c, i) => {
    // a citation that is marked as deleted is no longer cited
    if (c.text === '') return;
    const read = readCitation(c.data);
    if (read.state === 'newer') {
      throw new Error('A newer version of Merlit wrote a citation of this document, so this one cannot number them all nor list their works. Update Merlit.');
    }
    if (read.state === 'unreadable') {
      throw new Error('Merlit cannot read the data of a citation of this document, so it cannot number them all nor list their works. Delete that citation and insert it again.');
    }
    cited.set(i, edit && i === edited ? { ...read.citation, items: edit.items } : read.citation);
  });
  if (edit && !cited.has(edited)) throw new Error('the citation was deleted meanwhile.');
  if (add && cited.size === 0) throw new Error('There is no citation in this document yet.');
  // Citations that touch become one, the first of them. One with a text by hand stays, as that text is the user's.
  const gone: number[] = [];
  if (!edit?.only) {
    const ours = (i: number): boolean => i === edited || seen.citations[i].text === cited.get(i)?.text;
    let first = -1;
    seen.citations.forEach((_, i) => {
      const [into, own] = [cited.get(first), cited.get(i)];
      if (!seen.touching.includes(i) || !into || !own || !ours(first) || !ours(i)) {
        first = i;
        return;
      }
      cited.set(first, { ...into, items: together(into.items, own.items) });
      cited.delete(i);
      gone.push(i);
    });
  }
  // a new style is tried also when it has nothing to write yet
  const made = cited.size > 0 || switched ? await format(style, [...cited.values()].map(({ items }) => ({ items }))) : null;

  const asked = new Map<string, HandEdit>();
  const order = [...cited.keys()];
  const citations = seen.citations.map((c, i): Changes['citations'][number] => {
    const old = cited.get(i);
    if (!made || !old || (edit?.only && i !== edited)) return null;
    const { data, runs } = written(old, made, order.indexOf(i));
    const look = (old.look ?? []).filter((l) => !old.user_look?.includes(l));
    if (i !== edited && c.text !== data.text && c.text !== old.text) {
      const id = JSON.stringify([c.data, c.text]);
      const answer = old.kept === c.text ? 'keep' : answers[id];
      if (answer === 'keep') {
        // a later text is still compared with the one that Merlit wrote last
        const next = JSON.stringify({ ...data, text: old.text, look: old.look, user_look: old.user_look, kept: c.text });
        return next === c.data ? null : { data: next, runs: null, look };
      }
      if (answer !== 'replace') {
        asked.set(id, { id, text: c.text, next: data.text, count: (asked.get(id)?.count ?? 0) + 1 });
        return null;
      }
    }
    const next = JSON.stringify(data);
    // another formatting does not show in the text
    const stays = c.text === data.text && !switched && i !== edited && same(old.look ?? [], data.look ?? []);
    return stays && c.data === next ? null : { data: next, runs: stays ? null : runs, look };
  });
  const changes: Changes = { citations, gone, bibliography: null, added: null, settings: null };
  const out = { changes, notes: [...(made?.problems ?? [])], asked: [...asked.values()], unknown: made?.works.filter((w) => w.shown.source === 'document') ?? [] };
  if (edit?.only) {
    // a document that names no style gets the one this citation was written with
    if (made && seen.settings.style === null) changes.settings = { ...seen.settings, style };
    return out;
  }

  const lines: Lines = made?.bibliography.map((e) => e.runs) ?? [];
  if (cited.size > 0 && lines.length === 0) {
    if (add) throw new Error('The style of this document has no bibliography.');
    if (listed) out.notes.push('This style has no bibliography, so the one of the document is empty.');
  }
  // a bibliography always has a paragraph
  if (lines.length === 0) lines.push([{ text: '' }]);
  const texts = lines.map(textOf);
  const looks = lines.map((runs): Settings['lines'][number] => [textOf(runs), lookOf(runs)]).filter(([, look]) => look.length > 0);
  const settings: Settings = { ...seen.settings, style: made ? style : seen.settings.style, lines: add || listed ? looks : [] };
  if (!same(settings, seen.settings)) changes.settings = settings;
  if (listed && (switched || seen.bibliographies.some((b) => !same(b, texts)))) {
    changes.bibliography = { lines, looks: seen.settings.lines, anew: switched, hanging: switched && made ? made.hanging_indent : null };
  }
  if (add) changes.added = { lines, hanging: made?.hanging_indent === true };
  return out;
}
