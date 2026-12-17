import { test } from 'vitest';
import assert from 'node:assert/strict';
import { PAGE_COMMANDS, createMenuCommands, openEntry, openTarget, saveTheme, viewCommand, type MenuApp, type PageCommand } from '../src/menuCommands.js';
import { createViews, type ViewName } from '../src/screen/index.js';

/** An App that records what the page's controls were asked to do. */
function setup(unsaved: string | null = null, answer = true) {
  const log: string[] = [];
  const state = { view: 'Library' as ViewName, panel: false };
  const views = createViews();
  const ready = () => Promise.resolve();
  const refresh = () => Promise.resolve();
  views.register('library', {
    ready, refresh,
    state: () => ({ folder: null, filters: { tag: '', author: '', year: '', text: '' }, search: null }),
    editing: () => null, take() {}, setFilters() {}, search: () => Promise.reject(new Error('no')), openPaper() {},
    focusSearch: () => { log.push('focusSearch'); return Promise.resolve(); },
  });
  views.register('ingest', { refresh: () => { log.push('ingest.refresh'); return Promise.resolve(); } });
  views.register('tasks', { ready, refresh, makeFromIssues: () => { log.push('makeFromIssues'); return Promise.resolve(); } });
  views.register('authors', { ready, refresh, fetchAll: () => { log.push('fetchAll'); return Promise.resolve(); } });
  views.register('maintenance', { ready, refresh, run: (c) => { log.push('run ' + c); } });
  const questions: string[] = [];
  const app: MenuApp = {
    views,
    view: () => state.view,
    go(view, entry) {
      log.push('go ' + view + (entry ? ' ' + JSON.stringify(entry) : ''));
      state.view = view === 'Add papers' ? 'Library' : view;
      state.panel = view === 'Add papers'; // the App: Add papers opens the panel, any other button closes it
    },
    panel: () => state.panel,
    closePanel() { log.push('closePanel'); state.panel = false; },
    show(view) { log.push('show ' + view); state.view = view; },
    openPaper(folder) { log.push('paper ' + folder); state.view = 'Library'; },
    openReference(key) { log.push('reference ' + key); state.view = 'References'; },
    flush: () => Promise.resolve(),
    unsaved: () => unsaved,
    unsavedAll: () => unsaved,
    ask(reason) { questions.push(reason); return Promise.resolve(answer); },
    reload() { log.push('reload'); },
    setTheme(t) { log.push('theme ' + t); return Promise.resolve(); },
    toggleLink() { log.push('link'); return Promise.resolve(); },
  };
  return { app, views, run: createMenuCommands(app), log, questions, state };
}

// scenario: word-citations/Pane opens the paper in Merlit
test('a work asked for in Word opens, after the question when something typed would be lost', async () => {
  const free = setup();
  await openTarget(free.app, { paper: '2020_Doe' });
  await openTarget(free.app, { reference: 'Roe_2005' });
  assert.deepEqual([free.log, free.questions], [['paper 2020_Doe', 'reference Roe_2005'], []]);
  for (const target of [{ paper: '2020_Doe' }, { reference: 'Roe_2005' }]) {
    const kept = setup('a ruling', false);
    await openTarget(kept.app, target);
    assert.deepEqual([kept.log, kept.questions], [[], ['a ruling']]);
    const left = setup('a ruling', true);
    await openTarget(left.app, target);
    assert.equal(left.log.length, 1);
  }
});

test('the paper on screen and the References view keep what is typed, with no question', async () => {
  const t = setup('typed');
  t.views.register('paper', { folder: '2020_Doe' } as never);
  await openTarget(t.app, { paper: '2020_Doe' });
  assert.deepEqual([t.log, t.questions], [[], []]);
  t.state.view = 'References';
  await openTarget(t.app, { reference: 'Roe_2005' });
  assert.deepEqual([t.log, t.questions], [['reference Roe_2005'], []]);
});

// scenario: desktop-app/Menu command acts on the Dashboard
test('every page command does what its control does', async () => {
  const expected: Record<PageCommand, string[]> = {
    'file.add_papers': ['go Add papers'],
    'file.settings': ['go Settings'],
    'edit.find': ['show Library', 'focusSearch'],
    'view.library': ['go Library'],
    'view.issues': ['go Issues'],
    'view.tasks': ['go Tasks'],
    'view.tags': ['go Tags'],
    'view.references': ['go References'],
    'view.authors': ['go Authors'],
    'view.semantic': ['go Semantic'],
    'view.maintenance': ['go Maintenance'],
    'view.log': ['go Log'],
    'view.theme.system': ['theme system'],
    'view.theme.light': ['theme light'],
    'view.theme.dark': ['theme dark'],
    'view.reload': ['reload'],
    'tools.scan': ['go Add papers', 'ingest.refresh'],
    'tools.make_tasks': ['go Tasks', 'makeFromIssues'],
    'tools.fetch_authors': ['go Authors', 'fetchAll'],
    'tools.check': ['go Maintenance', 'run check'],
    'tools.rebuild': ['go Maintenance', 'run rebuild'],
    'tools.vectors': ['go Maintenance', 'run vectors'],
    'tools.templates': ['go Maintenance', 'run templates'],
    'tools.link': ['link'],
  };
  for (const id of PAGE_COMMANDS) {
    const t = setup();
    // From another view, so that Find shows the Library.
    t.state.view = 'Tags';
    await t.run(id);
    assert.deepEqual(t.log, expected[id], id);
    assert.deepEqual(t.questions, [], id);
  }
});

test('an id the page does not know does nothing', async () => {
  const t = setup();
  await t.run('constructor');
  await t.run('nope');
  assert.deepEqual(t.log, []);
});

// scenario: dashboard/Second click closes the panel
test('Add papers closes an open panel with no question and no reset, and opens it again', async () => {
  const t = setup('a smart filter is being edited', false);
  t.state.panel = true;
  await t.run('file.add_papers');
  assert.deepEqual(t.log, ['closePanel']);
  assert.deepEqual(t.questions, []);
  assert.equal(t.state.panel, false);
  // A closed panel opens: from the Library the button leaves nothing to keep only without input.
  const free = setup();
  await free.run('file.add_papers');
  assert.deepEqual(free.log, ['go Add papers']);
  assert.equal(free.state.panel, true);
  await free.run('file.add_papers');
  assert.deepEqual(free.log, ['go Add papers', 'closePanel']);
  await free.run('file.add_papers');
  assert.deepEqual(free.log, ['go Add papers', 'closePanel', 'go Add papers']);
});

// scenario: dashboard/Add papers opens from elsewhere
test('Add papers opens the panel from another view or from an open paper', async () => {
  const other = setup();
  other.state.view = 'Issues';
  other.state.panel = true; // as if left open
  await other.run('file.add_papers');
  assert.deepEqual(other.log, ['go Add papers']);
  const paper = setup();
  paper.state.panel = true;
  paper.views.register('paper', { folder: 'a', state: () => null, refresh: () => Promise.resolve() } as never);
  await paper.run('file.add_papers');
  assert.deepEqual(paper.log, ['go Add papers']);
});

// scenario: dashboard/Unsaved input is kept from the nav bar
test('Add papers that leaves a view asks first; the Library button closes the panel through go', async () => {
  const t = setup('typed', false);
  t.state.view = 'Tags';
  await t.run('file.add_papers');
  assert.deepEqual(t.log, []);
  assert.deepEqual(t.questions, ['typed']);
  const lib = setup();
  lib.state.panel = true;
  await lib.run('view.library');
  assert.deepEqual(lib.log, ['go Library']);
  assert.equal(lib.state.panel, false);
});

// scenario: dashboard/Second click closes the panel
test('Scan keeps an open panel open and scans it, or opens it', async () => {
  const open = setup('typed', false);
  open.state.panel = true;
  await open.run('tools.scan');
  assert.deepEqual(open.log, ['ingest.refresh']);
  assert.deepEqual(open.questions, []);
  assert.equal(open.state.panel, true);
  const closed = setup();
  await closed.run('tools.scan');
  assert.deepEqual(closed.log, ['go Add papers', 'ingest.refresh']);
});

// scenario: desktop-app/Unsaved input is kept from a menu command
test('a command that leaves or reloads unsaved input asks first, and cancelling keeps both', async () => {
  const leaving: string[] = [
    'file.add_papers', 'file.settings', 'edit.find', 'view.library', 'view.tags', 'view.reload',
    'tools.scan', 'tools.make_tasks', 'tools.fetch_authors', 'tools.check', 'tools.vectors',
  ];
  for (const id of leaving) {
    const declined = setup('the ruling box has unsaved text', false);
    await declined.run(id);
    assert.deepEqual(declined.log, [], id);
    assert.deepEqual(declined.questions, ['the ruling box has unsaved text'], id);
    const accepted = setup('the ruling box has unsaved text', true);
    await accepted.run(id);
    assert.ok(accepted.log.length > 0, id);
    assert.equal(accepted.questions.length, 1, id);
  }
});

test('a command that leaves nothing does not ask', async () => {
  for (const id of ['view.theme.dark', 'tools.link'] as const) {
    const t = setup('typed', false);
    await t.run(id);
    assert.equal(t.log.length, 1, id);
    assert.deepEqual(t.questions, [], id);
  }
  // The view already on screen is not left by its own item (the Library's button also resets, so it asks).
  const t = setup('typed', false);
  t.state.view = 'Tags';
  await t.run('view.tags');
  assert.deepEqual(t.log, ['go Tags']);
  assert.deepEqual(t.questions, []);
});

// scenario: dashboard/Entry opens the Library on its papers
test('an entry of the side bar opens the Library on it, and asks first when input would be lost', async () => {
  for (const view of ['Library', 'Issues'] as const) {
    const free = setup();
    free.state.view = view;
    await openEntry(free.app, { collection: 'flash' });
    assert.deepEqual(free.log, ['go Library {"collection":"flash"}']);
    assert.deepEqual(free.questions, []);
    const declined = setup('typed', false);
    declined.state.view = view;
    await openEntry(declined.app, { entry: 'recent' });
    assert.deepEqual(declined.log, []);
    assert.deepEqual(declined.questions, ['typed']);
    const accepted = setup('typed', true);
    await openEntry(accepted.app, { entry: 'recent' });
    assert.deepEqual(accepted.log, ['go Library {"entry":"recent"}']);
  }
});

// scenario: desktop-app/Menu command acts on the Dashboard
test('the theme is saved with the other settings kept', async () => {
  const calls: { url: string; init?: RequestInit }[] = [];
  const stored = { pdfcraft_exe: 'C:/pdfcraft.exe', viewers: [{ name: 'v', exe: 'x' }], last_viewer: 'v', crossref_mailto: 'a@b.org', theme: 'light' };
  const fetchJson = ((url: string, init?: RequestInit) => {
    calls.push({ url, init });
    return Promise.resolve(Response.json(init ? {} : { settings: stored }));
  }) as typeof fetch;
  await saveTheme('dark', fetchJson);
  assert.equal(calls[1]?.init?.method, 'PUT');
  assert.deepEqual(JSON.parse(calls[1]?.init?.body as string), { ...stored, theme: 'dark' });
});

test('a theme the server refuses is reported', async () => {
  const fetchJson = ((_: string, init?: RequestInit) =>
    Promise.resolve(init ? Response.json({ error: 'bad theme' }, { status: 422 }) : Response.json({ settings: {} }))) as typeof fetch;
  await assert.rejects(saveTheme('dark', fetchJson), /bad theme/);
});

// scenario: dashboard/Tab opens its view
test('every nav tab, Add papers and Settings has a page command', () => {
  const views = ['Library', 'Issues', 'Tasks', 'Tags', 'References', 'Authors', 'Semantic', 'Maintenance', 'Log', 'Settings', 'Add papers'] as const;
  for (const v of views) assert.ok((PAGE_COMMANDS as readonly string[]).includes(viewCommand(v)), v);
});
