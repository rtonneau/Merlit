// What the App window's menu bar does in the page (crates/app/src/menu.rs has the menu; the window
// sends `merlitCommand(id)`, src/appWindow.ts). Each command does what the control of the page
// does, through the same code: the nav button, the view's own button, the Settings form's save.
// `PAGE_COMMANDS` is the ids the window leaves to the page: a test of menu.rs reads this list.

import type { Target } from './appWindow.js';
import type { Entry } from './collections/collections.js';
import type { SettingsView } from './generated/api.js';
import type { ViewName, Views } from './screen/index.js';

export const PAGE_COMMANDS = [
  'file.add_papers',
  'file.settings',
  'edit.find',
  'view.library',
  'view.issues',
  'view.tasks',
  'view.tags',
  'view.references',
  'view.authors',
  'view.semantic',
  'view.maintenance',
  'view.log',
  'view.theme.system',
  'view.theme.light',
  'view.theme.dark',
  'view.reload',
  'tools.scan',
  'tools.make_tasks',
  'tools.fetch_authors',
  'tools.check',
  'tools.rebuild',
  'tools.vectors',
  'tools.templates',
  'tools.link',
] as const;
export type PageCommand = (typeof PAGE_COMMANDS)[number];

export type Theme = 'system' | 'light' | 'dark';

/** The command of the menu (and of the nav bar) that opens a view. */
export function viewCommand(view: ViewName | 'Add papers'): PageCommand {
  if (view === 'Add papers') return 'file.add_papers';
  if (view === 'Settings') return 'file.settings';
  return `view.${view.toLowerCase()}` as PageCommand;
}

/** What the commands need of the App. */
export interface MenuApp {
  views: Views;
  view(): ViewName;
  /** The nav button (`'Add papers'`: the Library with its panel open); the Library opens on `entry`, else on all papers. */
  go(view: ViewName | 'Add papers', entry?: Entry): void;
  /** Whether the Add papers panel shows. */
  panel(): boolean;
  /** Hide the panel: nothing else changes, and an upload or a run goes on. */
  closePanel(): void;
  /** Switch view without the nav button's reset of the Library. */
  show(view: ViewName): void;
  /** The Library with this paper open. */
  openPaper(folder: string): void;
  /** The References view on this Listed reference only. */
  openReference(key: string): void;
  /** Applies the pending changes to the page. */
  flush(): Promise<void>;
  /** Why leaving the view on screen would lose input, or null. */
  unsaved(): string | null;
  /** Why reloading the page would lose input, or null. */
  unsavedAll(): string | null;
  /** The question of leaving with unsaved input: true to go on. */
  ask(reason: string): Promise<boolean>;
  reload(): void;
  setTheme(theme: Theme): Promise<void>;
  /** Pause the Dashboard link, or resume it when it is paused. */
  toggleLink(): Promise<void>;
}

/** A click on an entry of the side bar: the Library on its papers. Asks first when that leaves input, as the Library's button does. */
export async function openEntry(app: MenuApp, entry: Entry): Promise<void> {
  const unsaved = app.unsaved();
  if (unsaved === null || (await app.ask(unsaved))) app.go('Library', entry);
}

/** Show a work, as asked in the Word pane. Asks first when that leaves input; what is on screen already stays as it is. */
export async function openTarget(app: MenuApp, target: Target): Promise<void> {
  if ('paper' in target) {
    if (app.view() === 'Library' && app.views.get('paper')?.folder === target.paper) return;
  } else if (app.view() === 'References') {
    // only its filter changes: what is typed there stays
    app.openReference(target.reference);
    return;
  }
  const unsaved = app.unsaved();
  if (unsaved !== null && !(await app.ask(unsaved))) return;
  if ('paper' in target) app.openPaper(target.paper);
  else app.openReference(target.reference);
}

/** Save the theme with the other machine settings as they are (the Settings form's save sends all of them). */
export async function saveTheme(
  theme: Theme,
  fetchJson: typeof fetch = (input, init) => fetch(input, init),
): Promise<void> {
  const got = await fetchJson('/api/settings');
  if (!got.ok) throw new Error('cannot read the settings: HTTP ' + String(got.status));
  const { settings } = (await got.json()) as SettingsView;
  const put = await fetchJson('/api/settings', {
    method: 'PUT',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ ...settings, theme }),
  });
  if (!put.ok) {
    const d = (await put.json().catch(() => null)) as { error?: string } | null;
    throw new Error(d?.error ?? 'cannot save the theme: HTTP ' + String(put.status));
  }
}

/** The command that runs for each id; it ends once it has done its part (it does not wait for a run it starts). */
export function createMenuCommands(app: MenuApp): (id: string) => Promise<void> {
  /** Goes on unless the user declines to lose `unsaved`. */
  const keep = async (unsaved: string | null) => unsaved === null || (await app.ask(unsaved));

  /** A view of the page, as its nav button; asks first when that leaves input. False when declined. */
  async function open(view: ViewName | 'Add papers'): Promise<boolean> {
    // The Library and Add papers buttons also close an open paper and clear the filters.
    const leaves = view === 'Library' || view === 'Add papers' || app.view() !== view;
    if (leaves && !(await keep(app.unsaved()))) return false;
    app.go(view);
    await app.flush();
    return true;
  }

  /** The controls of a mounted view, once its data is there. */
  async function ready<N extends 'library' | 'tasks' | 'authors' | 'maintenance'>(name: N) {
    const controls = app.views.get(name);
    if (!controls) throw new Error(`the ${name} view is not on screen`);
    await controls.ready();
    return controls;
  }

  /** Add papers on the Library with no paper open: the panel on screen. */
  const panelShows = () => app.view() === 'Library' && !app.views.get('paper') && app.panel();

  const maintenance = (command: 'check' | 'rebuild' | 'vectors' | 'templates') => async () => {
    if (await open('Maintenance')) (await ready('maintenance')).run(command);
  };
  const showing = (view: ViewName | 'Add papers') => async () => {
    await open(view);
  };
  const theme = (t: Theme) => async () => {
    await app.setTheme(t);
  };

  const commands: Record<PageCommand, () => Promise<void>> = {
    // A second click only hides the panel: no reset of the Library, nothing lost, so no question.
    'file.add_papers': async () => {
      if (panelShows()) app.closePanel();
      else await open('Add papers');
    },
    'file.settings': showing('Settings'),
    'edit.find': async () => {
      if (!(await keep(app.unsaved()))) return;
      if (app.view() !== 'Library') {
        app.show('Library');
        await app.flush();
      }
      await (await ready('library')).focusSearch();
    },
    'view.library': showing('Library'),
    'view.issues': showing('Issues'),
    'view.tasks': showing('Tasks'),
    'view.tags': showing('Tags'),
    'view.references': showing('References'),
    'view.authors': showing('Authors'),
    'view.semantic': showing('Semantic'),
    'view.maintenance': showing('Maintenance'),
    'view.log': showing('Log'),
    'view.theme.system': theme('system'),
    'view.theme.light': theme('light'),
    'view.theme.dark': theme('dark'),
    'view.reload': async () => {
      if (await keep(app.unsavedAll())) app.reload();
    },
    // shortcut: a panel that is already scanned is scanned a second time; the panel's own Scan button has no control to call.
    'tools.scan': async () => {
      if (panelShows() || (await open('Add papers'))) await app.views.get('ingest')?.refresh(() => {});
    },
    'tools.make_tasks': async () => {
      if (await open('Tasks')) await (await ready('tasks')).makeFromIssues();
    },
    'tools.fetch_authors': async () => {
      if (await open('Authors')) await (await ready('authors')).fetchAll();
    },
    'tools.check': maintenance('check'),
    'tools.rebuild': maintenance('rebuild'),
    'tools.vectors': maintenance('vectors'),
    'tools.templates': maintenance('templates'),
    'tools.link': () => app.toggleLink(),
  };

  return async (id) => {
    if (Object.hasOwn(commands, id)) await commands[id as PageCommand]();
  };
}
