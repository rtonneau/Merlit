// The Side bar's rules: its entries (the fixed ones and the tree of Collections), the entry the
// Library has open, and the papers it shows. The server resolves which papers each entry shows
// (`GET /api/collections`); nothing here computes that again.

import type { CollectionList, CollectionView } from '../generated/api.js';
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
