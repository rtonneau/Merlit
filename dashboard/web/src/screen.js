// What the agent's screen commands do in the desktop tab, and what it reads of the screen
// (ADR 0008). link.js receives the commands and answers them; the server side is src/link.rs.
//
// The views that are mounted register their controls here (`createViews`): `library`, `paper`
// (the open paper), `ingest` (the Library's Add papers panel, refreshed with it; its `status`
// reads the run's status only, after a confirmed Ingest run: change view "Ingest"), `issues`,
// `tasks`, `tags`, `authors`, `settings`. Only the desktop App makes a registry, so in the Mobile
// Dashboard the views register nothing.
//
// Commands (`args`) and their results; `screen` is the state below, without `selection`:
//
//   view        { view }            { screen }   as the header's nav button
//   filter      { tag?, author?, year?, text? }  { screen }   those given are set, "" clears one
//   search      { text }            { screen, total, indexedFiles, hits: [{ file, paper, kind,
//                                     page, before, matched, after }] }
//   open_paper  { paper (folder or key), page?, tab? (card|text|bibliography),
//                 part? (main|supplement) }      { screen }
//   open_issue  { issue }           { screen }
//   refresh     {}                  { screen }
//   state       {}                  the state:
//     { view, paper: { folder, key, tab, part, pdfPage, textPage } | null,
//       filters: { tag, author, year, text } | null, search: { text, total, shown } | null,
//       issue: id | null, unsaved: reason | null,
//       selection: { pane: card|text|bibliography, text, truncated } | null }
//
// A command checks what it names before it moves the screen. It throws an error: with
// `refused: true` (`refused`) when it will not run (unknown target or argument, unsaved input),
// without when it tried and could not. `check()` throws once the command is no longer wanted
// (paused, too late, channel lost); it is called right before the screen changes, together with
// the unsaved-input test and with no `await` between them and the change.
//
// After the agent changed the base (link.js, `onWrites`), `written` loads again what the view on
// screen shows of it, through the same `refresh` controls. It never discards input: a view that
// holds unsaved input is left as it is, and is reported as out of date.

export const VIEWS = ['Library', 'Issues', 'Tasks', 'Tags', 'Authors', 'Settings'];
/** Most characters of highlighted text a screen read returns. */
export const SELECTION_MAX = 4000;

/** The paper view's tabs: the name in commands and state -> the view's own id. */
const TABS = { card: 'card', text: 'text', bibliography: 'refs' };
const FILTERS = ['tag', 'author', 'year', 'text'];

/** The error of a command (or of a view's `refresh`) that will not run. */
export function refused(reason) {
  return Object.assign(new Error(reason), { refused: true });
}

/** The controls of the mounted views, by name. */
export function createViews() {
  const mounted = new Map();
  return {
    /** Returns the function that takes them out again. */
    register(name, controls) {
      mounted.set(name, controls);
      return () => {
        // A newer view of the same name may have registered meanwhile.
        if (mounted.get(name) === controls) mounted.delete(name);
      };
    },
    get: (name) => mounted.get(name) ?? null,
  };
}

/** The text highlighted inside `pane` (an element with `data-pane`), cut to `max`, or null. */
export function highlighted(selection, pane, max = SELECTION_MAX) {
  if (!selection || !pane || selection.isCollapsed) return null;
  const parts = [];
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

function onlyArgs(args, names) {
  for (const name of Object.keys(args)) {
    if (!names.includes(name)) {
      throw refused(`unknown argument "${name}"; this command takes ${names.join(', ') || 'none'}`);
    }
  }
}

function textArg(args, name) {
  const value = args[name];
  if (typeof value !== 'string' || !value.trim()) throw refused(`"${name}" must be a non-empty string`);
  return value.trim();
}

const moved = () =>
  new Error('the view changed while the command ran (did the user move?); read the screen and try again');

/**
 * `app`: `view()` (the current view), `go(view)` (the nav button), `show(view)` (switch without
 * resetting the view), `refresh()` (the header's counts and tooltips) and `dropAddClick()`
 * (forget an Add papers click whose scan has not run, so that nothing the agent does leads to the
 * scan that removes old uploads). `flush` applies the pending changes to the page (Svelte's
 * `tick`). `selection` and `pane` give the browser's selection and the pane whose highlighted
 * text may be read.
 */
export function createScreen({ views, app, flush, fetch, selection = () => null, pane = () => null }) {
  async function get(url) {
    const r = await fetch(url);
    const data = await r.json().catch(() => null);
    if (!r.ok || !data) throw new Error(data?.error ?? `${url}: HTTP ${r.status}`);
    return data;
  }

  /** The controls of a view that must be mounted, once its data is there. */
  async function ready(name) {
    const controls = views.get(name);
    if (!controls) throw moved();
    await controls.ready();
    if (views.get(name) !== controls) throw moved();
    return controls;
  }

  /** Why leaving what is on screen would lose input, or null. */
  function unsaved() {
    const view = app.view();
    const name = view === 'Library' ? 'paper' : view.toLowerCase();
    return views.get(name)?.unsaved?.() ?? null;
  }

  /** Right before a change that closes what is on screen. */
  function keepInput(check) {
    check();
    const why = unsaved();
    if (why) {
      throw refused(`it would discard unsaved input: ${why}; the user must save or cancel it first`);
    }
  }

  async function show(view, check) {
    if (app.view() !== view) {
      keepInput(check);
      app.show(view);
      await flush();
    }
    return ready(view.toLowerCase());
  }

  function state() {
    const view = app.view();
    const library = view === 'Library' ? views.get('library')?.state() : null;
    const paper = view === 'Library' ? views.get('paper')?.state() : null;
    return {
      view,
      paper: paper
        ? {
            folder: paper.folder,
            key: paper.key,
            tab: Object.keys(TABS).find((name) => TABS[name] === paper.tab),
            part: paper.si ? 'supplement' : 'main',
            pdfPage: paper.page,
            textPage: paper.textPage,
          }
        : null,
      filters: library?.filters ?? null,
      search: library?.search ?? null,
      issue: (view === 'Issues' ? views.get('issues')?.state().issue : null) ?? null,
      unsaved: unsaved(),
    };
  }

  const commands = {
    async view(args, check) {
      onlyArgs(args, ['view']);
      const view = VIEWS.find((v) => v.toLowerCase() === String(args.view).toLowerCase());
      if (!view) throw refused(`unknown view ${JSON.stringify(args.view)}; the views are ${VIEWS.join(', ')}`);
      // The Library button closes an open paper; another view that is shown stays as it is.
      if (view !== app.view() || view === 'Library') keepInput(check);
      else check();
      app.go(view);
      await flush();
      await ready(view.toLowerCase());
      return { screen: state() };
    },

    async filter(args, check) {
      onlyArgs(args, FILTERS);
      const want = {};
      for (const name of FILTERS) {
        let value = args[name];
        if (value === undefined || value === null) continue;
        if (name === 'year' && Number.isInteger(value)) value = String(value);
        if (typeof value !== 'string') throw refused(`"${name}" must be a string`);
        want[name] = value;
      }
      if (!Object.keys(want).length) throw refused('give at least one of tag, author, year, text ("" clears one)');
      const library = await get('/api/papers');
      const some = (matches) => library.papers.some(matches);
      if (want.tag && !some((p) => p.tags.includes(want.tag))) {
        const list = await get('/api/tags');
        if (!list.tags.some((t) => t.name === want.tag)) throw refused(`unknown tag "${want.tag}"`);
      }
      if (want.author && !some((p) => (p.authors ?? []).includes(want.author))) {
        throw refused(`unknown author "${want.author}"; write it as the cards do ("Surname I.")`);
      }
      if (want.year && !some((p) => String(p.year) === want.year)) {
        throw refused(`no paper of the Library has the year "${want.year}"`);
      }
      const controls = await show('Library', check);
      keepInput(check);
      controls.take(library);
      controls.setFilters(want);
      await flush();
      return { screen: state() };
    },

    async search(args, check) {
      onlyArgs(args, ['text']);
      const text = textArg(args, 'text');
      const controls = await show('Library', check);
      keepInput(check);
      const found = await controls.search(text);
      await flush();
      if (views.get('library') !== controls || controls.state().folder) throw moved();
      return {
        screen: state(),
        total: found.total,
        indexedFiles: found.indexed_files,
        hits: found.hits.map(({ file, paper, kind, page, before, matched, after }) => ({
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

    async open_paper(args, check) {
      onlyArgs(args, ['paper', 'page', 'tab', 'part']);
      const wanted = textArg(args, 'paper');
      const page = args.page ?? undefined;
      const tab = args.tab ?? undefined;
      const part = args.part ?? undefined;
      if (page !== undefined && !(Number.isInteger(page) && page >= 1)) {
        throw refused('"page" must be a whole number from 1');
      }
      if (tab !== undefined && !Object.hasOwn(TABS, tab)) {
        throw refused(`unknown tab ${JSON.stringify(tab)}; the tabs are ${Object.keys(TABS).join(', ')}`);
      }
      if (part !== undefined && part !== 'main' && part !== 'supplement') {
        throw refused('"part" must be main or supplement');
      }
      const library = await get('/api/papers');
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
      const detail = await get('/api/papers/' + encodeURIComponent(paper.folder));
      if (part === 'supplement' && !detail.si_file) throw refused(`${paper.key} has no supplement`);

      const si = part === undefined ? undefined : part === 'supplement';
      const isOpen = () => app.view() === 'Library' && views.get('paper')?.folder === paper.folder;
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
      const list = await get('/api/issues');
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
      const controls = await ready(view.toLowerCase());
      // Each view keeps what was typed in it, or refuses.
      await controls.refresh(check);
      if (view === 'Library') await views.get('paper')?.refresh(check);
      app.refresh();
      await flush();
      if (app.view() !== view) throw moved();
      return { screen: state() };
    },

    async state(args, check) {
      onlyArgs(args, []);
      check();
      const screen = state();
      return { ...screen, selection: screen.paper ? highlighted(selection(), pane()) : null };
    },
  };

  /** What on screen is older than a change of the agent, and why: `{view, paper, reason}`. */
  let outdated = null;

  const openFolder = () => (app.view() === 'Library' ? (views.get('paper')?.folder ?? null) : null);

  /** A `check` for a `refresh` after a change: the same view, holding no unsaved input. */
  const untouched = (view, name, controls) => () => {
    if (app.view() !== view || views.get(name) !== controls) throw moved();
    const why = controls.unsaved?.();
    if (why) throw refused(`${why}; it was left as it is. Save or cancel that input, then reload`);
  };

  async function written(writes, all = false) {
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
    const name = view.toLowerCase();
    // A view that is only now being mounted loads the new data itself.
    if (!views.get(name)) return outdated;
    let paper = null; // the folder of the paper being loaded again
    try {
      const controls = await ready(name);
      if (view !== 'Library') {
        const check = untouched(view, name, controls);
        check();
        await controls.refresh(check);
      } else {
        // The list holds no input: it is loaded again, also under a paper that does. The Add
        // papers panel is left alone, as an agent changes no loose PDF.
        const check = () => {
          if (app.view() !== view) throw moved();
        };
        await controls.refresh(check, { ingest: false });
        // A confirmed Ingest run: the panel reads the run's status again, which scans nothing.
        if (all || writes.some((w) => w.views.includes('Ingest'))) await views.get('ingest')?.status?.();
        const open = views.get('paper');
        // `papers`: the cards a confirmed tag or author change rewrote.
        const changedIt = (w) => w.paper === open.folder || (w.papers ?? []).includes(open.folder);
        if (open && (all || outdated?.paper === open.folder || writes.some(changedIt))) {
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
        const reason = e?.refused ? e.message : `it could not be loaded again: ${e?.message ?? e}`;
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
  };
}
