<script lang="ts">
  import { tick } from 'svelte';
  import { Library } from './library/index.js';
  import { Issues } from './issues/index.js';
  import { Tasks } from './tasks/index.js';
  import { Settings } from './settings/index.js';
  import { Tags } from './tags/index.js';
  import { Authors } from './authors/index.js';
  import { Semantic } from './semantic/index.js';
  import { Maintenance } from './maintenance/index.js';
  import { loadTagInfo } from './tagInfo.svelte.js';
  import { loadAuthorInfo } from './authorInfo.svelte.js';
  import { applyTheme, watchTheme } from './theme.js';
  import { oneUse } from './oneUse.js';
  import { errorText } from './shared/errors.js';
  import { answerClose, forwardShortcuts, receiveCommands, sendState } from './appWindow.js';
  import { createMenuCommands, saveTheme } from './menuCommands.js';
  import { ConfirmDialog, LinkBadge, type FilterRequest, type LibraryFilter, type OpenRequest } from './shared/index.js';
  import type { ConfirmRequest } from './confirm/index.js';
  import { INITIAL, startLink, type Link, type LinkChange, type LinkState } from './link/index.js';
  import { createScreen, createViews, type Outdated, type ViewName } from './screen/index.js';
  import type { Health, IssueList, SettingsView, TaskListing } from './generated/api.js';

  let current = $state<ViewName>('Library');
  let root = $state('');
  let home = $state(0); // bumped by the Library button: closes an open paper, clears every filter
  let add = $state(0); // bumped by the Add papers button: opens the Add papers panel
  // That click itself, which allows one scan that sends old uploads to the Recycle Bin. Only the
  // button marks it: `add` stays above 0, and the agent's screen commands can remount the panel.
  const addClick = oneUse();
  let issues = $state<{ open: number; errors: number } | null>(null); // { open, errors } or null while unknown
  let queued = $state<number | null>(null);
  let filterRequest = $state<FilterRequest | null>(null); // { tag } or { author }, plus a counter n: the Library shows that filter only
  let openRequest = $state<OpenRequest | null>(null); // { folder } plus a counter n: the Library opens that paper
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

  // The App window's menu: its commands, and what it shows of the page (the theme in force, the link).
  let theme = $state('system');
  $effect(() => watchTheme((t) => (theme = t)));
  $effect(() => { sendState({ theme, paused: linkState.paused }); });

  // The question of a command that would lose input: { reason, answer }. A newer one declines the older.
  let leaving = $state<{ reason: string; answer(go: boolean): void } | null>(null);
  const menu = createMenuCommands({
    views,
    view: () => current,
    go,
    show,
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
  });
  // The shortcuts the App window does not see (Windows): the page sends them on, once each.
  $effect(() => forwardShortcuts());
  let menuFailure = $state(''); // why the last menu command failed
  $effect(() =>
    receiveCommands((id) => {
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
  }

  function leaveOutdated() {
    screen.forget();
    outdated = null;
  }

  async function json<T>(url: string): Promise<T> {
    const r = await fetch(url);
    if (!r.ok) throw new Error('HTTP ' + String(r.status));
    return r.json() as Promise<T>;
  }

  // Counts on the nav: open issues (red when one of them is an error) and queued tasks.
  async function refreshCounts() {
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
  }

  // Sync the dark class with the saved theme setting (Settings applies it itself on save).
  $effect(() => {
    json<SettingsView>('/api/settings')
      .then((d) => { applyTheme(d.settings.theme); })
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
  function go(view: ViewName | 'Add papers') {
    if (view === 'Add papers') {
      add++;
      addClick.mark();
      view = 'Library';
    }
    if (view === 'Library') {
      home++;
      if (outdated?.paper) leaveOutdated(); // the button closes the paper
    }
    filterRequest = null;
    openRequest = null;
    switchTo(view);
    void refreshCounts();
  }

  // A screen command switches views without the nav button's reset of the Library, and with no
  // earlier request of the Authors view left to apply again.
  function show(view: ViewName) {
    filterRequest = null;
    openRequest = null;
    switchTo(view);
    void refreshCounts();
  }

  // The Authors view opens the Library filtered by one author.
  function showLibraryFiltered(f: LibraryFilter) {
    filterRequest = { ...f, n: ++filterCount };
    switchTo('Library');
  }

  // The Authors view opens a paper of an author in the Library.
  function showLibraryPaper(folder: string, page?: number, si?: boolean) {
    filterRequest = null;
    openRequest = { folder, page, si, n: ++filterCount };
    switchTo('Library');
  }

  const tab = 'inline-flex items-center gap-2 rounded-lg px-3 py-1.5 text-sm font-medium transition-colors';
</script>

<div class="min-h-screen">
  <header class="sticky top-0 z-10 border-b border-slate-200 bg-white/85 backdrop-blur dark:border-slate-800 dark:bg-slate-950/85">
    <div class="mx-auto flex max-w-[110rem] items-center gap-6 px-6 py-3">
      <div class="flex items-center gap-2">
        <img src="/merlit-icon.svg" alt="" class="size-8" />
        <strong class="font-serif text-lg tracking-wide text-indigo-600 dark:text-amber-300">Merlit</strong>
      </div>
      <nav class="flex flex-1 items-center gap-1">
        <button
          class="{tab} {current === 'Library' ? 'bg-slate-900 text-white dark:bg-slate-100 dark:text-slate-900' : 'text-slate-600 hover:bg-slate-100 dark:text-slate-300 dark:hover:bg-slate-800'}"
          onclick={() => { go('Library'); }}>Library</button>
        <button
          class="{tab} {current === 'Issues' ? 'ring-2 ring-offset-1 dark:ring-offset-slate-950' : ''} {issues == null
            ? 'text-slate-600 hover:bg-slate-100 dark:text-slate-300 dark:hover:bg-slate-800'
            : issues.errors > 0
              ? 'bg-rose-600 text-white hover:bg-rose-500 ring-rose-600'
              : 'bg-emerald-600 text-white hover:bg-emerald-500 ring-emerald-600'}"
          title={issues == null ? '' : issues.errors > 0 ? `${String(issues.errors)} open error issue(s)` : 'no open error issue'}
          onclick={() => { go('Issues'); }}>Issues ({issues?.open ?? '?'})</button>
        <button
          class="{tab} {current === 'Tasks' ? 'bg-slate-900 text-white dark:bg-slate-100 dark:text-slate-900' : 'text-slate-600 hover:bg-slate-100 dark:text-slate-300 dark:hover:bg-slate-800'}"
          title="tasks waiting to run (queued)"
          onclick={() => { go('Tasks'); }}>
          Tasks
          <span
            class="rounded-full px-1.5 text-xs {queued
              ? 'bg-amber-400 text-amber-950'
              : current === 'Tasks'
                ? 'bg-white/20 dark:bg-slate-900/20'
                : 'bg-slate-200 text-slate-600 dark:bg-slate-700 dark:text-slate-300'}">{queued ?? '?'}</span>
        </button>
        <button
          class="{tab} {current === 'Tags' ? 'bg-slate-900 text-white dark:bg-slate-100 dark:text-slate-900' : 'text-slate-600 hover:bg-slate-100 dark:text-slate-300 dark:hover:bg-slate-800'}"
          title="the tag list: describe, add, rename, remove"
          onclick={() => { go('Tags'); }}>Tags</button>
        <button
          class="{tab} {current === 'Authors' ? 'bg-slate-900 text-white dark:bg-slate-100 dark:text-slate-900' : 'text-slate-600 hover:bg-slate-100 dark:text-slate-300 dark:hover:bg-slate-800'}"
          title="the authors of the base, with their papers"
          onclick={() => { go('Authors'); }}>Authors</button>
        <button
          class="{tab} {current === 'Semantic' ? 'bg-slate-900 text-white dark:bg-slate-100 dark:text-slate-900' : 'text-slate-600 hover:bg-slate-100 dark:text-slate-300 dark:hover:bg-slate-800'}"
          title="search the base by meaning, and find related papers"
          onclick={() => { go('Semantic'); }}>Semantic</button>
        <button
          class="{tab} {current === 'Maintenance' ? 'bg-slate-900 text-white dark:bg-slate-100 dark:text-slate-900' : 'text-slate-600 hover:bg-slate-100 dark:text-slate-300 dark:hover:bg-slate-800'}"
          title="check, rebuild, update the Vector cache and the template files"
          onclick={() => { go('Maintenance'); }}>Maintenance</button>
        <button
          class="{tab} text-slate-600 hover:bg-slate-100 dark:text-slate-300 dark:hover:bg-slate-800"
          title="scan, upload and ingest PDFs (Library panel)"
          onclick={() => { go('Add papers'); }}>Add papers</button>
      </nav>
      <LinkBadge link={linkState} onpause={() => (link as Link).pause()} onresume={() => (link as Link).resume()} />
      <small class="hidden truncate font-mono lg:block" title={root}>{root}</small>
      <button
        class="grid size-9 place-items-center rounded-lg {current === 'Settings'
          ? 'bg-slate-900 text-white dark:bg-slate-100 dark:text-slate-900'
          : 'text-slate-500 hover:bg-slate-100 dark:text-slate-400 dark:hover:bg-slate-800'}"
        title="Settings"
        aria-label="Settings"
        onclick={() => { go('Settings'); }}>
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" class="size-5">
          <path stroke-linecap="round" stroke-linejoin="round" d="M10.343 3.94c.09-.542.56-.94 1.11-.94h1.093c.55 0 1.02.398 1.11.94l.149.894c.07.424.384.764.78.93.398.164.855.142 1.205-.108l.737-.527a1.125 1.125 0 0 1 1.45.12l.773.774c.39.389.44 1.002.12 1.45l-.527.737c-.25.35-.272.806-.107 1.204.165.397.505.71.93.78l.893.15c.543.09.94.559.94 1.109v1.094c0 .55-.397 1.02-.94 1.11l-.894.149c-.424.07-.764.383-.929.78-.165.398-.143.854.107 1.204l.527.738c.32.447.269 1.06-.12 1.45l-.774.773a1.125 1.125 0 0 1-1.449.12l-.738-.527c-.35-.25-.806-.272-1.203-.107-.398.165-.71.505-.781.929l-.149.894c-.09.542-.56.94-1.11.94h-1.094c-.55 0-1.019-.398-1.11-.94l-.148-.894c-.071-.424-.384-.764-.781-.93-.398-.164-.854-.142-1.204.108l-.738.527c-.447.32-1.06.269-1.45-.12l-.773-.774a1.125 1.125 0 0 1-.12-1.45l.527-.737c.25-.35.272-.806.108-1.204-.165-.397-.506-.71-.93-.78l-.894-.15c-.542-.09-.94-.56-.94-1.109v-1.094c0-.55.398-1.02.94-1.11l.894-.149c.424-.07.765-.383.93-.78.165-.398.143-.854-.108-1.204l-.526-.738a1.125 1.125 0 0 1 .12-1.45l.773-.773a1.125 1.125 0 0 1 1.45-.12l.737.527c.35.25.807.272 1.204.107.397-.165.71-.505.78-.929l.15-.894Z" />
          <path stroke-linecap="round" stroke-linejoin="round" d="M15 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z" />
        </svg>
      </button>
    </div>
    {#if menuFailure}
      <div role="alert" class="mx-auto flex max-w-[110rem] items-start gap-3 px-6 pb-3 text-sm">
        <p class="err min-w-0 flex-1 break-words">The menu command failed: {menuFailure}</p>
        <button class="text-slate-500 hover:text-slate-800 dark:hover:text-slate-200" aria-label="Dismiss the message" onclick={() => (menuFailure = '')}>✕</button>
      </div>
    {/if}
    {#if notes.length || outdated}
      <div role="status" class="mx-auto flex max-w-[110rem] items-start gap-3 px-6 pb-3 text-sm">
        <div class="min-w-0 flex-1">
          {#each notes as note (note.id)}
            <p class="break-words text-violet-700 dark:text-violet-300">Agent: {note.text}</p>
          {/each}
          {#if outdated}
            <p class="font-medium break-words text-amber-700 dark:text-amber-400">
              The {outdated.view} view is out of date: {outdated.reason}.
              <button class="cursor-pointer underline" onclick={reloadOutdated}>Reload</button>
            </p>
          {/if}
        </div>
        <button class="text-slate-500 hover:text-slate-800 dark:hover:text-slate-200" aria-label="Dismiss the agent notice" onclick={dismissNotes}>✕</button>
      </div>
    {/if}
  </header>

  <main class="mx-auto max-w-[110rem] px-6 py-6">
    <h1 class="mb-4">{current}</h1>
    {#if current === 'Library'}
      <Library {home} {add} {addClick} {filterRequest} {openRequest} {views} />
    {:else if current === 'Issues'}
      <Issues onchange={refreshCounts} {views} />
    {:else if current === 'Tasks'}
      <Tasks onchange={refreshCounts} {views} />
    {:else if current === 'Tags'}
      <Tags {views} />
    {:else if current === 'Authors'}
      <Authors onfilter={showLibraryFiltered} onopen={showLibraryPaper} {views} />
    {:else if current === 'Semantic'}
      <Semantic onopen={showLibraryPaper} {views} />
    {:else if current === 'Maintenance'}
      <Maintenance onopen={showLibraryPaper} {views} />
    {:else}
      <Settings {views} />
    {/if}
  </main>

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
