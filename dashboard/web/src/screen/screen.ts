// What the agent's screen commands do in the desktop tab, and what it reads of the screen
// (ADR 0008). src/link receives the commands and answers them; the server side is src/link.rs.
//
// The views that are mounted register their controls here (`createViews`): `library`, `paper`
// (the open paper), `ingest` (the Library's Add papers panel, refreshed with it; its `status`
// reads the run's status only, after a confirmed Ingest run: change view "Ingest"), `issues`,
// `tasks`, `tags`, `references`, `authors`, `semantic`, `maintenance`, `settings`.
//
// Commands (`args`) and their results; `screen` is the state below, without `selection`:
//
//   view        { view }            { screen }   as the header's nav button
//   filter      { tag?, author?, year?, text? }  { screen }   those given are set, "" clears one
//   search      { text }            { screen, total, indexedFiles, hits: [{ file, paper, kind,
//                                     page, before, matched, after }] }
//   open_collection { collection (id) }  { screen }   as a click on it in the side bar
//   open_paper  { paper (folder or key), page?, tab? (card|text|bibliography),
//                 part? (main|supplement) }      { screen }
//   open_issue  { issue }           { screen }
//   refresh     {}                  { screen }
//   state       {}                  the state:
//     { view, paper: { folder, key, tab, part, pdfPage, textPage } | null,
//       entry: { entry: all|recent|uncollected, name } | { collection: id, name } | null,
//       filters: { tag, author, year, text } | null, search: { text, total, shown } | null,
//       issue: id | null, unsaved: reason | null,
//       selection: { pane: card|text|bibliography, text, truncated } | null }
//
// `entry` is the entry of the side bar the Library shows. `filter` and `search` keep it and act in
// its papers only; they are refused while the user edits the saved filters of a Smart collection,
// which the filter controls then hold. `view` Library opens All papers.
//
// A command checks what it names before it moves the screen. It throws an error: with
// `refused: true` (`refused`) when it will not run (unknown target or argument, unsaved input),
// without when it tried and could not. `check()` throws once the command is no longer wanted
// (paused, too late, channel lost); it is called right before the screen changes, together with
// the unsaved-input test and with no `await` between them and the change.
//
// After the agent changed the base (src/link, `onWrites`), `written` loads again what the view on
// screen shows of it, through the same `refresh` controls. It never discards input: a view that
// holds unsaved input is left as it is, and is reported as out of date.

import type { Entry } from '../collections/index.js';
import type { CollectionList, Hit, Issue, IssueList, Library, Paper, SearchResult } from '../generated/api.js';
import type { LinkChange } from '../link/index.js';
import type { CommandName } from '../maintenance/maintenance.js';

export const VIEWS = ['Library', 'Issues', 'Tasks', 'Tags', 'References', 'Authors', 'Semantic', 'Maintenance', 'Log', 'Settings'] as const;
/** A view of the header's nav. */
export type ViewName = (typeof VIEWS)[number];

/** Called right before a command changes the screen; throws once the command is no longer wanted. */
export type Check = () => void;

/** The controls every mounted view registers. */
export interface ViewControls {
  /** Resolves once the view's data is there; rejects when it could not load. */
  ready(): Promise<void>;
  /** Why leaving the view would lose input, or null. */
  unsaved?(): string | null;
  /** Loads the view's data again, keeping what was typed in it, or refuses. */
  refresh(check: Check, options?: Record<string, unknown>): Promise<void>;
}

/**
 * A paper of the Library list (`GET /api/papers`): what the screen commands read of the generated
 * `Paper`.
 */
export type PaperEntry = Pick<Paper, 'folder' | 'key' | 'tags'> & Partial<Pick<Paper, 'year' | 'authors'>>;

/** `GET /api/papers`. */
export interface PapersList {
  papers: PaperEntry[];
  errors: Library['errors'];
}

/** `GET /api/issues`: what the screen commands read of the generated `IssueList`. */
export interface IssuesList {
  issues: (Pick<Issue, 'id'> & Partial<Pick<Issue, 'status'>>)[];
  errors: IssueList['errors'];
}

export interface LibraryFilters {
  tag: string;
  author: string;
  year: string;
  text: string;
}

/** One hit of a full-text search, as the server sends it. */
export type SearchHit = Hit;

export interface LibraryControls extends ViewControls {
  state(): {
    folder: string | null;
    filters: LibraryFilters;
    search: { text: string; total: number; shown: number } | null;
  };
  /** Why the filter controls are the user's for now (the saved filters of a Smart collection are edited in them), or null. */
  editing(): string | null;
  take(list: PapersList): void;
  setFilters(filters: Partial<LibraryFilters>): void;
  search(text: string): Promise<Pick<SearchResult, 'total' | 'indexed_files' | 'hits'>>;
  openPaper(to: { folder: string; page: number; si: boolean; tab: string }): void;
  /** Closes an open paper and puts the cursor in the search box (Edit > Find in library). */
  focusSearch(): Promise<void>;
}

export interface PaperControls extends ViewControls {
  readonly folder: string;
  state(): { folder: string; key: string | null; tab: string; si: boolean; page: number; textPage: number };
  show(to: { tab?: string; si?: boolean; page?: number }): void;
  reloadViewers?(): void;
}

export interface IssuesControls extends ViewControls {
  state(): { issue: string | null };
  open(id: string, list: IssuesList, check: Check): Promise<void>;
}

/** The Add papers panel: refreshed with the Library, never waited on by itself (no `ready`). */
export interface IngestControls extends Omit<ViewControls, 'ready'> {
  ready?(): Promise<void>;
  status?(): Promise<unknown>;
}

/** What the menu bar does in a view, as the view's own control would (src/menuCommands). */
export interface TasksControls extends ViewControls {
  makeFromIssues(): Promise<void>;
}
export interface AuthorsControls extends ViewControls {
  fetchAll(): Promise<void>;
}
export interface MaintenanceControls extends ViewControls {
  /** As the command's Run button: asks first for the Vector cache and the template files. */
  run(command: CommandName): void;
}
export interface SettingsControls extends ViewControls {
  /** The theme was saved elsewhere: the form follows, so that its Save does not put the old one back. */
  themed(theme: string): void;
}

/** The controls by the name they register under. */
export interface ViewRegistry {
  library: LibraryControls;
  paper: PaperControls;
  issues: IssuesControls;
  ingest: IngestControls;
  tasks: TasksControls;
  tags: ViewControls;
  references: ViewControls;
  authors: AuthorsControls;
  semantic: ViewControls;
  maintenance: MaintenanceControls;
  log: ViewControls;
  settings: SettingsControls;
}
/** Most characters of highlighted text a screen read returns. */
export const SELECTION_MAX = 4000;

/** The paper view's tabs: the name in commands and state -> the view's own id. */
const TABS: Record<string, string> = { card: 'card', text: 'text', bibliography: 'refs' };
const FILTERS = ['tag', 'author', 'year', 'text'] as const;

const nameOf = <V extends ViewName>(view: V): Lowercase<V> => view.toLowerCase() as Lowercase<V>;

/** A screen command: it runs with its arguments and a `check`. */
type Command = (args: Args, check: Check) => Promise<unknown>;

/** An entry of the side bar, and the name it shows. */
export type NamedEntry = Entry & { name: string };

/** What a screen read returns (without `selection`). */
export interface ScreenState {
  view: ViewName;
  paper: {
    folder: string;
    key: string | null;
    tab: string;
    part: 'main' | 'supplement';
    pdfPage: number;
    textPage: number;
  } | null;
  /** The open entry of the side bar; null outside the Library. */
  entry: NamedEntry | null;
  filters: LibraryFilters | null;
  search: { text: string; total: number; shown: number } | null;
  issue: string | null;
  unsaved: string | null;
}

/** What on screen is older than a change of the agent. */
export interface Outdated {
  view: ViewName;
  paper: string | null;
  reason: string;
}

/** The App, as the screen commands drive it. */
export interface ScreenApp {
  view(): ViewName;
  go(view: ViewName): void;
  show(view: ViewName): void;
  /** The entry of the side bar the Library shows, also while another view is on screen. */
  entry(): NamedEntry;
  /** As a click on this Collection of the side bar; `list` is the one it was found in. */
  openCollection(id: string, list: CollectionList): void;
  refresh(): void;
  dropAddClick?(): void;
}

export interface ScreenOptions {
  views: Views;
  app: ScreenApp;
  flush: () => Promise<void>;
  fetch: (url: string) => Promise<{ ok: boolean; status: number; json(): Promise<unknown> }>;
  selection?: () => Selection | null;
  pane?: () => HTMLElement | null;
}

export interface Screen {
  run(name: string, args?: Args | null, check?: Check): Promise<unknown>;
  written(writes: LinkChange[], all?: boolean): Promise<Outdated | null>;
  forget(): void;
  /** Why leaving what is on screen would lose input, or null. */
  unsaved(): string | null;
}

/** The error of a command (or of a view's `refresh`) that will not run. */
export function refused(reason: string): Error & { refused: boolean } {
  return Object.assign(new Error(reason), { refused: true });
}

/** The registry of the mounted views' controls. */
export interface Views {
  register<N extends keyof ViewRegistry>(name: N, controls: ViewRegistry[N]): () => void;
  get<N extends keyof ViewRegistry>(name: N): ViewRegistry[N] | null;
}

/** The controls of the mounted views, by name. */
export function createViews(): Views {
  const mounted = new Map<string, ViewRegistry[keyof ViewRegistry]>();
  return {
    /** Returns the function that takes them out again. */
    register(name, controls) {
      mounted.set(name, controls);
      return () => {
        // A newer view of the same name may have registered meanwhile.
        if (mounted.get(name) === controls) mounted.delete(name);
      };
    },
    get: (name) => (mounted.get(name) ?? null) as never,
  };
}

/** The text highlighted inside `pane` (an element with `data-pane`), cut to `max`, or null. */
export function highlighted(
  selection: Selection | null | undefined,
  pane: HTMLElement | null | undefined,
  max = SELECTION_MAX,
): { pane: string | undefined; text: string; truncated: boolean } | null {
  if (!selection || !pane || selection.isCollapsed) return null;
  const parts: string[] = [];
  for (let i = 0; i < selection.rangeCount; i++) {
    const range = selection.getRangeAt(i);
    if (!range.intersectsNode(pane)) continue;
    const startsIn = pane.contains(range.startContainer);
    const endsIn = pane.contains(range.endContainer);
    if (startsIn && endsIn) {
      // The selection's text has the line breaks seen on screen, which a range's text lacks.
      parts.push(selection.rangeCount === 1 ? selection.toString() : range.toString());
    } else {
      // Only the part inside the pane.
      const inside = range.cloneRange();
      if (!startsIn) inside.setStart(pane, 0);
      if (!endsIn) inside.setEnd(pane, pane.childNodes.length);
      parts.push(inside.toString());
    }
  }
  let text = parts.join('\n');
  if (!text.trim()) return null;
  const truncated = text.length > max;
  // Not between the two halves of a character.
  if (truncated) text = text.slice(0, max).replace(/[\uD800-\uDBFF]$/, '');
  return { pane: pane.dataset.pane, text, truncated };
}

function onlyArgs(args: Args, names: readonly string[]): void {
  for (const name of Object.keys(args)) {
    if (!names.includes(name)) {
      throw refused(`unknown argument "${name}"; this command takes ${names.join(', ') || 'none'}`);
    }
  }
}

function textArg(args: Args, name: string): string {
  const value = args[name];
  if (typeof value !== 'string' || !value.trim()) throw refused(`"${name}" must be a non-empty string`);
  return value.trim();
}

/** The arguments of a command. */
type Args = Record<string, unknown>;

const moved = (): Error =>
  new Error('the view changed while the command ran (did the user move?); read the screen and try again');

/**
 * `app`: `view()` (the current view), `go(view)` (the nav button), `show(view)` (switch without
 * resetting the view), `entry()` and `openCollection(id, list)` (the side bar), `refresh()` (the header's counts and tooltips) and `dropAddClick()`
 * (forget an Add papers click whose scan has not run, so that nothing the agent does leads to the
 * scan that removes old uploads). `flush` applies the pending changes to the page (Svelte's
 * `tick`). `selection` and `pane` give the browser's selection and the pane whose highlighted
 * text may be read.
 */
export function createScreen({
  views,
  app,
  flush,
  fetch,
  selection = () => null,
  pane = () => null,
}: ScreenOptions): Screen {
  async function get<T>(url: string): Promise<T> {
    const r = await fetch(url);
    const data = (await r.json().catch(() => null)) as (T & { error?: string }) | null;
    if (!r.ok || !data) throw new Error(data?.error ?? `${url}: HTTP ${String(r.status)}`);
    return data;
  }

  /** The controls of a view that must be mounted, once its data is there. */
  async function ready<N extends Exclude<keyof ViewRegistry, 'ingest'>>(name: N): Promise<ViewRegistry[N]> {
    const controls = views.get(name);
    if (!controls) throw moved();
    await controls.ready();
    if (views.get(name) !== controls) throw moved();
    return controls;
  }

  /** Why leaving what is on screen would lose input, or null. */
  function unsaved(): string | null {
    const view = app.view();
    // The Library holds input too: the filters of a Smart collection that are being edited.
    if (view === 'Library') return views.get('paper')?.unsaved?.() ?? views.get('library')?.unsaved?.() ?? null;
    return views.get(nameOf(view))?.unsaved?.() ?? null;
  }

  /** Right before a change that closes what is on screen. */
  function keepInput(check: Check): void {
    check();
    const why = unsaved();
    if (why) {
      throw refused(`it would discard unsaved input: ${why}; the user must save or cancel it first`);
    }
  }

  /** Right before a change of the Library's filters, which are the user's while a Smart collection is edited. */
  function keepFilters(controls: LibraryControls, check: Check): void {
    keepInput(check);
    const why = controls.editing();
    if (why) throw refused(why);
  }

  async function show<V extends ViewName>(view: V, check: Check): Promise<ViewRegistry[Lowercase<V>]> {
    if (app.view() !== view) {
      keepInput(check);
      app.show(view);
      await flush();
    }
    return ready(nameOf(view));
  }

  function state(): ScreenState {
    const view = app.view();
    const library = view === 'Library' ? views.get('library')?.state() : null;
    const paper = view === 'Library' ? views.get('paper')?.state() : null;
    return {
      view,
      paper: paper
        ? {
            folder: paper.folder,
            key: paper.key,
            tab: Object.keys(TABS).find((name) => TABS[name] === paper.tab) ?? paper.tab,
            part: paper.si ? 'supplement' : 'main',
            pdfPage: paper.page,
            textPage: paper.textPage,
          }
        : null,
      entry: view === 'Library' ? app.entry() : null,
      filters: library?.filters ?? null,
      search: library?.search ?? null,
      issue: (view === 'Issues' ? views.get('issues')?.state().issue : null) ?? null,
      unsaved: unsaved(),
    };
  }

  const commands: Record<string, Command> = {
    async view(args, check) {
      onlyArgs(args, ['view']);
      // String(): the same coercion as the JS version (a one-element array still matches).
      const wanted = String(args.view);
      const view = VIEWS.find((v) => v.toLowerCase() === wanted.toLowerCase());
      if (!view) throw refused(`unknown view ${JSON.stringify(args.view)}; the views are ${VIEWS.join(', ')}`);
      // The Library button closes an open paper; another view that is shown stays as it is.
      if (view !== app.view() || view === 'Library') keepInput(check);
      else check();
      app.go(view);
      await flush();
      await ready(nameOf(view));
      return { screen: state() };
    },

    async filter(args, check) {
      onlyArgs(args, FILTERS);
      const want: Partial<LibraryFilters> = {};
      for (const name of FILTERS) {
        let value = args[name];
        if (value === undefined || value === null) continue;
        if (name === 'year' && typeof value === 'number' && Number.isInteger(value)) value = String(value);
        if (typeof value !== 'string') throw refused(`"${name}" must be a string`);
        want[name] = value;
      }
      if (!Object.keys(want).length) throw refused('give at least one of tag, author, year, text ("" clears one)');
      const library = await get<PapersList>('/api/papers');
      const some = (matches: (p: PaperEntry) => boolean): boolean => library.papers.some(matches);
      const { tag, author, year } = want;
      if (tag && !some((p) => p.tags.includes(tag))) {
        const list = await get<{ tags: { name: string }[] }>('/api/tags');
        if (!list.tags.some((t) => t.name === tag)) throw refused(`unknown tag "${tag}"`);
      }
      if (author && !some((p) => (p.authors ?? []).includes(author))) {
        throw refused(`unknown author "${author}"; write it as the cards do ("Surname I.")`);
      }
      if (year && !some((p) => String(p.year) === year)) {
        throw refused(`no paper of the Library has the year "${year}"`);
      }
      const controls = await show('Library', check);
      keepFilters(controls, check);
      controls.take(library);
      controls.setFilters(want);
      await flush();
      return { screen: state() };
    },

    async search(args, check) {
      onlyArgs(args, ['text']);
      const text = textArg(args, 'text');
      const controls = await show('Library', check);
      keepFilters(controls, check);
      const found = await controls.search(text);
      await flush();
      if (views.get('library') !== controls || controls.state().folder) throw moved();
      return {
        screen: state(),
        total: found.total,
        indexedFiles: found.indexed_files,
        hits: found.hits.map(({ file, paper, kind, page, before, matched, after }: SearchHit) => ({
          file,
          paper,
          kind,
          page,
          before,
          matched,
          after,
        })),
      };
    },

    async open_collection(args, check) {
      onlyArgs(args, ['collection']);
      const id = textArg(args, 'collection');
      const list = await get<CollectionList>('/api/collections');
      if (!list.collections.some((c) => c.id === id)) throw refused(`unknown collection "${id}"; give the id of a Collection`);
      keepInput(check);
      app.openCollection(id, list);
      await flush();
      await ready('library');
      const { entry } = state();
      if (!entry || !('collection' in entry) || entry.collection !== id) throw moved();
      return { screen: state() };
    },

    async open_paper(args, check) {
      onlyArgs(args, ['paper', 'page', 'tab', 'part']);
      const wanted = textArg(args, 'paper');
      const rawPage = args.page ?? undefined;
      const rawTab = args.tab ?? undefined;
      const rawPart = args.part ?? undefined;
      if (rawPage !== undefined && !(typeof rawPage === 'number' && Number.isInteger(rawPage) && rawPage >= 1)) {
        throw refused('"page" must be a whole number from 1');
      }
      if (rawTab !== undefined && !(typeof rawTab === 'string' && Object.hasOwn(TABS, rawTab))) {
        throw refused(`unknown tab ${JSON.stringify(rawTab)}; the tabs are ${Object.keys(TABS).join(', ')}`);
      }
      if (rawPart !== undefined && rawPart !== 'main' && rawPart !== 'supplement') {
        throw refused('"part" must be main or supplement');
      }
      const page = rawPage;
      const tab = rawTab;
      const part = rawPart;
      const library = await get<PapersList>('/api/papers');
      const paper =
        library.papers.find((p) => p.folder === wanted) ?? library.papers.find((p) => p.key === wanted);
      if (!paper) {
        const broken = library.errors.find((e) => e.folder === wanted);
        throw refused(
          broken
            ? `the card of the paper "${wanted}" cannot be read: ${broken.error}`
            : `unknown paper "${wanted}"; give a folder or a key of the Library`,
        );
      }
      const detail = await get<{ si_file?: string | null }>('/api/papers/' + encodeURIComponent(paper.folder));
      if (part === 'supplement' && !detail.si_file) throw refused(`${paper.key} has no supplement`);

      const si = part === undefined ? undefined : part === 'supplement';
      const isOpen = (): boolean => app.view() === 'Library' && views.get('paper')?.folder === paper.folder;
      let opened = false;
      if (!isOpen()) {
        const controls = await show('Library', check);
        if (!isOpen()) {
          keepInput(check);
          controls.take(library);
          controls.openPaper({
            folder: paper.folder,
            page: page ?? 1,
            si: si ?? false,
            tab: TABS[tab ?? 'card'],
          });
          opened = true;
          await flush();
        }
      }
      const controls = await ready('paper');
      if (controls.folder !== paper.folder) throw moved();
      if (!opened) {
        // The paper that is on screen only moves: nothing typed in it is lost.
        check();
        controls.show({ tab: tab && TABS[tab], si, page });
        await flush();
      }
      return { screen: state() };
    },

    async open_issue(args, check) {
      onlyArgs(args, ['issue']);
      const id = textArg(args, 'issue');
      const list = await get<IssuesList>('/api/issues');
      if (!list.issues.some((i) => i.id === id)) {
        const broken = list.errors.find((e) => e.id === id);
        throw refused(broken ? `the issue "${id}" cannot be read: ${broken.error}` : `unknown issue "${id}"`);
      }
      const controls = await show('Issues', check);
      // Only another issue empties the ruling box.
      if (controls.state().issue !== id) keepInput(check);
      else check();
      await controls.open(id, list, check);
      await flush();
      if (views.get('issues') !== controls || controls.state().issue !== id) throw moved();
      return { screen: state() };
    },

    async refresh(args, check) {
      onlyArgs(args, []);
      check();
      const view = app.view();
      const controls = await ready(nameOf(view));
      // Each view keeps what was typed in it, or refuses.
      await controls.refresh(check);
      if (view === 'Library') await views.get('paper')?.refresh(check);
      app.refresh();
      await flush();
      if (app.view() !== view) throw moved();
      return { screen: state() };
    },

    // eslint-disable-next-line @typescript-eslint/require-await -- a command is async: its throws must reject
    async state(args, check) {
      onlyArgs(args, []);
      check();
      const screen = state();
      return { ...screen, selection: screen.paper ? highlighted(selection(), pane()) : null };
    },
  };

  /** What on screen is older than a change of the agent, and why: `{view, paper, reason}`. */
  let outdated: Outdated | null = null;

  const openFolder = (): string | null => (app.view() === 'Library' ? (views.get('paper')?.folder ?? null) : null);

  /** A `check` for a `refresh` after a change: the same view, holding no unsaved input. */
  const untouched = (view: ViewName, name: keyof ViewRegistry, controls: ViewControls) => (): void => {
    if (app.view() !== view || views.get(name) !== controls) throw moved();
    const why = controls.unsaved?.();
    if (why) throw refused(`${why}; it was left as it is. Save or cancel that input, then reload`);
  };

  async function written(writes: LinkChange[], all = false): Promise<Outdated | null> {
    app.dropAddClick?.();
    app.refresh(); // the header's counts and the tooltips, which hold no input
    const view = app.view();
    // What was out of date and has left the screen is loaded anew when it comes back.
    if (outdated && (outdated.view !== view || (outdated.paper && outdated.paper !== openFolder()))) {
      outdated = null;
    }
    if (all || writes.some((w) => w.viewers)) views.get('paper')?.reloadViewers?.();
    // What is still out of date is tried again with every change: the input may be gone.
    // The Settings view shows nothing an agent can change.
    if (view === 'Settings' || !(all || outdated || writes.some((w) => w.views.includes(view)))) return outdated;
    const name = nameOf(view);
    // A view that is only now being mounted loads the new data itself.
    if (!views.get(name)) return outdated;
    let paper: string | null = null; // the folder of the paper being loaded again
    try {
      const controls = await ready(name);
      if (view !== 'Library') {
        const check = untouched(view, name, controls);
        check();
        await controls.refresh(check);
      } else {
        // The list holds no input: it is loaded again, also under a paper that does. The Add
        // papers panel is left alone, as an agent changes no loose PDF.
        const check = (): void => {
          if (app.view() !== view) throw moved();
        };
        await controls.refresh(check, { ingest: false });
        // A confirmed Ingest run: the panel reads the run's status again, which scans nothing.
        if (all || writes.some((w) => w.views.includes('Ingest'))) await views.get('ingest')?.status?.();
        const open = views.get('paper');
        const changedIt = (w: LinkChange, folder: string): boolean => w.paper === folder || (w.papers ?? []).includes(folder);
        // `papers`: the cards a confirmed tag or author change rewrote.
        if (open && (all || outdated?.paper === open.folder || writes.some((w) => changedIt(w, open.folder)))) {
          paper = open.folder;
          const keep = untouched(view, 'paper', open);
          keep();
          await open.refresh(keep, { text: false }); // an agent changes no paper's text
        }
      }
      outdated = null;
    } catch (e) {
      if (app.view() !== view || (paper && openFolder() !== paper)) {
        outdated = null;
      } else {
        const failure = e as { refused?: boolean; message?: string } | null;
        const reason = failure?.refused
          ? String(failure.message)
          : `it could not be loaded again: ${failure?.message ?? String(e)}`;
        outdated = { view, paper: paper ?? outdated?.paper ?? null, reason };
      }
    }
    return outdated;
  }

  return {
    /** Run one command; see the head of this file. */
    async run(name, args = {}, check = () => {}) {
      if (!Object.hasOwn(commands, name)) {
        throw refused(`unknown command "${name}"; the commands are ${Object.keys(commands).join(', ')}`);
      }
      if (name !== 'state') app.dropAddClick?.();
      return commands[name](args ?? {}, check);
    },
    /**
     * The agent changed the base: `writes` are the link's changes, `all` says some are missing
     * from them, so that everything counts as changed. Loads again what is on screen of it, and
     * resolves to what is out of date, `{view, paper, reason}`, or null.
     */
    written,
    /** The user went elsewhere, which loads anew. */
    forget() {
      outdated = null;
    },
    unsaved,
  };
}
