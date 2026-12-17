<script lang="ts">
  import { tick } from 'svelte';
  import { Library } from './library/index.js';
  import { Issues } from './issues/index.js';
  import { Tasks } from './tasks/index.js';
  import { Settings } from './settings/index.js';
  import { Tags } from './tags/index.js';
  import { References } from './references/index.js';
  import { Authors } from './authors/index.js';
  import { Semantic } from './semantic/index.js';
  import { Maintenance } from './maintenance/index.js';
  import { Log, newErrors, record, seenId } from './log/index.js';
  import { loadTagInfo } from './tagInfo.svelte.js';
  import { loadAuthorInfo } from './authorInfo.svelte.js';
  import { applyTheme, watchTheme } from './theme.js';
  import { oneUse } from './oneUse.js';
  import { errorText } from './shared/errors.js';
  import { answerClose, forwardShortcuts, receiveCommands, receiveOpen, sendState } from './appWindow.js';
  import { NavBar, Notices, StatusBar, layoutOf } from './shell/index.js';
  import { createMenuCommands, openEntry, openTarget, saveTheme, viewCommand, type MenuApp } from './menuCommands.js';
  import { ConfirmDialog, type FilterRequest, type LibraryFilter, type OpenRequest } from './shared/index.js';
  import type { ConfirmRequest } from './confirm/index.js';
  import { INITIAL, startLink, type Link, type LinkChange, type LinkState } from './link/index.js';
  import { createScreen, createViews, type Outdated, type ViewName } from './screen/index.js';
  import { ALL_PAPERS, SideBar, entryAfterLoad, entryAfterNav, entryName, type Entry } from './collections/index.js';
  import type { ApiError, CollectionList, Health, IssueList, LogView, SettingsView, TaskListing } from './generated/api.js';

  // The layout is decided once, before the first paint: the App window has a status bar, a browser tab the counts in its nav bar.
  const layout = layoutOf();
  let current = $state<ViewName>('Library');
  let root = $state('');
  let home = $state(0); // bumped by the Library button: closes an open paper, clears every filter
  let panel = $state(false); // the Add papers panel of the Library shows: opened by Add papers, closed by Add papers again or by going to the Library
  let panelWas = false;
  $effect(() => {
    if (panel !== panelWas) record.detail(panel ? 'Add papers panel opened' : 'Add papers panel closed');
    panelWas = panel;
  });
  // That click itself, which allows one scan that sends old uploads to the Recycle Bin. Only the
  // button marks it: `panel` can stay true, and the agent's screen commands can remount the panel.
  const addClick = oneUse();
  let issues = $state<{ open: number; errors: number } | null>(null); // { open, errors } or null while unknown
  let queued = $state<number | null>(null);
  let logErrors = $state(0); // the errors of the Log since its view was last opened
  let navHeight = $state(0);
  // The Collections as last read, why they cannot be read now, and the entry of the side bar the Library shows.
  let collections = $state.raw<CollectionList | null>(null);
  let collectionsFailure = $state('');
  let entry = $state.raw<Entry>(ALL_PAPERS);
  let collectionsAsked = 0;
  let hidden = $state.raw<string[]>([]); // the fixed entries of the side bar that Settings hides
  let filterRequest = $state<FilterRequest | null>(null); // { tag } or { author }, plus a counter n: the Library shows that filter only
  let openRequest = $state<OpenRequest | null>(null); // { folder } plus a counter n: the Library opens that paper
  let referenceRequest = $state<{ key: string; n: number } | null>(null); // the References view shows that one only
  let filterCount = 0;
  let linkState = $state.raw<LinkState>(INITIAL); // the Dashboard link (src/link)
  // Set when the App mounts, before any control that uses it shows.
  let link: Link | null = null;
  // The notice of what the agent changed, newest first: { id, text }.
  let notes = $state.raw<{ id: number; text: string }[]>([]);
  let noted = 0;
  const NOTES_MAX = 5;
  let outdated = $state.raw<Outdated | null>(null); // what on screen is older than such a change: { view, paper, reason }
  // The agent's Confirm request this tab shows (src/link), and the id of one the server ended.
  let confirmRequest = $state.raw<ConfirmRequest | null>(null);
  let confirmEnded = $state<string | null>(null);
  let confirmDialog = $state<{ unsaved(): string | null }>(); // the panel that shows it

  // The agent's screen commands act through the controls the mounted views register here.
  const views = createViews();
  const screen = createScreen({
    views,
    app: {
      view: () => current,
      go,
      show,
      entry: () => ({ ...entry, name: entryName(entry, collections) }),
      openCollection(id, list) {
        // A load on its way may be older than a Collection the agent just made, and would leave it.
        collectionsAsked++;
        collections = list;
        collectionsFailure = '';
        go('Library', { collection: id });
      },
      refresh() {
        void refreshCounts();
        void loadTagInfo();
        void loadAuthorInfo();
      },
      dropAddClick: () => addClick.take(),
    },
    flush: tick,
    fetch: (url) => fetch(url),
    selection: () => window.getSelection(),
    pane: () => document.querySelector<HTMLElement>('main [data-pane]'),
  });

  $effect(() => {
    link = startLink({
      onChange: (s) => (linkState = s),
      onCommand: ({ name, args }, check) => screen.run(name, args, check),
      onWrites: agentChanged,
      // Shown in a panel of its own: the views below and their input stay as they are.
      onConfirm: (request) => {
        confirmEnded = null;
        confirmRequest = request;
      },
      onConfirmEnded: (id) => (confirmEnded = id),
    });
    return () => { (link as Link).stop(); };
  });

  // The App window (`merlit app`) asks before it closes; nothing in a browser.
  $effect(() => answerClose(() => screen.unsaved() ?? confirmDialog?.unsaved() ?? null));

  // The Word pane asks the App window to show a work.
  $effect(() => receiveOpen((target) => void openTarget(menuApp, target)));

  // The App window's menu: its commands, and what it shows of the page (the theme in force, the link).
  let theme = $state('system');
  $effect(() => watchTheme((t) => (theme = t)));
  $effect(() => { sendState({ theme, paused: linkState.paused }); });

  // The question of a command that would lose input: { reason, answer }. A newer one declines the older.
  let leaving = $state<{ reason: string; answer(go: boolean): void } | null>(null);
  const menuApp: MenuApp = {
    views,
    view: () => current,
    go,
    show,
    panel: () => panel,
    closePanel: () => { panel = false; },
    openPaper: (folder) => { showLibraryPaper(folder); },
    openReference(key) {
      show('References');
      referenceRequest = { key, n: ++filterCount };
    },
    flush: tick,
    unsaved: () => screen.unsaved(),
    unsavedAll: () => screen.unsaved() ?? confirmDialog?.unsaved() ?? null,
    ask: (reason) =>
      new Promise<boolean>((resolve) => {
        leaving?.answer(false);
        leaving = { reason, answer: (go) => { leaving = null; resolve(go); } };
      }),
    reload: () => { location.reload(); },
    async setTheme(t) {
      await saveTheme(t);
      applyTheme(t);
      views.get('settings')?.themed(t);
    },
    toggleLink: () => (linkState.paused ? (link as Link).resume() : (link as Link).pause()),
  };
  const menu = createMenuCommands(menuApp);
  // The nav bar and the status bar go through the menu's command: it asks before it leaves unsaved input.
  function navigate(view: ViewName | 'Add papers') {
    menuFailure = '';
    menu(viewCommand(view)).catch((e: unknown) => { menuFailure = errorText(e); });
  }
  // The shortcuts the App window does not see (Windows): the page sends them on, once each.
  $effect(() => forwardShortcuts());
  let menuFailure = $state(''); // why the last menu command failed
  $effect(() =>
    receiveCommands((id) => {
      record.detail('Menu: ' + id);
      menuFailure = '';
      menu(id).catch((e: unknown) => { menuFailure = errorText(e); });
    }),
  );

  // The agent changed the base: say what, and load again what is on screen of it.
  async function agentChanged(writes: LinkChange[], missed: boolean) {
    const texts = writes.map((w) => w.what).reverse();
    if (missed) texts.push('more changes than can be listed here');
    notes = [...texts.map((text) => ({ id: ++noted, text })), ...notes].slice(0, NOTES_MAX);
    outdated = await screen.written(writes, missed);
  }

  async function reloadOutdated() {
    outdated = await screen.written([], true);
  }

  function dismissNotes() {
    notes = [];
    outdated = null;
  }

  // A view that is switched to loads anew, so nothing of it is out of date.
  function switchTo(view: ViewName) {
    if (view !== current) leaveOutdated();
    current = view;
    if (view === 'Log') logErrors = 0;
  }

  function leaveOutdated() {
    screen.forget();
    outdated = null;
  }

  async function json<T>(url: string): Promise<T> {
    // A fetch that fails is the server out of reach, which only the page can tell the Log; any answer shows it is back.
    const r = await fetch(url).catch((e: unknown) => {
      record.error('Server unreachable', errorText(e));
      throw e;
    });
    record.retry();
    const d = (await r.json()) as T & Partial<ApiError>;
    if (!r.ok) throw new Error(d.error || 'HTTP ' + String(r.status));
    return d;
  }

  // The side bar's Collections; when they cannot be read, the last ones stay beside the reason.
  async function loadCollections() {
    const mine = ++collectionsAsked;
    try {
      const list = await json<CollectionList>('/api/collections');
      if (mine !== collectionsAsked) return; // a later load replaces this one
      collections = list;
      collectionsFailure = '';
      entry = entryAfterLoad(entry, list);
    } catch (e) {
      if (mine === collectionsAsked) collectionsFailure = errorText(e);
    }
  }

  // Counts on the nav: open issues (red when one of them is an error) and queued tasks; and those of the side bar.
  async function refreshCounts() {
    void loadCollections();
    try {
      const d = await json<IssueList>('/api/issues');
      const open = d.issues.filter((i) => i.status === 'open');
      issues = { open: open.length, errors: open.filter((i) => i.severity !== 'warning').length };
    } catch {
      issues = null;
    }
    try {
      const d = await json<TaskListing>('/api/tasks');
      queued = d.tasks.filter((t) => t.status === 'queued').length;
    } catch {
      queued = null;
    }
    try {
      const { entries } = await json<LogView>('/api/log');
      // While the view is open it is the one that marks them seen, as it reads.
      logErrors = current === 'Log' ? 0 : newErrors(entries, seenId());
    } catch {
      // the Log's own view says why it cannot be read; the count stays as it was
    }
  }

  // Sync the dark class with the saved theme setting (Settings applies it itself on save).
  $effect(() => {
    json<SettingsView>('/api/settings')
      .then((d) => {
        applyTheme(d.settings.theme);
        hidden = d.settings.side_bar_hidden ?? [];
      })
      .catch(() => {});
  });

  $effect(() => {
    void loadTagInfo();
  });

  $effect(() => {
    json<Health>('/api/health')
      .then((h) => (root = h.root))
      .catch(() => (root = '(server unreachable)'));
    void refreshCounts();
    const timer = setInterval(() => {
      void refreshCounts();
    }, 10000);
    return () => { clearInterval(timer); };
  });

  // 'Add papers' is the Library with its Add papers panel open.
  function go(view: ViewName | 'Add papers', to?: Entry) {
    entry = entryAfterNav(entry, view, to);
    panel = view === 'Add papers'; // Add papers opens the panel; the Library, the logo and a side bar entry close it
    if (view === 'Add papers') {
      addClick.mark();
      view = 'Library';
    }
    if (view === 'Library') {
      home++;
      if (outdated?.paper) leaveOutdated(); // the button closes the paper
    }
    filterRequest = null;
    openRequest = null;
    referenceRequest = null;
    switchTo(view);
    void refreshCounts();
  }

  // A screen command switches views without the nav button's reset of the Library, and with no
  // earlier request of the Authors view left to apply again.
  function show(view: ViewName) {
    filterRequest = null;
    openRequest = null;
    referenceRequest = null;
    switchTo(view);
    void refreshCounts();
  }

  // A click on a tag or an author, in any view, shows all its papers; asks first when that leaves input.
  async function showLibraryFiltered(f: LibraryFilter) {
    const unsaved = screen.unsaved();
    if (unsaved !== null && !(await menuApp.ask(unsaved))) return;
    entry = ALL_PAPERS;
    filterRequest = { ...f, n: ++filterCount };
    switchTo('Library');
  }

  // The Authors view opens a paper of an author in the Library.
  function showLibraryPaper(folder: string, page?: number, si?: boolean) {
    filterRequest = null;
    openRequest = { folder, page, si, n: ++filterCount };
    switchTo('Library');
  }

</script>

<div class="flex min-h-screen flex-col">
  <NavBar bind:height={navHeight} counts={layout === 'header'} {current} {root} {issues} {queued} {logErrors} link={linkState} go={navigate} onpause={() => (link as Link).pause()} onresume={() => (link as Link).resume()}>
    {@render notices()}
  </NavBar>

  <div class="flex flex-1">
    <SideBar list={collections} failure={collectionsFailure} open={current === 'Library' ? entry : null} {hidden} top={navHeight} onopen={(to: Entry) => void openEntry(menuApp, to)} onchange={loadCollections} />

    <main class="mx-auto w-full min-w-0 max-w-[110rem] flex-1 px-6 py-6">
      <h1 class="mb-4">{current}</h1>
      {#if current === 'Library'}
        <Library {home} bind:adding={panel} {addClick} {filterRequest} {openRequest} {entry} {collections} onfilter={(f: LibraryFilter) => void showLibraryFiltered(f)} onpapers={loadCollections} onchange={loadCollections} {views} />
      {:else if current === 'Issues'}
        <Issues onchange={refreshCounts} {views} />
      {:else if current === 'Tasks'}
        <Tasks onchange={refreshCounts} {views} />
      {:else if current === 'Tags'}
        <Tags {views} />
      {:else if current === 'References'}
        <References request={referenceRequest} onopen={(folder: string) => { showLibraryPaper(folder); }} {views} />
      {:else if current === 'Authors'}
        <Authors onfilter={(f: LibraryFilter) => void showLibraryFiltered(f)} onopen={showLibraryPaper} {views} />
      {:else if current === 'Semantic'}
        <Semantic onopen={showLibraryPaper} {views} />
      {:else if current === 'Maintenance'}
        <Maintenance onopen={showLibraryPaper} {views} />
      {:else if current === 'Log'}
        <Log onseen={() => (logErrors = 0)} {views} />
      {:else}
        <Settings {views} onsettings={(h: string[]) => (hidden = h)} />
      {/if}
    </main>
  </div>

  {#if layout === 'bar'}
    <StatusBar {current} {root} {issues} {queued} link={linkState} go={navigate} onpause={() => (link as Link).pause()} onresume={() => (link as Link).resume()} />
  {/if}

  {#if leaving}
    <!-- showModal: the keyboard stays in the question, and Escape cancels it -->
    <dialog
      class="card m-auto max-w-md p-5 backdrop:bg-black/40"
      aria-label="Unsaved input"
      {@attach (box: HTMLDialogElement) => { box.showModal(); }}
      oncancel={() => { leaving?.answer(false); }}>
      <p class="font-medium">What you typed will be lost: {leaving.reason}.</p>
      <div class="mt-3 flex gap-2">
        <button class="btn" onclick={() => { leaving?.answer(false); }}>Cancel</button>
        <button class="btn btn-primary" onclick={() => { leaving?.answer(true); }}>Discard it</button>
      </div>
    </dialog>
  {/if}

  {#if confirmRequest}
    {#key confirmRequest.id}
      <ConfirmDialog
        bind:this={confirmDialog}
        request={confirmRequest}
        gone={confirmEnded === confirmRequest.id}
        accept={(request: ConfirmRequest, text?: string) => (link as Link).accept(request, text)}
        reject={(request: ConfirmRequest) => (link as Link).reject(request)}
        read={(id: string) => (link as Link).read(id)}
        onclose={() => (confirmRequest = null)} />
    {/key}
  {/if}
</div>

{#snippet notices()}
  <Notices {menuFailure} {notes} {outdated} ondismissmenu={() => (menuFailure = '')} ondismissnotes={dismissNotes} onreload={reloadOutdated} />
{/snippet}
