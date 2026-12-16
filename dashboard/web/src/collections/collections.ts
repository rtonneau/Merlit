// The Side bar's rules: its entries (the fixed ones and the tree of Collections), the entry the
// Library has open, and the papers it shows. The server resolves which papers each entry shows
// (`GET /api/collections`); nothing here computes that again.

import type { CollectionList, CollectionView, Filters } from '../generated/api.js';
import type { ViewName } from '../screen/index.js';

/** An entry of the side bar that is no Collection; the names are those of `/api/search`. */
export type FixedEntry = 'all' | 'recent' | 'uncollected';

/** An entry of the side bar: an id written by hand can be any word, so a Collection is never told by its id alone. */
export type Entry = { entry: FixedEntry } | { collection: string };

export const ALL_PAPERS: Entry = { entry: 'all' };

export const FIXED: readonly { entry: FixedEntry; name: string }[] = [
  { entry: 'all', name: 'All papers' },
  { entry: 'recent', name: 'Recently added' },
  { entry: 'uncollected', name: 'Not in a collection' },
];

export function isFixed(open: Entry | null, entry: FixedEntry): boolean {
  return !!open && 'entry' in open && open.entry === entry;
}

export function isCollection(open: Entry | null, id: string): boolean {
  return !!open && 'collection' in open && open.collection === id;
}

/** The Collections from top to bottom: each before those inside it, `depth` 0 at the top level. */
export function treeOf(collections: CollectionView[]): { collection: CollectionView; depth: number }[] {
  const inside = (parent: string | null, depth: number): { collection: CollectionView; depth: number }[] =>
    collections
      .filter((c) => c.parent === parent)
      .flatMap((collection) => [{ collection, depth }, ...inside(collection.id, depth + 1)]);
  return inside(null, 0);
}

/** What a move asks of the server: the Collection it goes into (null: the top level) and its place among the others there, from 0, counted without it. */
export interface Move {
  parent: string | null;
  position: number;
}

/** Where a drop on a row puts the dragged Collection: before it, after it, or inside it as the last. */
export type Zone = 'before' | 'after' | 'into';

const siblingsOf = (collections: CollectionView[], parent: string | null, except: string): CollectionView[] =>
  collections.filter((c) => c.parent === parent && c.id !== except);

/** The move into `parent` (null: the top level) as its last Collection. */
export function moveInto(collections: CollectionView[], id: string, parent: string | null): Move {
  return { parent, position: siblingsOf(collections, parent, id).length };
}

/** The move that puts `dragged` where a drop on `target` says; null when that changes nothing. A refused one (into itself) is left to the server, which gives the reason. */
export function dropMove(collections: CollectionView[], dragged: string, target: string, zone: Zone): Move | null {
  const t = collections.find((c) => c.id === target);
  const d = collections.find((c) => c.id === dragged);
  if (!t || !d) return null;
  let move: Move;
  if (zone === 'into') {
    move = moveInto(collections, dragged, t.id);
  } else {
    if (target === dragged) return null;
    const there = siblingsOf(collections, t.parent, dragged);
    move = { parent: t.parent, position: there.findIndex((c) => c.id === target) + (zone === 'after' ? 1 : 0) };
  }
  const here = collections.filter((c) => c.parent === d.parent).findIndex((c) => c.id === dragged);
  return move.parent === d.parent && move.position === here ? null : move;
}

/** Move up (-1) or down (1) among the Collections of the same parent; null at the end of them. */
export function moveStep(collections: CollectionView[], id: string, by: -1 | 1): Move | null {
  const c = collections.find((x) => x.id === id);
  if (!c) return null;
  const position = collections.filter((x) => x.parent === c.parent).findIndex((x) => x.id === id) + by;
  return position < 0 || position >= siblingsOf(collections, c.parent, id).length + 1 ? null : { parent: c.parent, position };
}

/** The Collections inside `id`, at any depth. */
export function insideCount(collections: CollectionView[], id: string): number {
  return collections.filter((c) => c.parent === id).reduce((n, c) => n + 1 + insideCount(collections, c.id), 0);
}

/** The places `id` can move into, in tree order: the top level (null) and the hand-picked Collections that are not it nor inside it; its own parent is left out. */
export function moveTargets(collections: CollectionView[], id: string): { parent: string | null; name: string }[] {
  const within = (c: CollectionView | undefined): boolean => !!c && (c.id === id || within(collections.find((p) => p.id === c.parent)));
  const here = collections.find((c) => c.id === id)?.parent ?? null;
  const targets = treeOf(collections)
    .filter(({ collection: c }) => c.kind === 'picked' && !within(c))
    .map(({ collection: c, depth }) => ({ parent: c.id, name: '\u00a0\u00a0'.repeat(depth) + c.name }));
  return [{ parent: null, name: 'Top level' }, ...targets].filter((t) => t.parent !== here);
}

/** The question before a delete: how many Collections inside go too, and that no paper does. */
export function deleteQuestion(collections: CollectionView[], id: string): string {
  const name = collections.find((c) => c.id === id)?.name ?? '';
  const n = insideCount(collections, id);
  const inside = n === 0 ? '' : ` The ${String(n)} collection${n === 1 ? '' : 's'} inside it go${n === 1 ? 'es' : ''} too.`;
  return `Delete \u201c${name}\u201d?${inside} Every paper stays in the Library.`;
}

/** Send one edit to the server; an Error with the server's reason when it is refused. */
export async function editCollection(method: 'POST' | 'PUT' | 'DELETE', url: string, body?: object, send: typeof fetch = (i, o) => fetch(i, o)): Promise<void> {
  const r = await send(url, { method, headers: { 'content-type': 'application/json' }, body: body && JSON.stringify(body) });
  if (r.ok) return;
  const d = (await r.json().catch(() => null)) as { error?: string } | null;
  throw new Error(d?.error ?? 'HTTP ' + String(r.status));
}

/** Does a blur close the name box? Only an empty or unchanged one, and not when the focus went to the box's own Add or Cancel. */
export function closesOnBlur(text: string, was: string, toOwnButton: boolean): boolean {
  return !toOwnButton && (text.trim() === '' || text === was);
}

/** What a drag of rows carries, from the Library to a Collection of the side bar: a JSON list of paper folders. */
export const PAPERS_TYPE = 'application/x-merlit-papers';

/** The hand-picked Collections in tree order: the only ones that take papers. */
export function pickedTree(collections: CollectionView[]): { collection: CollectionView; depth: number }[] {
  return treeOf(collections).filter(({ collection }) => collection.kind === 'picked');
}

/** The papers an action on `row` is about: the ticked rows when `row` is one of them (in the order shown), else `row` alone. */
export function actedOn(shown: string[], ticked: ReadonlySet<string>, row: string): string[] {
  return ticked.has(row) ? shown.filter((f) => ticked.has(f)) : [row];
}

/** Does the hand-picked Collection hold every one of these papers itself (not through one inside it)? */
export function holdsAll(collection: CollectionView, folders: string[]): boolean {
  return folders.length > 0 && folders.every((f) => collection.own.includes(f));
}

/** Add papers to, or remove them from, a hand-picked Collection; the server leaves the others alone and adds none twice. */
export function changePapers(what: 'add' | 'remove', id: string, folders: string[], send?: typeof fetch): Promise<void> {
  return editCollection('POST', `/api/collections/${encodeURIComponent(id)}/papers/${what}`, { papers: folders }, send);
}

export function entryName(entry: Entry, list: CollectionList | null): string {
  if ('entry' in entry) return FIXED.find((f) => f.entry === entry.entry)?.name ?? '';
  return list?.collections.find((c) => c.id === entry.collection)?.name ?? '';
}

/**
 * The Library's `papers` that an entry shows, in the entry's own order (Recently added: newest
 * first). All papers needs no list, so the Library works when the Collections cannot be read.
 */
export function papersIn<P extends { folder: string }>(papers: P[], entry: Entry, list: CollectionList | null): P[] {
  if (isFixed(entry, 'all')) return papers;
  const folders =
    'entry' in entry ? list?.[entry.entry] : list?.collections.find((c) => c.id === entry.collection)?.papers;
  const byFolder = new Map(papers.map((p) => [p.folder, p]));
  return (folders ?? []).flatMap((f) => byFolder.get(f) ?? []);
}

/** Does the list know other papers than the Library shows (one added or removed elsewhere)? */
export function papersChanged(papers: { folder: string }[], list: CollectionList): boolean {
  const shown = new Set(papers.map((p) => p.folder));
  return list.all.length !== shown.size || list.all.some((f) => !shown.has(f));
}

/**
 * The entry open after the nav opens `view`: the Library (its tab and the logo) and Add papers go
 * to `to`, all papers unless an entry of the side bar was clicked. Another view keeps the open one.
 */
export function entryAfterNav(open: Entry, view: ViewName | 'Add papers', to: Entry = ALL_PAPERS): Entry {
  return view === 'Library' || view === 'Add papers' ? to : open;
}

/** The entry open once `list` is loaded: all papers when the open Collection is gone. */
export function entryAfterLoad(open: Entry, list: CollectionList): Entry {
  return 'entry' in open || list.collections.some((c) => c.id === open.collection) ? open : ALL_PAPERS;
}

/** The full-text search of the open entry. All papers is the search without a limit, which covers the notes too. */
export function searchUrl(query: string, entry: Entry): string {
  const limit = isFixed(entry, 'all') ? '' : '&' + new URLSearchParams(entry).toString();
  return '/api/search?q=' + encodeURIComponent(query) + limit;
}

/** The Library's filter controls, as the page holds them: '' is a filter that is not set. */
export interface Controls {
  tag: string;
  author: string;
  year: string;
  text: string;
}

/** What the filters read of a paper. */
export interface Matchable {
  folder: string;
  key: string;
  title: string;
  year: number | null;
  tags: string[];
  authors: string[];
}

/** Does the paper match every filter that is set? The same rule as the core's (`Filters::matches`): the text is looked for, ignoring case, in the key, title, folder, tags and authors. */
export function matchesControls(p: Matchable, c: Controls): boolean {
  const needle = c.text.trim().toLowerCase();
  return (
    (!c.tag || p.tags.includes(c.tag)) &&
    (!c.author || p.authors.includes(c.author)) &&
    (!c.year || String(p.year) === c.year) &&
    (!needle || [p.key, p.title, p.folder, ...p.tags, ...p.authors].some((f) => f.toLowerCase().includes(needle)))
  );
}

/** The filters a Smart collection saves from the controls (text trimmed); null when none is set. */
export function savedFilters(c: Controls): Filters | null {
  const set = (v: string) => v.trim() || null;
  const year = Number(c.year);
  const f: Filters = { tag: set(c.tag), author: set(c.author), year: c.year.trim() && Number.isInteger(year) ? year : null, text: set(c.text) };
  return f.tag || f.author || f.year !== null || f.text ? f : null;
}

/** The controls that show saved filters. */
export function controlsOf(f: Filters): Controls {
  return { tag: f.tag ?? '', author: f.author ?? '', year: f.year === null ? '' : String(f.year), text: f.text ?? '' };
}

/** Do the controls hold exactly the saved filters? */
export function sameAsSaved(c: Controls, saved: Filters): boolean {
  return JSON.stringify(savedFilters(c)) === JSON.stringify(savedFilters(controlsOf(saved)));
}

/** The saved filters as a line of text. */
export function filtersLine(f: Filters): string {
  return [
    f.tag && `tag ${f.tag}`,
    f.author && `author ${f.author}`,
    f.year !== null && `year ${String(f.year)}`,
    f.text && `text \u201c${f.text}\u201d`,
  ].filter(Boolean).join(', ');
}

/** The papers the filters of a Smart collection are matched against while they are edited: those of its parent (the whole base at the top level). */
export function papersOfParent<P extends { folder: string }>(papers: P[], smart: CollectionView, list: CollectionList | null): P[] {
  return smart.parent === null ? papers : papersIn(papers, { collection: smart.parent }, list);
}

// Collapsed or shown, remembered in the browser as Keep synced is.
const KEY = 'sideBar';

export function sideBarShown(): boolean {
  try {
    return localStorage.getItem(KEY) !== 'off';
  } catch {
    return true; // storage can be blocked: the bar still works for this page
  }
}

export function rememberSideBar(shown: boolean): void {
  try {
    localStorage.setItem(KEY, shown ? 'on' : 'off');
  } catch {
    // as above
  }
}
