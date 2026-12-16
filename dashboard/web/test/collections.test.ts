import { readFileSync } from 'node:fs';
import { test } from 'vitest';
import assert from 'node:assert/strict';
import {
  ALL_PAPERS,
  actedOn,
  changePapers,
  closesOnBlur,
  holdsAll,
  pickedTree,
  deleteQuestion,
  dropMove,
  controlsOf,
  editCollection,
  filtersLine,
  matchesControls,
  papersOfParent,
  sameAsSaved,
  savedFilters,
  insideCount,
  moveInto,
  moveStep,
  moveTargets,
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

// The tree of the edits: a, b (with b1, b2), s (smart), c, in file order.
const smart = { ...collection('s', null), kind: 'smart' as const };
const edits = [collection('a', null), collection('b', null), collection('b1', 'b'), collection('b2', 'b'), smart, collection('c', null)];

// scenario: dashboard/Collection moves with its children
test('a drop says the parent and the place among the others there', () => {
  assert.deepEqual(dropMove(edits, 'c', 'a', 'before'), { parent: null, position: 0 });
  assert.deepEqual(dropMove(edits, 'a', 'c', 'after'), { parent: null, position: 3 });
  assert.deepEqual(dropMove(edits, 'a', 'b', 'after'), { parent: null, position: 1 });
  assert.deepEqual(dropMove(edits, 'c', 'b2', 'before'), { parent: 'b', position: 1 });
  assert.deepEqual(dropMove(edits, 'c', 'b', 'into'), { parent: 'b', position: 2 });
  assert.deepEqual(dropMove(edits, 'b1', 'b', 'into'), { parent: 'b', position: 1 });
  assert.deepEqual(dropMove(edits, 'b1', 'a', 'into'), { parent: 'a', position: 0 });
  // The server refuses these, with the reason: they are asked, not kept back here.
  assert.deepEqual(dropMove(edits, 'b', 'b1', 'into'), { parent: 'b1', position: 0 });
  assert.deepEqual(dropMove(edits, 'b', 's', 'into'), { parent: 's', position: 0 });
});

test('a drop that changes nothing asks nothing', () => {
  assert.equal(dropMove(edits, 'a', 'a', 'before'), null);
  assert.equal(dropMove(edits, 'a', 'b', 'before'), null);
  assert.equal(dropMove(edits, 'b', 'a', 'after'), null);
  assert.equal(dropMove(edits, 'b2', 'b', 'into'), null);
  assert.equal(dropMove(edits, 'a', 'gone', 'into'), null);
});

test('Move up and Move down step among the Collections of the same parent', () => {
  assert.deepEqual(moveStep(edits, 'b', 1), { parent: null, position: 2 });
  assert.deepEqual(moveStep(edits, 'b', -1), { parent: null, position: 0 });
  assert.deepEqual(moveStep(edits, 'b2', -1), { parent: 'b', position: 0 });
  assert.equal(moveStep(edits, 'a', -1), null);
  assert.equal(moveStep(edits, 'c', 1), null);
  assert.equal(moveStep(edits, 'b2', 1), null);
});

test('Move into lists the places a Collection can go, and makes it the last there', () => {
  assert.deepEqual(moveTargets(edits, 'b1').map((t) => t.parent), [null, 'a', 'b2', 'c']);
  assert.deepEqual(moveTargets(edits, 'b').map((t) => t.parent), ['a', 'c']);
  assert.equal(moveTargets(edits, 'b1')[0]?.name, 'Top level');
  assert.deepEqual(moveInto(edits, 'a', 'b'), { parent: 'b', position: 2 });
  assert.deepEqual(moveInto(edits, 'b1', null), { parent: null, position: 4 });
});

// scenario: dashboard/Deleting asks and keeps the papers
test('the question before a delete names how many Collections inside go too', () => {
  assert.equal(insideCount(edits, 'b'), 2);
  assert.match(deleteQuestion(edits, 'b'), /^Delete \u201cB\u201d\? The 2 collections inside it go too\. Every paper stays/);
  assert.match(deleteQuestion([...edits, collection('b3', 'b1')], 'b'), /The 3 collections inside/);
  assert.match(deleteQuestion(edits, 'b1'), /^Delete \u201cB1\u201d\? Every paper stays/);
  assert.match(deleteQuestion([collection('p', null), collection('q', 'p')], 'p'), /The 1 collection inside it goes too/);
});

// scenario: dashboard/Refused name stays in the box
// scenario: dashboard/New collection asks for its name
test('a refused edit shows the reason of the server', async () => {
  const reply = (status: number, body: unknown) => () => Promise.resolve(new Response(JSON.stringify(body), { status }));
  await editCollection('PUT', '/api/collections/a', { name: 'x' }, reply(200, { id: 'a' }));
  await assert.rejects(editCollection('PUT', '/api/collections/a', {}, reply(422, { error: "'A' cannot be moved into itself" })), { message: "'A' cannot be moved into itself" });
  await assert.rejects(editCollection('DELETE', '/api/collections/a', undefined, reply(500, 'no json')), { message: 'HTTP 500' });
});

// scenario: dashboard/Typed name survives a click elsewhere
// scenario: dashboard/Empty box closes
test('a blur closes the name box only when it is empty or unchanged and the focus did not go to its buttons', () => {
  assert.equal(closesOnBlur('Alpha', '', false), false);
  assert.equal(closesOnBlur('', '', false), true);
  assert.equal(closesOnBlur('  ', '', false), true);
  assert.equal(closesOnBlur('Old', 'Old', false), true);
  assert.equal(closesOnBlur('New', 'Old', false), false);
  assert.equal(closesOnBlur('', '', true), false);
});

// scenario: dashboard/Papers are added from the list
test('a drag, a right-click or an add is about the ticked rows when the row is one of them', () => {
  const shown = ['a', 'b', 'c', 'd'];
  assert.deepEqual(actedOn(shown, new Set(['d', 'b']), 'd'), ['b', 'd']);
  assert.deepEqual(actedOn(shown, new Set(['d', 'b']), 'c'), ['c']);
  assert.deepEqual(actedOn(shown, new Set(), 'a'), ['a']);
  // A ticked row that a filter hides is not among the shown ones, so it is not added.
  assert.deepEqual(actedOn(['a', 'b'], new Set(['b', 'z']), 'a'), ['a']);
  assert.deepEqual(actedOn(['a', 'b'], new Set(['b', 'z']), 'b'), ['b']);
});

test('only the hand-picked Collections take papers, in tree order', () => {
  assert.deepEqual(pickedTree(edits).map((r) => [r.collection.id, r.depth]), [['a', 0], ['b', 0], ['b1', 1], ['b2', 1], ['c', 0]]);
});

// scenario: dashboard/Paper view shows and changes its collections
test('a Collection holds a paper when it is among its own, not when one inside it holds it', () => {
  const outer = collection('outer', null, ['a', 'c']);
  assert.equal(holdsAll({ ...outer, own: ['a'] }, ['a']), true);
  assert.equal(holdsAll({ ...outer, own: ['a'] }, ['a', 'b']), false);
  assert.equal(holdsAll({ ...outer, own: [] }, ['a']), false, 'it shows a through a Collection inside it');
  assert.equal(holdsAll(outer, []), false);
});

test('papers are added and removed through the routes of the server, whose reason of a refusal is kept', async () => {
  const asked: [string, string, unknown][] = [];
  const reply = (status: number, body: unknown) => (url: string | URL | Request, init?: RequestInit) => {
    asked.push([url as string, init?.method ?? '', JSON.parse(init?.body as string)]);
    return Promise.resolve(new Response(JSON.stringify(body), { status }));
  };
  await changePapers('add', 'a/b', ['p1', 'p2'], reply(200, { id: 'a/b' }));
  await assert.rejects(changePapers('remove', 'a', ['p1'], reply(422, { error: "the paper 'p1' is in 'C', inside 'A': remove it there" })), { message: /inside 'A'/ });
  assert.deepEqual(asked, [
    ['/api/collections/a%2Fb/papers/add', 'POST', { papers: ['p1', 'p2'] }],
    ['/api/collections/a/papers/remove', 'POST', { papers: ['p1'] }],
  ]);
});

// The table the core's `Filters::matches` passes too (crates/core/src/collections.rs).
test('the Library text filter passes the shared table of cases', () => {
  const table = JSON.parse(readFileSync(new URL('./fixture-extra/smart-filter-cases.json', import.meta.url), 'utf8')) as {
    papers: { folder: string; key: string; title: string; year: number | null; tags: string[]; authors: string[] }[];
    cases: { name: string; filters: { tag?: string; author?: string; year?: number; text?: string }; folders: string[] }[];
  };
  assert.ok(table.cases.length > 10);
  for (const c of table.cases) {
    const controls = { tag: c.filters.tag ?? '', author: c.filters.author ?? '', year: c.filters.year === undefined ? '' : String(c.filters.year), text: c.filters.text ?? '' };
    assert.deepEqual(table.papers.filter((p) => matchesControls(p, controls)).map((p) => p.folder), c.folders, c.name);
  }
});

test('the controls and the saved filters round-trip; only a set filter is saved', () => {
  const none = { tag: '', author: '', year: '', text: '  ' };
  assert.equal(savedFilters(none), null);
  const f = savedFilters({ tag: 'flash', author: '', year: '2021', text: ' dose ' });
  assert.ok(f);
  assert.deepEqual(f, { tag: 'flash', author: null, year: 2021, text: 'dose' });
  assert.deepEqual(controlsOf(f), { tag: 'flash', author: '', year: '2021', text: 'dose' });
  assert.ok(sameAsSaved({ tag: 'flash', author: '', year: '2021', text: 'dose  ' }, f));
  assert.ok(!sameAsSaved({ tag: 'flash', author: '', year: '', text: 'dose' }, f));
  assert.ok(sameAsSaved(controlsOf({ ...f, text: ' dose ' }), { ...f, text: ' dose ' }));
  assert.equal(filtersLine(f), 'tag flash, year 2021, text \u201cdose\u201d');
});

test('the filters of a Smart collection are matched within its parent, the whole base at the top level', () => {
  const rows = ['a', 'b', 'c', 'd'].map((folder) => ({ folder }));
  const list: CollectionList = { all: [], recent: [], uncollected: [], collections: [collection('p', null, ['a', 'c']), { ...collection('s', 'p'), kind: 'smart' }, { ...collection('t', null), kind: 'smart' }] };
  const smart = (id: string) => list.collections.find((c) => c.id === id) as CollectionView;
  assert.deepEqual(papersOfParent(rows, smart('s'), list).map((p) => p.folder), ['a', 'c']);
  assert.deepEqual(papersOfParent(rows, smart('t'), list).map((p) => p.folder), ['a', 'b', 'c', 'd']);
});
