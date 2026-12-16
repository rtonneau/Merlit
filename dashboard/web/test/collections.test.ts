import { test } from 'vitest';
import assert from 'node:assert/strict';
import {
  ALL_PAPERS,
  entryAfterLoad,
  entryAfterNav,
  entryName,
  papersChanged,
  papersIn,
  searchUrl,
  treeOf,
  type Entry,
} from '../src/collections/collections.js';
import type { CollectionList, CollectionView } from '../src/generated/api.js';

const collection = (id: string, parent: string | null, papers: string[] = []): CollectionView => ({
  id, parent, papers, name: id.toUpperCase(), kind: 'picked', own: papers, filters: null, tag_missing: false,
});
const papers = ['a', 'b', 'c'].map((folder) => ({ folder }));
const list: CollectionList = {
  all: ['a', 'b', 'c'],
  recent: ['c', 'a'],
  uncollected: ['b'],
  // The id of the last one is the name of a fixed entry: an id written by hand can be any word.
  collections: [collection('inner', 'outer', ['c']), collection('last', null), collection('outer', null, ['a', 'c']), collection('recent', 'outer', ['b'])],
};
const folders = (entry: Entry, l: CollectionList | null = list) => papersIn(papers, entry, l).map((p) => p.folder);

test('the tree has each Collection before those inside it, in the order of the list', () => {
  assert.deepEqual(treeOf(list.collections).map((r) => [r.collection.id, r.depth]), [['last', 0], ['outer', 0], ['inner', 1], ['recent', 1]]);
});

// scenario: dashboard/Entry opens the Library on its papers
// scenario: dashboard/Recently added lists the last 30 days
test('an entry shows its papers only, in its own order', () => {
  assert.deepEqual(folders(ALL_PAPERS), ['a', 'b', 'c']);
  assert.deepEqual(folders({ entry: 'recent' }), ['c', 'a']);
  assert.deepEqual(folders({ entry: 'uncollected' }), ['b']);
  assert.deepEqual(folders({ collection: 'outer' }), ['a', 'c']);
  assert.deepEqual(folders({ collection: 'recent' }), ['b']);
  // A paper the Library has not loaded yet is left out.
  assert.deepEqual(papersIn([{ folder: 'a' }], { entry: 'recent' }, list), [{ folder: 'a' }]);
});

test('all papers show when the Collections cannot be read', () => {
  assert.deepEqual(folders(ALL_PAPERS, null), ['a', 'b', 'c']);
  assert.deepEqual(folders({ entry: 'recent' }, null), []);
});

// scenario: dashboard/Logo leads back to the Library
test('the Library, its logo and Add papers open all papers; another view keeps the open entry', () => {
  const open: Entry = { collection: 'outer' };
  assert.deepEqual(entryAfterNav(open, 'Library'), ALL_PAPERS);
  assert.deepEqual(entryAfterNav(open, 'Add papers'), ALL_PAPERS);
  assert.deepEqual(entryAfterNav(open, 'Library', { entry: 'recent' }), { entry: 'recent' });
  assert.deepEqual(entryAfterNav(open, 'Issues'), open);
});

test('a Collection that is gone gives way to all papers', () => {
  assert.deepEqual(entryAfterLoad({ collection: 'outer' }, list), { collection: 'outer' });
  assert.deepEqual(entryAfterLoad({ collection: 'gone' }, list), ALL_PAPERS);
  assert.deepEqual(entryAfterLoad({ entry: 'recent' }, list), { entry: 'recent' });
});

test('a paper added or removed elsewhere is noticed', () => {
  assert.equal(papersChanged(papers, list), false);
  assert.equal(papersChanged(papers.slice(1), list), true);
  assert.equal(papersChanged([...papers, { folder: 'd' }], list), true);
  assert.equal(papersChanged([...papers.slice(1), { folder: 'd' }], list), true);
});

// scenario: dashboard/Open collection limits the search
test('the full-text search names the open entry', () => {
  assert.equal(searchUrl('2 µm', ALL_PAPERS), '/api/search?q=2%20%C2%B5m');
  assert.equal(searchUrl('x', { entry: 'recent' }), '/api/search?q=x&entry=recent');
  assert.equal(searchUrl('x', { collection: 'a&b' }), '/api/search?q=x&collection=a%26b');
});

test('an entry has the name the side bar shows', () => {
  assert.equal(entryName({ entry: 'recent' }, null), 'Recently added');
  assert.equal(entryName({ collection: 'recent' }, list), 'RECENT');
});
