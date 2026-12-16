import { test } from 'vitest';
import assert from 'node:assert/strict';
import { PAGE_COMMANDS, createMenuCommands, openEntry, saveTheme, viewCommand, type MenuApp, type PageCommand } from '../src/menuCommands.js';
import { createViews, type ViewName } from '../src/screen/index.js';

/** An App that records what the page's controls were asked to do. */
function setup(unsaved: string | null = null, answer = true) {
  const log: string[] = [];
  const state = { view: 'Library' as ViewName };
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
    go(view, entry) { log.push('go ' + view + (entry ? ' ' + JSON.stringify(entry) : '')); state.view = view === 'Add papers' ? 'Library' : view; },
    show(view) { log.push('show ' + view); state.view = view; },
    flush: () => Promise.resolve(),
    unsaved: () => unsaved,
    unsavedAll: () => unsaved,
    ask(reason) { questions.push(reason); return Promise.resolve(answer); },
    reload() { log.push('reload'); },
    setTheme(t) { log.push('theme ' + t); return Promise.resolve(); },
    toggleLink() { log.push('link'); return Promise.resolve(); },
  };
  return { app, run: createMenuCommands(app), log, questions, state };
}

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
    'view.authors': ['go Authors'],
    'view.semantic': ['go Semantic'],
    'view.maintenance': ['go Maintenance'],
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
  const views = ['Library', 'Issues', 'Tasks', 'Tags', 'Authors', 'Semantic', 'Maintenance', 'Settings', 'Add papers'] as const;
  for (const v of views) assert.ok((PAGE_COMMANDS as readonly string[]).includes(viewCommand(v)), v);
});
