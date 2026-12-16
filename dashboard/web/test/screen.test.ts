// Tests of the agent's screen commands (src/screen.js) against a stand-in for the App: it
// mounts and unmounts the controls of the views on `flush`, as Svelte does, and a view that is
// left loses what was typed in it.
//
// Run with `npm test` (node --test).

import assert from 'node:assert/strict';
import { test } from 'vitest';

import { ALL_PAPERS, entryAfterNav, entryName, type Entry as BarEntry } from '../src/collections/collections.js';
import type { CollectionList, CollectionView } from '../src/generated/api.js';
import type { LinkChange } from '../src/link/index.js';
import {
  SELECTION_MAX,
  VIEWS,
  createScreen,
  createViews,
  highlighted,
  refused,
  type Check,
  type IssuesControls,
  type LibraryControls,
  type LibraryFilters,

  type PaperControls,
  type PaperEntry,
  type Screen,
  type ScreenApp,
  type ScreenState,
  type SearchHit,
  type ViewControls,
  type ViewName,
  type ViewRegistry,
  type Views,
} from '../src/screen/index.js';

const PAPERS = [
  { folder: '2099_A_one', key: 'A_2099', year: 2099, tags: ['flash'], authors: ['Author A.'] },
  { folder: '2098_B_two', key: 'B_2098', year: 2098, tags: ['pfas'], authors: ['Other B.'] },
];
const collection = (id: string, name: string, filters: CollectionView['filters'] = null): CollectionView => ({
  id, name, parent: null, kind: filters ? 'smart' : 'picked', filters, own: [], papers: ['2099_A_one'], tag_missing: false,
});
const COLLECTIONS = [collection('c1', 'One'), collection('c2', 'Recent', { tag: null, author: null, year: 2099, text: null })];
const ISSUES = [{ id: 'first' }, { id: 'second' }];

interface LibraryState {
  open: { folder: string; page: number; si: boolean; tab?: string } | null;
  filters: LibraryFilters;
  search: { text: string; total: number; shown: number } | null;
  editing?: string | null; // the user edits the filters of a Smart collection
}

interface PaperState {
  folder: string;
  key: string;
  tab: string;
  si: boolean;
  page: number;
  textPage: number;
  dirty: boolean;
  failure?: string;
}

interface IssuesState {
  issue: string | null;
  ruling: string;
}

interface OtherState {
  unsaved: string | null;
  refreshRefusal?: string;
  refreshFailure?: string;
}

/** What a command resolves to, as far as the tests read it (each command fills its part). */
interface Result extends ScreenState {
  screen: ScreenState;
  selection: { pane: string | undefined; text: string; truncated: boolean } | null;
  total: number;
  indexedFiles: number;
  hits: SearchHit[];
}

type Entry = [string, ...unknown[]];

interface Dashboard {
  view: ViewName;
  entry: BarEntry;
  views: Views;
  log: Entry[]; // what the screen was told to do
  fetched: string[];
  during: ((what: string) => unknown) | null; // runs while a request of the screen is on its way
  selection: Selection | null;
  pane: HTMLElement | null;
  library: LibraryState | null;
  paper: PaperState | null;
  issues: IssuesState | null;
  other: OtherState | null; // the state of any other view
  options: Record<string, Record<string, unknown> | undefined>; // what the last `refresh` of a view was given besides `check`
  dropped: number; // Add papers clicks forgotten
  openCheck?: Check;
  app: ScreenApp;
  screen: Screen;
  flush(): Promise<void>;
  run(name: string, args?: Record<string, unknown>, check?: Check): Promise<Result>;
  start(): Promise<Dashboard>;
  userOpens(folder: string, options?: { dirty?: boolean }): Promise<void>;
}

/** The paper the stand-in's list knows by this folder. */
const paperOf = (folder: string): PaperEntry => {
  const found = PAPERS.find((p) => p.folder === folder);
  assert.ok(found, `no paper ${folder}`);
  return found;
};

/** The dashboard's library and paper state, which exist while those views are mounted. */
function mounted<T>(state: T | null): T {
  assert.ok(state, 'the view is not mounted');
  return state;
}

function dashboard({ view = 'Library' }: { view?: ViewName } = {}): Dashboard {
  const out = new Map<string, [unknown, () => void]>(); // name -> [state it controls, unregister]
  const d: Dashboard = {
    view,
    entry: ALL_PAPERS,
    views: createViews(),
    log: [],
    fetched: [],
    during: null,
    selection: null,
    pane: null,
    library: null,
    paper: null,
    issues: null,
    other: null,
    options: {},
    dropped: 0,
    app: undefined as unknown as ScreenApp,
    screen: undefined as unknown as Screen,
    flush: async () => {
      const name = d.view.toLowerCase();
      for (const mountedName of [...out.keys()]) {
        if (mountedName !== name && mountedName !== 'paper') unmount(mountedName);
      }
      if (name === 'library') {
        d.library ??= { open: null, filters: { tag: '', author: '', year: '', text: '' }, search: null };
        mount('library', d.library, libraryControls);
      } else d.library = null;
      const open = d.library?.open ?? null;
      if (open) {
        if (d.paper?.folder !== open.folder) {
          const key = paperOf(open.folder).key;
          d.paper = { folder: open.folder, key, tab: open.tab ?? 'card', si: open.si, page: open.page, textPage: open.page, dirty: false };
        }
        mount('paper', d.paper, paperControls);
      } else {
        d.paper = null;
        unmount('paper');
      }
      if (name === 'issues') {
        d.issues ??= { issue: null, ruling: '' };
        mount('issues', d.issues, issuesControls);
      } else d.issues = null;
      if (name !== 'library' && name !== 'issues') {
        if (!out.has(name)) d.other = { unsaved: null };
        mount(name as OtherName, mounted(d.other), (s) => otherControls(name as OtherName, s));
      }
      await Promise.resolve();
    },
    run: (name, args, check) => d.screen.run(name, args, check) as Promise<Result>,
    /** A dashboard whose views are mounted. */
    start: async () => {
      await d.flush();
      return d;
    },
    /** Open a paper as the user would, and give it unsaved input if asked. */
    userOpens: async (folder, { dirty = false } = {}) => {
      d.view = 'Library';
      await d.flush();
      mounted(d.library).open = { folder, page: 1, si: false };
      await d.flush();
      mounted(d.paper).dirty = dirty;
    },
  };
  const reload = async (name: string, check: Check | undefined, options?: Record<string, unknown>): Promise<void> => {
    await d.during?.('refresh ' + name);
    check?.();
    d.options[name] = options;
    d.log.push(['refresh', name]);
  };

  function libraryControls(s: LibraryState): LibraryControls {
    return {
      ready: () => Promise.resolve(),
      state: () => ({ folder: s.open?.folder ?? null, filters: { ...s.filters }, search: s.search }),
      editing: () => s.editing ?? null,
      take: () => {},
      setFilters(f) {
        d.log.push(['filters', f]);
        s.open = null;
        Object.assign(s.filters, f);
      },
      async search(text) {
        d.log.push(['search', text]);
        s.open = null;
        s.filters.text = text;
        await d.during?.('search');
        const hit: SearchHit = { file: 'papers/x/card.md', paper: '2099_A_one', kind: 'card', page: null, offset: 3, before: 'a ', matched: text, after: ' b' };
        s.search = { text, total: 1, shown: 1 };
        return { total: 1, indexed_files: 9, hits: [hit] };
      },
      openPaper(to) {
        d.log.push(['openPaper', to]);
        s.open = to;
      },
      focusSearch() {
        s.open = null;
        return Promise.resolve();
      },
      refresh: (check, options) => reload('library', check, options),
    };
  }

  function paperControls(s: PaperState): PaperControls {
    return {
      folder: s.folder,
      ready: async () => {
        await d.during?.('paperReady');
        if (s.failure) throw new Error('cannot load the paper: ' + s.failure);
      },
      state: () => ({ folder: s.folder, key: s.key, tab: s.tab, si: s.si, page: s.page, textPage: s.textPage }),
      unsaved: () => (s.dirty ? `the card edit form of ${s.key} has unsaved changes` : null),
      show({ tab, si, page }) {
        d.log.push(['show', { tab, si, page }]);
        if (si !== undefined) s.si = si;
        if (tab) s.tab = tab;
        if (page !== undefined) s.page = s.textPage = page;
      },
      refresh: (check, options) => reload('paper', check, options),
      reloadViewers: () => d.log.push(['viewers']),
    };
  }

  function issuesControls(s: IssuesState): IssuesControls {
    return {
      ready: () => Promise.resolve(),
      state: () => ({ issue: s.issue }),
      unsaved: () => (s.ruling ? `the ruling box of issue ${String(s.issue)} has unsaved text` : null),
      open(id, _list, check) {
        d.log.push(['openIssue', id]);
        d.openCheck = check;
        if (s.issue !== id) s.ruling = '';
        s.issue = id;
        return Promise.resolve();
      },
      refresh: (check) => reload('issues', check),
    };
  }

  type OtherName = 'tasks' | 'tags' | 'authors' | 'settings';

  function otherControls(name: OtherName, s: OtherState): ViewControls {
    return {
      ready: () => Promise.resolve(),
      unsaved: () => s.unsaved,
      refresh: async (check) => {
        if (s.refreshRefusal) throw refused(s.refreshRefusal);
        if (s.refreshFailure) throw new Error(s.refreshFailure);
        await reload(name, check);
      },
    };
  }

  function mount<N extends keyof ViewRegistry, S>(name: N, state: S, controls: (state: S) => ViewRegistry[N]): void {
    const was = out.get(name);
    if (was?.[0] === state) return;
    was?.[1]();
    out.set(name, [state, d.views.register(name, controls(state))]);
  }

  function unmount(name: string): void {
    out.get(name)?.[1]();
    out.delete(name);
  }

  const list: CollectionList = { collections: COLLECTIONS, all: PAPERS.map((p) => p.folder), recent: [], uncollected: [] };

  d.app = {
    view: () => d.view,
    entry: () => ({ ...d.entry, name: entryName(d.entry, list) }),
    openCollection(id) {
      d.log.push(['open collection', id]);
      d.entry = { collection: id };
      d.library = null;
      d.view = 'Library';
    },
    go(v) {
      d.log.push(['go', v]);
      d.entry = entryAfterNav(d.entry, v);
      if (v === 'Library' && d.library) d.library = null; // the button clears the Library
      d.view = v;
    },
    show(v) {
      d.log.push(['show view', v]);
      d.view = v;
    },
    refresh: () => d.log.push(['refresh', 'app']),
    dropAddClick: () => d.dropped++,
  };

  const replies: Record<string, unknown> = {
    '/api/papers': { papers: PAPERS, errors: [{ folder: 'broken', error: 'no frontmatter' }] },
    '/api/papers/2099_A_one': { si_file: 'one.si.lite.md' },
    '/api/papers/2098_B_two': { si_file: null },
    '/api/tags': { tags: [{ name: 'flash' }, { name: 'pfas' }, { name: 'review' }] },
    '/api/issues': { issues: ISSUES, errors: [] },
    '/api/collections': list,
  };

  d.screen = createScreen({
    views: d.views,
    app: d.app,
    flush: () => d.flush(),
    fetch: async (url) => {
      d.fetched.push(url);
      await d.during?.(url);
      const body = replies[url];
      return { ok: !!body, status: body ? 200 : 404, json: () => Promise.resolve(body ?? { error: 'no such thing' }) };
    },
    selection: () => d.selection,
    pane: () => d.pane,
  });
  return d;
}

/** The command is refused with this reason, and the screen was not touched. */
async function refusedUntouched(d: Dashboard, name: string, args: Record<string, unknown>, reason: RegExp): Promise<void> {
  const before = d.log.length;
  const view = d.view;
  await assert.rejects(d.run(name, args), (e: Error & { refused?: boolean }) => {
    assert.equal(e.refused, true, e.message);
    assert.match(e.message, reason);
    return true;
  });
  assert.deepEqual(d.log.slice(before), [], `${name} ${JSON.stringify(args)} changed the screen`);
  assert.equal(d.view, view);
}

test('view switches as the nav button does and reports the screen', async () => {
  const d = await dashboard().start();
  for (const view of VIEWS) {
    const { screen } = await d.run('view', { view: view.toLowerCase() });
    assert.equal(screen.view, view);
    assert.deepEqual(d.log.at(-1), ['go', view]);
    assert.ok(!('selection' in screen), 'only a screen read returns highlighted text');
  }
});

// scenario: agent-link/Unknown target leaves the screen alone
test('an unknown view, command or argument is refused', async () => {
  const d = await dashboard().start();
  await refusedUntouched(d, 'view', { view: 'Papers' }, /unknown view "Papers"; the views are Library/);
  await refusedUntouched(d, 'view', {}, /unknown view/);
  await refusedUntouched(d, 'publish', {}, /unknown command "publish"/);
  await refusedUntouched(d, 'toString', {}, /unknown command/);
  await refusedUntouched(d, 'view', { view: 'Tags', force: true }, /unknown argument "force"/);
  await refusedUntouched(d, 'refresh', { all: true }, /this command takes none/);
});

test('filter sets the filters given, from any view, and clears one with ""', async () => {
  const d = await dashboard({ view: 'Tasks' }).start();
  let { screen } = await d.run('filter', { tag: 'flash', year: 2099 });
  assert.equal(screen.view, 'Library');
  assert.deepEqual(screen.filters, { tag: 'flash', author: '', year: '2099', text: '' });
  ({ screen } = await d.run('filter', { tag: '', author: 'Other B.', text: 'two' }));
  assert.deepEqual(screen.filters, { tag: '', author: 'Other B.', year: '2099', text: 'two' });
  // a tag of the tag list that no paper has is known
  ({ screen } = await d.run('filter', { tag: 'review' }));
  assert.equal(mounted(screen.filters).tag, 'review');
});

// scenario: agent-link/Unknown target leaves the screen alone
test('an unknown tag, author or year, or no filter at all, is refused before the screen moves', async () => {
  const d = await dashboard({ view: 'Tasks' }).start();
  await refusedUntouched(d, 'filter', { tag: 'nope' }, /unknown tag "nope"/);
  await refusedUntouched(d, 'filter', { author: 'Nobody N.' }, /unknown author "Nobody N\."/);
  await refusedUntouched(d, 'filter', { year: '1900' }, /no paper of the Library has the year "1900"/);
  await refusedUntouched(d, 'filter', { tag: 5 }, /"tag" must be a string/);
  await refusedUntouched(d, 'filter', {}, /give at least one/);
});

test('search shows the hits and returns them, closing an open paper', async () => {
  const d = await dashboard().start();
  await d.userOpens('2099_A_one');
  const r = await d.run('search', { text: '  mylar ' });
  assert.equal(r.screen.paper, null);
  assert.deepEqual(r.screen.search, { text: 'mylar', total: 1, shown: 1 });
  assert.equal(r.total, 1);
  assert.equal(r.indexedFiles, 9);
  assert.deepEqual(r.hits, [{ file: 'papers/x/card.md', paper: '2099_A_one', kind: 'card', page: null, before: 'a ', matched: 'mylar', after: ' b' }]);
  await refusedUntouched(d, 'search', { text: '   ' }, /"text" must be a non-empty string/);
});

test('a search during which the user moves away fails', async () => {
  const d = await dashboard().start();
  d.during = async (what) => {
    if (what !== 'search') return;
    d.view = 'Tags';
    await d.flush();
  };
  await assert.rejects(d.run('search', { text: 'x' }), (e: Error & { refused?: boolean }) => !e.refused && /view changed/.test(e.message));
});

// scenario: agent-link/Agent opens a collection
test('open_collection shows it in the Library and names it, and an unknown one moves nothing', async () => {
  const d = await dashboard({ view: 'Tasks' }).start();
  assert.equal((await d.run('state')).entry, null);
  await refusedUntouched(d, 'open_collection', { collection: 'One' }, /unknown collection "One"; give the id/);
  await refusedUntouched(d, 'open_collection', {}, /"collection" must be a non-empty string/);
  const { screen } = await d.run('open_collection', { collection: 'c1' });
  assert.equal(screen.view, 'Library');
  assert.deepEqual(screen.entry, { collection: 'c1', name: 'One' });
  // the filters and the search act in it and name it, also from another view
  assert.deepEqual((await d.run('filter', { tag: 'flash' })).screen.entry, { collection: 'c1', name: 'One' });
  await d.run('view', { view: 'Tags' });
  assert.deepEqual((await d.run('search', { text: 'x' })).screen.entry, { collection: 'c1', name: 'One' });
  // the Library view is all papers, which leaves it
  assert.deepEqual((await d.run('view', { view: 'Library' })).screen.entry, { entry: 'all', name: 'All papers' });
});

// scenario: agent-link/Agent opens a collection
test('filter and search are refused while the user edits the filters of a smart collection', async () => {
  const d = await dashboard().start();
  await d.run('open_collection', { collection: 'c2' });
  mounted(d.library).editing = 'the user is editing the saved filters';
  await refusedUntouched(d, 'filter', { tag: 'flash' }, /is editing the saved filters/);
  await refusedUntouched(d, 'search', { text: 'x' }, /is editing the saved filters/);
  mounted(d.library).editing = null;
  assert.deepEqual((await d.run('filter', { tag: 'flash' })).screen.entry, { collection: 'c2', name: 'Recent' });
});

// scenario: agent-link/Agent opens a paper at a page
test('open_paper opens a paper by folder or key at a page, tab and part', async () => {
  const d = await dashboard({ view: 'Authors' }).start();
  const { screen } = await d.run('open_paper', { paper: 'A_2099', page: 3, tab: 'bibliography', part: 'supplement' });
  assert.equal(screen.view, 'Library');
  assert.deepEqual(screen.paper, { folder: '2099_A_one', key: 'A_2099', tab: 'bibliography', part: 'supplement', pdfPage: 3, textPage: 3 });
  assert.deepEqual(d.log, [
    ['show view', 'Library'],
    ['openPaper', { folder: '2099_A_one', page: 3, si: true, tab: 'refs' }],
  ]);
  // another paper replaces it, at the card of the main text unless told otherwise
  const next = await d.run('open_paper', { paper: '2098_B_two' });
  assert.deepEqual(next.screen.paper, { folder: '2098_B_two', key: 'B_2098', tab: 'card', part: 'main', pdfPage: 1, textPage: 1 });
});

// scenario: agent-link/Agent opens a paper at a page
test('open_paper of the paper on screen moves only what it names, and keeps an unsaved card edit', async () => {
  const d = await dashboard().start();
  await d.userOpens('2099_A_one', { dirty: true });
  d.log.length = 0;
  let { screen } = await d.run('open_paper', { paper: 'A_2099', tab: 'text', page: 4 });
  assert.deepEqual(d.log, [['show', { tab: 'text', si: undefined, page: 4 }]]);
  assert.equal(mounted(screen.paper).tab, 'text');
  assert.equal(mounted(screen.paper).textPage, 4);
  assert.match(String(screen.unsaved), /card edit form of A_2099/);
  ({ screen } = await d.run('open_paper', { paper: '2099_A_one', part: 'supplement' }));
  assert.equal(mounted(screen.paper).part, 'supplement');
  assert.equal(mounted(screen.paper).tab, 'text');
  assert.equal(mounted(d.paper).dirty, true);
});

// scenario: agent-link/Unknown target leaves the screen alone
test('open_paper refuses what it does not know, before the screen moves', async () => {
  const d = await dashboard({ view: 'Tasks' }).start();
  await refusedUntouched(d, 'open_paper', { paper: 'C_2000' }, /unknown paper "C_2000"/);
  await refusedUntouched(d, 'open_paper', { paper: 'broken' }, /cannot be read: no frontmatter/);
  await refusedUntouched(d, 'open_paper', { paper: 'B_2098', part: 'supplement' }, /B_2098 has no supplement/);
  await refusedUntouched(d, 'open_paper', { paper: 'A_2099', part: 'si' }, /"part" must be main or supplement/);
  await refusedUntouched(d, 'open_paper', { paper: 'A_2099', tab: 'refs' }, /unknown tab "refs"/);
  await refusedUntouched(d, 'open_paper', { paper: 'A_2099', tab: 'toString' }, /unknown tab/);
  for (const page of [0, -1, 1.5, '2']) {
    await refusedUntouched(d, 'open_paper', { paper: 'A_2099', page }, /"page" must be a whole number/);
  }
  await refusedUntouched(d, 'open_paper', {}, /"paper" must be a non-empty string/);
});

test('open_paper fails when the paper cannot be loaded', async () => {
  const d = await dashboard().start();
  d.during = (what) => {
    if (what === 'paperReady') mounted(d.paper).failure = 'HTTP 500';
  };
  await assert.rejects(d.run('open_paper', { paper: 'A_2099' }), (e: Error & { refused?: boolean }) => !e.refused && /cannot load the paper: HTTP 500/.test(e.message));
});

// scenario: agent-link/Unknown target leaves the screen alone
test('open_issue opens a known issue and refuses an unknown one', async () => {
  const d = await dashboard().start();
  const { screen } = await d.run('open_issue', { issue: 'second' });
  assert.equal(screen.view, 'Issues');
  assert.equal(screen.issue, 'second');
  await refusedUntouched(d, 'open_issue', { issue: 'third' }, /unknown issue "third"/);
});

test('open_issue hands its check to the view, which may have to load the issue again', async () => {
  const d = await dashboard({ view: 'Issues' }).start();
  const check = () => {};
  await d.run('open_issue', { issue: 'first' }, check);
  assert.equal(d.openCheck, check);
});

// Every command that would close what holds the input.
const LEAVING: [string, Record<string, unknown>][] = [
  ['view', { view: 'Tags' }],
  ['view', { view: 'Library' }],
  ['filter', { tag: 'flash' }],
  ['search', { text: 'x' }],
  ['open_collection', { collection: 'c1' }],
  ['open_paper', { paper: 'B_2098' }],
  ['open_issue', { issue: 'second' }],
];

// scenario: agent-link/Unsaved input refuses the command
test('an unsaved card edit refuses every command that would close the paper', async () => {
  const d = await dashboard().start();
  await d.userOpens('2099_A_one', { dirty: true });
  for (const [name, args] of LEAVING) {
    await refusedUntouched(d, name, args, /discard unsaved input: the card edit form of A_2099/);
  }
  assert.equal(mounted(d.paper).dirty, true);
  mounted(d.paper).dirty = false; // saved or cancelled
  await d.run('view', { view: 'Tags' });
});

// scenario: agent-link/Unsaved input refuses the command
test('a typed ruling refuses every command that would empty the box', async () => {
  const d = await dashboard({ view: 'Issues' }).start();
  await d.run('open_issue', { issue: 'first' });
  mounted(d.issues).ruling = 'keep both';
  for (const [name, args] of LEAVING) {
    await refusedUntouched(d, name, args, /discard unsaved input: the ruling box of issue first/);
  }
  // what keeps the box is allowed
  await d.run('open_issue', { issue: 'first' });
  await d.run('view', { view: 'Issues' });
  await d.run('refresh');
  assert.equal(mounted(d.issues).ruling, 'keep both');
});

// scenario: agent-link/Unsaved input refuses the command
test('unsaved input of the Authors, Tags and Settings views refuses leaving them', async () => {
  for (const view of ['Authors', 'Tags', 'Settings'] as const) {
    const d = await dashboard({ view }).start();
    mounted(d.other).unsaved = `the ${view} input`;
    const leaving = LEAVING.filter(([name, args]) => !(name === 'view' && args.view === view));
    for (const [name, args] of leaving) await refusedUntouched(d, name, args, new RegExp(`the ${view} input`));
    await d.run('view', { view }); // stays, so nothing is lost
    assert.equal(d.view, view);
  }
});

// scenario: agent-link/Unsaved input refuses the command
test('input typed while a command is on its way still stops it', async () => {
  const d = await dashboard().start();
  await d.userOpens('2099_A_one');
  d.log.length = 0;
  d.during = (what) => {
    if (what === '/api/issues') mounted(d.paper).dirty = true;
  };
  await assert.rejects(d.run('open_issue', { issue: 'first' }), /discard unsaved input/);
  assert.deepEqual(d.log, []);
  assert.equal(d.view, 'Library');
});

test('a command that is no longer wanted changes nothing', async () => {
  const commands: [string, Record<string, unknown>][] = [...LEAVING, ['refresh', {}], ['state', {}], ['open_paper', { paper: 'A_2099', page: 2 }]];
  for (const [name, args] of commands) {
    const d = await dashboard().start();
    await d.userOpens('2099_A_one');
    d.log.length = 0;
    const late = (): void => {
      throw new Error('too late');
    };
    await assert.rejects(d.run(name, args, late), /too late/, `${name} ${JSON.stringify(args)}`);
    assert.deepEqual(d.log, [], name);
  }
});

test('refresh loads the data of the view on screen again, and the header', async () => {
  const d = await dashboard().start();
  await d.run('refresh');
  assert.deepEqual(d.log, [['refresh', 'library'], ['refresh', 'app']]);
  await d.userOpens('2099_A_one', { dirty: true });
  d.log.length = 0;
  await d.run('refresh');
  assert.deepEqual(d.log, [['refresh', 'library'], ['refresh', 'paper'], ['refresh', 'app']]);
  for (const view of ['Issues', 'Tasks', 'Tags', 'Authors', 'Settings'] as const) {
    const other = await dashboard({ view }).start();
    await other.run('refresh');
    assert.deepEqual(other.log, [['refresh', view.toLowerCase()], ['refresh', 'app']]);
  }
});

test('a view that cannot refresh without losing input refuses', async () => {
  const d = await dashboard({ view: 'Settings' }).start();
  mounted(d.other).refreshRefusal = 'it would discard unsaved input: the Settings view';
  await refusedUntouched(d, 'refresh', {}, /would discard unsaved input/);
});

/** A pane and a selection in it, as far as `highlighted` looks. `inside`: which ends are in it. */
function selected(text: string, { start = true, end = true, touches = true, clipped = 'part' }: { start?: boolean; end?: boolean; touches?: boolean; clipped?: string } = {}) {
  const pane = { dataset: { pane: 'text' }, childNodes: [1, 2], contains: (node: unknown) => node === 'in' };
  const cut: unknown[][] = [];
  const range = {
    startContainer: start ? 'in' : 'out',
    endContainer: end ? 'in' : 'out',
    intersectsNode: () => touches,
    toString: () => text,
    cloneRange: () => ({
      setStart: (node: unknown, at: number) => cut.push(['start', node === pane, at]),
      setEnd: (node: unknown, at: number) => cut.push(['end', node === pane, at]),
      toString: () => clipped,
    }),
  };
  const selection = { isCollapsed: false, rangeCount: 1, getRangeAt: () => range, toString: () => text };
  return { pane: pane as unknown as HTMLElement, selection: selection as unknown as Selection, cut };
}

// scenario: agent-link/Screen read gives the state
test('highlighted text is read from the pane only', () => {
  const whole = selected('two\nlines');
  assert.deepEqual(highlighted(whole.selection, whole.pane), { pane: 'text', text: 'two\nlines', truncated: false });
  assert.deepEqual(whole.cut, []);
  // a selection that begins or ends outside gives its part inside
  const over = selected('header and part', { start: false });
  assert.equal(highlighted(over.selection, over.pane)?.text, 'part');
  assert.deepEqual(over.cut, [['start', true, 0]]);
  const past = selected('part and footer', { end: false });
  assert.equal(highlighted(past.selection, past.pane)?.text, 'part');
  assert.deepEqual(past.cut, [['end', true, 2]]);
  const outside = selected('the header', { start: false, end: false, touches: false });
  assert.equal(highlighted(outside.selection, outside.pane), null);
  const edge = selected('x', { start: false, clipped: ' \n' });
  assert.equal(highlighted(edge.selection, edge.pane), null);
  assert.equal(highlighted({ isCollapsed: true } as Selection, whole.pane), null);
  assert.equal(highlighted(null, whole.pane), null);
  assert.equal(highlighted(whole.selection, null), null);
});

test('highlighted text is cut to the bound, never inside a character', () => {
  const long = selected('x'.repeat(SELECTION_MAX + 1));
  const cut = highlighted(long.selection, long.pane);
  assert.equal(cut?.text.length, SELECTION_MAX);
  assert.equal(cut.truncated, true);
  const exact = selected('x'.repeat(SELECTION_MAX));
  assert.equal(highlighted(exact.selection, exact.pane)?.truncated, false);
  const pair = selected('ab𝑘cd'); // the italic k takes two code units
  assert.equal(highlighted(pair.selection, pair.pane, 3)?.text, 'ab');
  assert.equal(highlighted(pair.selection, pair.pane, 4)?.text, 'ab𝑘');
});

// scenario: agent-link/Screen read gives the state
test('a screen read reports the whole state', async () => {
  const d = await dashboard().start();
  assert.deepEqual(await d.run('state'), {
    view: 'Library',
    paper: null,
    entry: { entry: 'all', name: 'All papers' },
    filters: { tag: '', author: '', year: '', text: '' },
    search: null,
    issue: null,
    unsaved: null,
    selection: null,
  });
  const chosen = selected('the dose rate');
  d.selection = chosen.selection;
  d.pane = chosen.pane;
  assert.equal((await d.run('state')).selection, null, 'no paper is open');
  await d.run('open_paper', { paper: 'A_2099', tab: 'text', page: 2 });
  const state = await d.run('state');
  assert.deepEqual(state.paper, { folder: '2099_A_one', key: 'A_2099', tab: 'text', part: 'main', pdfPage: 2, textPage: 2 });
  assert.deepEqual(state.selection, { pane: 'text', text: 'the dose rate', truncated: false });
  await d.run('open_issue', { issue: 'first' });
  const there = await d.run('state');
  assert.deepEqual(
    [there.view, there.issue, there.paper, there.filters, there.search, there.selection],
    ['Issues', 'first', null, null, null, null],
  );
});

test('a view registered later is not removed by the one before it', () => {
  const views = createViews();
  const stub = (folder: string): PaperControls => ({
    folder,
    ready: () => Promise.resolve(),
    refresh: () => Promise.resolve(),
    state: () => ({ folder, key: null, tab: 'card', si: false, page: 1, textPage: 1 }),
    show: () => {},
  });
  const [one, two] = [stub('one'), stub('two')];
  const first = views.register('paper', one);
  views.register('paper', two);
  first();
  assert.equal(views.get('paper'), two);
  assert.equal(views.get('issues'), null);
});

// After the agent changed the base.
const wrote = (views: string[], extra: Partial<LinkChange> = {}): LinkChange => ({ at: 1, what: 'x', views, paper: null, viewers: false, ...extra });
const cardSaved = (folder: string): LinkChange => wrote(['Library', 'Tags', 'Authors'], { paper: folder });
const APP = ['refresh', 'app'];

// scenario: dashboard/Change by an agent is loaded
test('after a change the view on screen is loaded again only when it shows what changed', async () => {
  for (const view of ['Issues', 'Tasks', 'Tags', 'Authors'] as const) {
    const d = await dashboard({ view }).start();
    assert.equal(await d.screen.written([wrote(['Tags'])]), null);
    assert.deepEqual(d.log, view === 'Tags' ? [APP, ['refresh', 'tags']] : [APP], view);
    d.log.length = 0;
    await d.screen.written([], true); // some changes are missing: all may have changed
    assert.deepEqual(d.log, [APP, ['refresh', view.toLowerCase()]], view);
    assert.equal(d.view, view);
  }
  // the Library: the list without the Add papers panel, which no change touches
  const d = await dashboard().start();
  await d.screen.written([wrote(['Tags'])]);
  assert.deepEqual(d.log, [APP]);
  d.log.length = 0;
  await d.screen.written([cardSaved('2099_A_one')]);
  assert.deepEqual(d.log, [APP, ['refresh', 'library']]);
  assert.deepEqual(d.options.library, { ingest: false });
  // the Settings view shows nothing an agent can change
  const settings = await dashboard({ view: 'Settings' }).start();
  assert.equal(await settings.screen.written([cardSaved('2099_A_one')], true), null);
  assert.deepEqual(settings.log, [APP]);
});

// scenario: dashboard/Unsaved input survives a change of the base
test('a view with unsaved input is left as it is and reported out of date', async () => {
  for (const view of ['Issues', 'Tags', 'Authors'] as const) {
    const d = await dashboard({ view }).start();
    if (view === 'Issues') {
      await d.run('open_issue', { issue: 'first' });
      mounted(d.issues).ruling = 'keep both';
    } else mounted(d.other).unsaved = `the ${view} view has typed text`;
    d.log.length = 0;
    const stale = mounted(await d.screen.written([wrote([view])]));
    assert.equal(stale.view, view);
    assert.match(stale.reason, view === 'Issues' ? /ruling box of issue first/ : /has typed text/);
    assert.match(stale.reason, /it was left as it is/);
    assert.deepEqual(d.log, [APP]);
    // a change it does not show leaves it out of date while the input is there
    assert.deepEqual(await d.screen.written([wrote([])]), stale);
    if (view === 'Issues') {
      assert.equal(mounted(d.issues).ruling, 'keep both');
      mounted(d.issues).ruling = ''; // saved or cancelled
    } else mounted(d.other).unsaved = null;
    // once it is gone, any change loads the view again, and so does Reload (`all`)
    d.log.length = 0;
    assert.equal(await d.screen.written(view === 'Tags' ? [] : [wrote([])], view === 'Tags'), null);
    assert.deepEqual(d.log, [APP, ['refresh', view.toLowerCase()]]);
    d.log.length = 0;
    await d.screen.written([wrote([])]);
    assert.deepEqual(d.log, [APP], 'and then no longer');
  }
});

// scenario: dashboard/Unsaved input survives a change of the base
test('input typed while the new data is on its way stops it from being applied', async () => {
  const d = await dashboard({ view: 'Issues' }).start();
  await d.run('open_issue', { issue: 'first' });
  d.log.length = 0;
  d.during = (what) => {
    if (what === 'refresh issues') mounted(d.issues).ruling = 'just typed';
  };
  const stale = mounted(await d.screen.written([wrote(['Issues'])]));
  assert.match(stale.reason, /ruling box of issue first/);
  assert.deepEqual(d.log, [APP]);
  // the same for a card edit typed while the paper loads
  const p = await dashboard().start();
  await p.userOpens('2099_A_one');
  p.log.length = 0;
  p.during = (what) => {
    if (what === 'refresh paper') mounted(p.paper).dirty = true;
  };
  const paper = mounted(await p.screen.written([cardSaved('2099_A_one')]));
  assert.equal(paper.paper, '2099_A_one');
  assert.deepEqual(p.log, [APP, ['refresh', 'library']]);
});

// scenario: dashboard/Unsaved input survives a change of the base
test('under a paper with unsaved input the Library list is loaded again and the paper is not', async () => {
  const d = await dashboard().start();
  await d.userOpens('2099_A_one', { dirty: true });
  d.log.length = 0;
  const stale = mounted(await d.screen.written([cardSaved('2099_A_one')]));
  assert.deepEqual([stale.view, stale.paper], ['Library', '2099_A_one']);
  assert.match(stale.reason, /card edit form of A_2099 has unsaved changes; it was left as it is/);
  assert.deepEqual(d.log, [APP, ['refresh', 'library']]);
  assert.equal(mounted(d.paper).dirty, true);
  // another paper's change does not make this one current again
  assert.deepEqual(await d.screen.written([cardSaved('2098_B_two')]), stale);
  // once the user has saved or cancelled, the next change loads the paper, whatever it shows
  mounted(d.paper).dirty = false;
  d.log.length = 0;
  assert.equal(await d.screen.written([wrote(['Tags'])]), null);
  assert.deepEqual(d.log, [APP, ['refresh', 'library'], ['refresh', 'paper']]);
  // once it is closed, nothing on screen is out of date
  mounted(d.paper).dirty = true;
  assert.notEqual(await d.screen.written([cardSaved('2099_A_one')]), null);
  mounted(d.library).open = null;
  await d.flush();
  d.log.length = 0;
  assert.equal(await d.screen.written([wrote(['Tags'])]), null);
  assert.deepEqual(d.log, [APP]);
});

// scenario: dashboard/Change by an agent is loaded
test('a paper without unsaved input is loaded again when its own card changed, keeping its text', async () => {
  const d = await dashboard().start();
  await d.userOpens('2099_A_one');
  d.log.length = 0;
  await d.screen.written([cardSaved('2098_B_two')]);
  assert.deepEqual(d.log, [APP, ['refresh', 'library']]);
  d.log.length = 0;
  assert.equal(await d.screen.written([cardSaved('2098_B_two'), cardSaved('2099_A_one')]), null);
  assert.deepEqual(d.log, [APP, ['refresh', 'library'], ['refresh', 'paper']]);
  assert.deepEqual(d.options.paper, { text: false });
});

test('a confirmed change of several cards reloads the open paper when it is one of them', async () => {
  const d = await dashboard().start();
  await d.userOpens('2099_A_one');
  d.log.length = 0;
  const renamed = (papers: string[]): LinkChange => wrote(['Library', 'Tags'], { papers });
  await d.screen.written([renamed(['2098_B_two'])]);
  assert.deepEqual(d.log, [APP, ['refresh', 'library']]);
  d.log.length = 0;
  assert.equal(await d.screen.written([renamed(['2098_B_two', '2099_A_one'])]), null);
  assert.deepEqual(d.log, [APP, ['refresh', 'library'], ['refresh', 'paper']]);
  // unless it holds unsaved input
  mounted(d.paper).dirty = true;
  d.log.length = 0;
  const stale = mounted(await d.screen.written([renamed(['2099_A_one'])]));
  assert.deepEqual([stale.view, stale.paper], ['Library', '2099_A_one']);
  assert.equal(mounted(d.paper).dirty, true);
});

test('a confirmed Ingest run makes the Add papers panel read the run status, and scan nothing', async () => {
  const d = await dashboard().start();
  d.views.register('ingest', {
    ready: () => Promise.resolve(),
    refresh: () => Promise.resolve(),
    status: () => Promise.resolve(d.log.push(['status', 'ingest'])),
  });
  await d.screen.written([wrote(['Tags'])]);
  assert.deepEqual(d.log, [APP]);
  d.log.length = 0;
  await d.screen.written([wrote(['Library', 'Ingest'])]);
  assert.deepEqual(d.log, [APP, ['refresh', 'library'], ['status', 'ingest']]);
  assert.deepEqual(d.options.library, { ingest: false }, 'no scan');
});

test("a change of the viewer used last reloads the open paper's viewers, also under unsaved input", async () => {
  const d = await dashboard().start();
  await d.userOpens('2099_A_one', { dirty: true });
  d.log.length = 0;
  assert.equal(await d.screen.written([wrote([], { viewers: true })]), null);
  assert.deepEqual(d.log, [APP, ['viewers']]);
});

test('a view that cannot be loaded again is reported until the user goes elsewhere', async () => {
  const d = await dashboard({ view: 'Tags' }).start();
  mounted(d.other).refreshFailure = 'HTTP 500';
  const stale = mounted(await d.screen.written([wrote(['Tags'])]));
  assert.deepEqual(stale, { view: 'Tags', paper: null, reason: 'it could not be loaded again: HTTP 500' });
  d.screen.forget();
  assert.equal(await d.screen.written([wrote([])]), null);
  // also without being told: what left the screen is loaded anew when it comes back
  await d.screen.written([wrote(['Tags'])]);
  d.view = 'Tasks';
  await d.flush();
  assert.equal(await d.screen.written([wrote([])]), null);
});

test('a view left while it loads again is not reported', async () => {
  const d = await dashboard({ view: 'Issues' }).start();
  d.during = async (what) => {
    if (what !== 'refresh issues') return;
    d.view = 'Tags';
    await d.flush();
  };
  assert.equal(await d.screen.written([wrote(['Issues'])]), null);
});

test('what the agent does forgets a pending Add papers click, so that no scan removes old uploads', async () => {
  const d = await dashboard().start();
  await d.screen.written([wrote([])]);
  assert.equal(d.dropped, 1);
  await d.run('refresh');
  await d.run('view', { view: 'Library' });
  assert.equal(d.dropped, 3);
  await d.run('state'); // reading moves nothing
  assert.equal(d.dropped, 3);
});
