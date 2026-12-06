<script lang="ts">
  // The Mobile Dashboard: sign-in, Sync and Sign out around the shared Library, Issues, Tags and
  // Authors views (read-only: `readOnly` of mode.js hides their editors).
  //
  // The views fetch `/api/...` as on the desktop; the service worker (worker/sw.ts) answers from the
  // Snapshot in IndexedDB, so nothing is shown before the worker controls the page. Sync runs
  // here, in the page (sync/sync.ts); after a Sync that changed the Snapshot the page tells the worker
  // to reload its index (`snapshot-changed`), then remounts the views so they read it again.
  // A tag or author clicked in Tags, Authors or a paper filters the Library, and a paper link
  // opens that paper in the Library, as App.svelte does on the desktop.
  import { onMount } from 'svelte';
  import { Library } from '../library/index.js';
  import { Issues } from '../issues/index.js';
  import { Tags } from '../tags/index.js';
  import { Authors } from '../authors/index.js';
  import { loadTagInfo } from '../tagInfo.svelte.js';
  import SignIn from './SignIn.svelte';
  import { applyTheme } from '../theme.js';
  import { errorMessageSafe } from '../shared/errors.js';
  import type { FilterRequest, LibraryFilter, OpenRequest } from '../shared/types.js';
  import { SNAPSHOT_CHANGED } from './api/index.js';
  import { createIndexedDbStorage } from './snapshot/index.js';
  import type { Manifest } from './snapshot/index.js';
  import { sync } from './sync/index.js';
  import type { SyncResult } from './sync/index.js';
  import { getToken, setToken, signOut } from './token/index.js';
  import { NOT_CONTROLLED, workerReady } from './worker/index.js';

  type Phase = 'starting' | 'signin' | 'app' | 'fatal';
  type View = 'Library' | 'Issues' | 'Tags' | 'Authors';

  const storage = createIndexedDbStorage();
  const RELOADED = 'literarthur-reloaded-for-worker';

  let phase = $state<Phase>('starting');
  let fatal = $state('');
  let current = $state<View>('Library');
  let home = $state(0); // bumped by the Library button: closes an open paper, clears every filter
  let generation = $state(0); // bumped when the Snapshot changed: the views are remounted
  let filterRequest = $state<FilterRequest | null>(null); // { tag } or { author }, plus a counter n: the Library shows that filter only
  let openRequest = $state<OpenRequest | null>(null); // { folder } plus a counter n: the Library opens that paper
  let requestCount = 0;
  let manifest = $state<Manifest | null>(null); // {commit, date, syncedAt, files} of the stored Snapshot
  let issuesOpen = $state<number | null>(null);
  let syncing = $state(false);
  let progress = $state('');
  let syncError = $state('');
  let syncNote = $state('');
  let signInError = $state('');
  let online = $state(navigator.onLine);
  let persisted = $state<boolean | null>(null); // true | false, null when the browser cannot tell
  let menu = $state(false);

  /** Register the worker and wait until it controls this page (worker/worker-ready.ts, with time limits). */
  async function workerControls(): Promise<void> {
    try {
      await workerReady(navigator.serviceWorker);
      sessionStorage.removeItem(RELOADED);
    } catch (e) {
      // An uncontrolled page the worker did not claim: one automatic reload, then the error.
      if ((e as { code?: unknown } | null | undefined)?.code === NOT_CONTROLLED && !sessionStorage.getItem(RELOADED)) {
        sessionStorage.setItem(RELOADED, '1');
        location.reload();
        await new Promise(() => {}); // the page is going away
      }
      throw e;
    }
  }

  /** Tell the worker the Snapshot changed and wait (bounded) until it reloaded its index. */
  function notifyWorker(): Promise<unknown> {
    const worker = (navigator.serviceWorker as ServiceWorkerContainer | undefined)?.controller;
    if (!worker) return Promise.resolve(null);
    return new Promise<unknown>((resolve) => {
      const channel = new MessageChannel();
      const timer = setTimeout(() => {
        resolve(null);
      }, 20000);
      channel.port1.onmessage = (e) => {
        clearTimeout(timer);
        resolve(e.data);
      };
      worker.postMessage({ type: SNAPSHOT_CHANGED }, [channel.port2]);
    });
  }

  async function refreshStatus(): Promise<void> {
    manifest = await storage.getManifest().catch(() => manifest);
    try {
      persisted = (navigator.storage as Partial<StorageManager> | undefined)?.persisted ? await navigator.storage.persisted() : null;
    } catch {
      persisted = null;
    }
  }

  async function refreshCounts(): Promise<void> {
    void loadTagInfo(); // the tag descriptions of the tooltips, from the same Snapshot
    try {
      const r = await fetch('/api/issues');
      if (!r.ok) throw new Error('HTTP ' + String(r.status));
      const d = (await r.json()) as { issues: { status: string }[] };
      issuesOpen = d.issues.filter((i) => i.status === 'open').length;
    } catch {
      issuesOpen = null;
    }
  }

  /** Ask the browser not to evict the Snapshot (Android may clear non-persistent storage). */
  async function askPersistence(): Promise<void> {
    try {
      if ((navigator.storage as Partial<StorageManager> | undefined)?.persist && !(await navigator.storage.persisted())) await navigator.storage.persist();
    } catch {
      // not available: the header shows the state
    }
  }

  /** One Sync with progress; `sync` never throws. Resolves with its result. */
  async function runSync(): Promise<SyncResult> {
    if (syncing) return { ok: false, kind: 'unexpected', message: 'A Sync is already running.' };
    syncing = true;
    syncError = '';
    syncNote = '';
    progress = 'Contacting GitHub...';
    const r = await sync(storage, {
      onProgress: ({ done, total }) => {
        progress = `Downloading files: ${String(done)} / ${String(total)}`;
      },
    });
    if (r.ok) {
      if (!r.upToDate) {
        progress = 'Indexing...';
        await notifyWorker();
        generation++;
      }
      syncNote = r.upToDate ? 'Up to date.' : `Synced: ${String(r.added)} added, ${String(r.changed)} changed, ${String(r.removed)} removed.`;
      await askPersistence();
    } else {
      syncError = `Sync failed: ${r.message} The stored copy is still shown.`;
    }
    syncing = false;
    progress = '';
    await refreshStatus();
    if (r.ok) void refreshCounts();
    return r;
  }

  /** The first Sync after sign-in. A token GitHub refuses is dropped, so the next launch asks again. */
  async function firstSync(): Promise<void> {
    signInError = '';
    const r = await runSync();
    if (r.ok) {
      phase = 'app';
      current = 'Library';
      syncError = '';
      return;
    }
    signInError = r.message;
    syncError = '';
    if (r.kind === 'auth') await storage.deleteToken().catch(() => {});
  }

  async function signIn(token: string): Promise<void> {
    signInError = '';
    try {
      await setToken(storage, token);
    } catch (e) {
      signInError = errorMessageSafe(e);
      return;
    }
    await firstSync();
  }

  async function doSignOut(): Promise<void> {
    menu = false;
    if (!confirm('Sign out? This wipes the token and the downloaded copy of the base from this phone.')) return;
    try {
      await signOut(storage);
    } catch (e) {
      syncError = `Sign out failed: ${errorMessageSafe(e)}`;
      return;
    }
    await notifyWorker();
    manifest = null;
    issuesOpen = null;
    syncError = '';
    syncNote = '';
    signInError = '';
    phase = 'signin';
  }

  async function start(): Promise<void> {
    applyTheme(undefined); // follow the system theme
    phase = 'starting';
    fatal = '';
    try {
      await workerControls();
      const token = await getToken(storage);
      await refreshStatus();
      if (!token) {
        phase = 'signin';
      } else if (manifest === null) {
        // Signed in, but the first Sync never finished: run it again.
        phase = 'signin';
        if (navigator.onLine) await firstSync();
      } else {
        phase = 'app';
        void refreshCounts();
        if (navigator.onLine) void runSync();
      }
    } catch (e) {
      fatal = errorMessageSafe(e);
      phase = 'fatal';
    }
  }

  onMount(() => {
    void start();
  });

  function go(view: View): void {
    if (view === 'Library') home++;
    filterRequest = null;
    openRequest = null;
    current = view;
    void refreshCounts();
  }

  // Tags and Authors open the Library filtered by one tag or author.
  function showLibraryFiltered(f: LibraryFilter): void {
    filterRequest = { ...f, n: ++requestCount };
    openRequest = null;
    current = 'Library';
  }

  // Authors opens a paper of an author in the Library.
  function showLibraryPaper(folder: string): void {
    filterRequest = null;
    openRequest = { folder, n: ++requestCount };
    current = 'Library';
  }

  const short = (sha: string): string => (sha ? sha.slice(0, 7) : '');
  function when(iso: string | null): string {
    if (!iso) return '';
    const d = new Date(iso);
    return Number.isNaN(d.getTime()) ? iso : d.toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
  }

  const tab = 'inline-flex shrink-0 items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-sm font-medium whitespace-nowrap transition-colors';
  const idle = 'text-slate-600 hover:bg-slate-100 dark:text-slate-300 dark:hover:bg-slate-800';
  const active = 'bg-slate-900 text-white dark:bg-slate-100 dark:text-slate-900';
</script>

<svelte:window
  ononline={() => {
    online = true;
  }}
  onoffline={() => {
    online = false;
  }}
  onclick={(e: MouseEvent) => menu && !(e.target as Element).closest('[data-menu]') && (menu = false)} />

{#if phase === 'starting'}
  <p class="p-4">Starting...</p>
{:else if phase === 'fatal'}
  <div class="mx-auto flex max-w-xl flex-col gap-3 p-4">
    <h1>LiterArthur</h1>
    <p class="err">{fatal}</p>
    <div class="flex gap-2">
      <button class="btn btn-primary" onclick={start}>Retry</button>
      <button class="btn" onclick={() => {
          location.reload();
        }}>Reload</button>
    </div>
  </div>
{:else if phase === 'signin'}
  <main class="px-3 py-4 sm:px-6">
    <SignIn busy={syncing} {progress} error={signInError} onsubmit={signIn} />
    {#if !online}<p class="warn mx-auto mt-3 max-w-xl">Offline: connect to sign in and download the base.</p>{/if}
  </main>
{:else}
  <div class="min-h-screen">
    <header class="sticky top-0 z-10 border-b border-slate-200 bg-white/90 backdrop-blur dark:border-slate-800 dark:bg-slate-950/90">
      <div class="mx-auto flex max-w-[110rem] items-center gap-2 px-3 pt-2 sm:px-6">
        <span class="grid size-8 shrink-0 place-items-center rounded-lg bg-indigo-600 font-bold text-white">L</span>
        <!-- Four views on a phone: the row scrolls sideways when it does not fit. -->
        <nav class="flex min-w-0 flex-1 items-center gap-1 overflow-x-auto">
          <button class="{tab} {current === 'Library' ? active : idle}" onclick={() => {
            go('Library');
          }}>Library</button>
          <button class="{tab} {current === 'Issues' ? active : idle}" onclick={() => {
            go('Issues');
          }}>Issues ({issuesOpen ?? '?'})</button>
          <button class="{tab} {current === 'Tags' ? active : idle}" onclick={() => {
            go('Tags');
          }}>Tags</button>
          <button class="{tab} {current === 'Authors' ? active : idle}" onclick={() => {
            go('Authors');
          }}>Authors</button>
        </nav>
        <button
          class="btn shrink-0 px-2.5"
          disabled={syncing || !online}
          title={online ? 'Download what changed on main' : 'Offline'}
          onclick={runSync}>{syncing ? 'Syncing...' : 'Sync'}</button>
        <div class="relative shrink-0" data-menu>
          <button
            class="grid size-9 place-items-center rounded-lg text-lg text-slate-600 hover:bg-slate-100 dark:text-slate-300 dark:hover:bg-slate-800"
            aria-label="Menu"
            aria-expanded={menu}
            onclick={() => (menu = !menu)}>⋮</button>
          {#if menu}
            <ul class="absolute top-full right-0 z-20 mt-1 min-w-40 list-none rounded-lg border border-slate-200 bg-white p-1 shadow-lg dark:border-slate-700 dark:bg-slate-800" role="menu">
              <li>
                <button class="w-full rounded-md px-3 py-2 text-left text-sm text-rose-700 hover:bg-slate-100 dark:text-rose-300 dark:hover:bg-slate-700" role="menuitem" onclick={doSignOut}>Sign out</button>
              </li>
            </ul>
          {/if}
        </div>
      </div>
      <div class="mx-auto flex max-w-[110rem] flex-wrap items-center gap-x-3 gap-y-0.5 px-3 pt-1 pb-2 sm:px-6">
        {#if manifest}
          <small title={manifest.commit}>Synced at <span class="font-mono">{short(manifest.commit)}</span> ({when(manifest.date ?? manifest.syncedAt)})</small>
        {:else}
          <small>Not synced</small>
        {/if}
        {#if !online}<span class="badge warning">offline</span>{/if}
        {#if persisted === true}
          <small title="The browser will not clear the downloaded copy on its own">storage: persistent</small>
        {:else if persisted === false}
          <small class="text-amber-700 dark:text-amber-300" title="The browser may clear the downloaded copy when space runs low">storage: not persistent</small>
        {/if}
      </div>
      {#if syncing && progress}
        <div class="mx-auto max-w-[110rem] px-3 pb-2 sm:px-6"><small aria-live="polite">{progress}</small></div>
      {/if}
    </header>

    <main class="mx-auto max-w-[110rem] px-3 py-4 sm:px-6">
      {#if syncError}
        <div class="err mb-3 flex items-start gap-2" role="alert">
          <span class="flex-1">{syncError}</span>
          <button class="shrink-0 px-1" aria-label="Dismiss" onclick={() => (syncError = '')}>×</button>
        </div>
      {:else if syncNote}
        <p class="mb-3"><small>{syncNote}</small></p>
      {/if}
      {#key generation}
        {#if current === 'Library'}
          <Library {home} {filterRequest} {openRequest} />
        {:else if current === 'Issues'}
          <Issues onchange={refreshCounts} />
        {:else if current === 'Tags'}
          <Tags onfilter={showLibraryFiltered} />
        {:else}
          <Authors onfilter={showLibraryFiltered} onopen={showLibraryPaper} />
        {/if}
      {/key}
    </main>
  </div>
{/if}
