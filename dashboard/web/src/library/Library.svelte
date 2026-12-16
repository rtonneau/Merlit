<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { SvelteSet } from 'svelte/reactivity';
  import Paper from '../paper/Paper.svelte';
  import Ingest from '../ingest/Ingest.svelte';
  import { tagTitle } from '../tagInfo.svelte.js';
  import type { OneUse } from '../oneUse.js';
  import { ALL_PAPERS, PAPERS_TYPE, actedOn, controlsOf, editCollection, entryName, filtersLine, isFixed, matchesControls, papersChanged, papersIn, papersOfParent, sameAsSaved, savedFilters, searchUrl, type Entry } from '../collections/collections.js';
  import SmartForm from '../collections/SmartForm.svelte';
  import { errorText } from '../shared/errors.js';
  import CollectionMenu from '../collections/CollectionMenu.svelte';
  import type { ApiError, CollectionList, CollectionView, Filters, Library as LibraryList, Paper as PaperRow, SearchResult } from '../generated/api.js';
  import type { LibraryFilter, FilterRequest, OpenRequest } from '../shared/types.js';
  import type { Check, LibraryControls, PapersList, Views } from '../screen/index.js';

  let papers = $state<PaperRow[]>([]);
  let errors = $state<LibraryList['errors']>([]);
  let loading = $state(true);
  let failure = $state('');
  let tag = $state('');
  let author = $state('');
  let year = $state('');
  let q = $state('');
  let searchBox = $state<HTMLInputElement>();
  let open = $state<{ folder: string; page: number; si: boolean; tab?: string } | null>(null); // the paper view
  // home: bumped by the top-nav Library button (and by an entry of the side bar). adding: whether the
  // Add papers panel shows (the App owns it). filterRequest: { tag } or { author } plus a counter n, from any tag or author clicked.
  // entry: the entry of the side bar whose papers are shown; collections: what each entry holds.
  // onfilter: a tag or an author was clicked; onpapers: the papers were loaded.
  // views: the registry of the agent's screen commands (src/screen; desktop only).
  interface Props {
    home?: number;
    adding?: boolean;
    addClick?: OneUse | null;
    filterRequest?: FilterRequest | null;
    openRequest?: OpenRequest | null;
    entry?: Entry;
    collections?: CollectionList | null;
    onfilter: (filter: LibraryFilter) => void;
    onpapers: () => unknown;
    /** A Collection was edited, or the edit was refused: read the Collections again. */
    onchange?: () => Promise<void>;
    views?: Views | null;
  }
  let { home = 0, adding = $bindable(false), addClick = null, filterRequest = null, openRequest = null, entry = ALL_PAPERS, collections = null, onfilter, onpapers, onchange = () => Promise.resolve(), views = null }: Props = $props();

  // Close the paper, clear every other filter and the text, set the requested filter.
  function applyFilter(f: LibraryFilter) {
    open = null;
    year = '';
    q = '';
    tag = f.tag ?? '';
    author = f.author ?? '';
    searchFailure = '';
    editing = null;
    saving = false;
    smartFailure = '';
  }

  $effect(() => {
    if (filterRequest) applyFilter(filterRequest);
  });

  // A paper to open, from the Authors view: { folder } plus a counter n.
  $effect(() => {
    if (openRequest) open = { folder: openRequest.folder, page: openRequest.page ?? 1, si: openRequest.si ?? false };
  });

  // The Library button goes back to the full Library: it closes a paper and clears every filter and
  // the text. So does an entry of the side bar; Recently added also drops the column sort, so that it
  // opens newest first. Only a change of `home` does: the effects run in order at mount, and this one must not
  // undo a filter `filterRequest` set or close a paper `openRequest` just opened.
  let lastHome: number | undefined; // undefined until the first run, which only records the value seen at mount
  $effect(() => {
    if (lastHome !== undefined && home !== lastHome) {
      applyFilter({});
      if (isFixed(entry, 'recent')) sortBy = '';
    }
    lastHome = home;
  });

  // Full-text search (Enter): { query, total, indexed_files, hits }, and the request it answers
  let result = $state<(SearchResult & { url: string }) | null>(null);
  let searchFailure = $state('');
  let busy = $state(false);
  let seq = 0;

  async function fetchPapers(): Promise<LibraryList> {
    const r = await fetch('/api/papers');
    if (!r.ok) throw new Error('HTTP ' + String(r.status));
    return r.json() as Promise<LibraryList>;
  }

  function takePapers(d: PapersList) {
    // The server's papers carry a title and an added date too (src/papers.rs `Paper`).
    papers = d.papers as PaperRow[];
    errors = d.errors;
    failure = '';
    loading = false;
    onpapers();
  }

  function loadPapers() {
    return fetchPapers()
      .then(takePapers)
      .catch((e: unknown) => (failure = String(e)))
      .finally(() => (loading = false));
  }

  let firstLoad: Promise<unknown> | undefined;
  $effect(() => {
    firstLoad = loadPapers();
  });
  // A paper added or removed elsewhere (a synced file) is seen first in the side bar's list, which is
  // loaded every 10 s: the papers then follow. Only a new list starts this, never the papers themselves.
  $effect(() => {
    if (collections && !untrack(() => loading || !papersChanged(papers, collections))) void loadPapers();
  });

  // The open Smart collection, and the one whose saved filters are being edited (the controls then
  // hold them, and match within its parent). `saving`: the form of a new Smart collection is open.
  let openSmart = $derived('collection' in entry ? collections?.collections.find((c) => c.id === entry.collection && c.kind === 'smart' && c.filters) : undefined);
  let editing = $state<string | null>(null);
  let editedSmart = $derived<CollectionView | undefined>(editing === null ? undefined : collections?.collections.find((c) => c.id === editing));
  let saving = $state(false);
  let smartFailure = $state('');
  // A paper covers the form, which ends it: what was typed in it is gone.
  $effect(() => {
    if (open) saving = false;
  });
  let controlValues = $derived({ tag, author, year, text: q });
  let filtersSet = $derived(savedFilters(controlValues));

  // What the open entry shows: the filters, the sorting and the search cover these papers only.
  let inEntry = $derived(editedSmart ? papersOfParent(papers, editedSmart, collections) : papersIn(papers, entry, collections));

  const uniq = <T,>(xs: T[]) => [...new Set(xs)].sort();
  let tags = $derived(uniq(inEntry.flatMap((p) => p.tags)));
  let authorNames = $derived(uniq(inEntry.flatMap((p) => p.authors)));
  let years = $derived(uniq(inEntry.map((p) => p.year).filter((y) => y != null)));
  // Filters combine: a paper must match every one that is set; the box matches key, title, folder, tags, authors.
  let shown = $derived(inEntry.filter((p) => matchesControls(p, controlValues)));
  // Column sort: a header click sorts ascending, a second click descending. With no
  // column chosen the server's order stays (folders; in an entry of the side bar, its own). No year (or added date) sorts last; ties by key.
  type SortCol = '' | 'key' | 'year' | 'added' | 'title';
  let sortBy = $state<SortCol>('');
  let sortDir = $state(1); // 1 ascending, -1 descending
  function sortOn(col: SortCol) {
    if (sortBy === col) sortDir = -sortDir;
    else {
      sortBy = col;
      sortDir = 1;
    }
  }
  const byText = (a: string, b: string) => a.localeCompare(b, undefined, { sensitivity: 'base', numeric: true });
  // A paper's value in a sort column, whatever its type.
  const cell = (p: PaperRow, col: SortCol) => (p as unknown as Partial<Record<string, string | number | null>>)[col];
  let sorted = $derived.by(() => {
    if (!sortBy) return shown;
    const col = sortBy;
    return [...shown].sort((a, b) => {
      let c: number;
      if (col === 'year' || col === 'added') {
        const x = cell(a, col), y = cell(b, col);
        if (x == null || y == null || x === '' || y === '') {
          if (x != null && x !== '') return -1;
          if (y != null && y !== '') return 1;
          c = 0;
          // Years against years, dates against dates: compared as JavaScript compares them.
        } else c = ((x as number) < (y as number) ? -1 : (x as number) > (y as number) ? 1 : 0) * sortDir;
      } else c = byText(String(cell(a, col) ?? ''), String(cell(b, col) ?? '')) * sortDir;
      return c || byText(a.key, b.key);
    });
  });
  const sortCols: [SortCol, string][] = [
    ['key', 'Key'],
    ['year', 'Year'],
    ['added', 'Added'],
    ['title', 'Title'],
  ];

  // The ticked rows, by folder: cleared when another entry opens. A ticked row that a filter hides
  // stays ticked but is not acted on. A drag or a right-click on a ticked row is about all of them.
  const ticked = new SvelteSet<string>();
  $effect(() => {
    void JSON.stringify(entry);
    ticked.clear();
  });
  let shownFolders = $derived(sorted.map((p) => p.folder));
  let tickedShown = $derived(shownFolders.filter((f) => ticked.has(f)));
  let allTicked = $derived(shownFolders.length > 0 && tickedShown.length === shownFolders.length);
  function tickAll(on: boolean) {
    for (const f of shownFolders) {
      if (on) ticked.add(f);
      else ticked.delete(f);
    }
  }
  function tick1(folder: string, on: boolean) {
    if (on) ticked.add(folder);
    else ticked.delete(folder);
  }

  // The right-click menu: the row, and where the pointer was.
  let context = $state<{ folder: string; x: number; y: number } | null>(null);
  async function closeContext(refocus: boolean) {
    const folder = context?.folder;
    context = null;
    if (!refocus) return;
    await tick();
    document.querySelector<HTMLElement>(`tr[data-folder="${CSS.escape(folder ?? '')}"]`)?.focus();
  }
  // The open Collection, when hand-picked: the papers can be taken out of it.
  let openPicked = $derived('collection' in entry && collections?.collections.find((c) => c.id === entry.collection)?.kind === 'picked' ? entry.collection : null);

  let byFolder = $derived<Partial<Record<string, PaperRow>>>(Object.fromEntries(papers.map((p) => [p.folder, p])));

  // A new query or another entry clears the full-text hits of the old one.
  let url = $derived(searchUrl(q.trim(), entry));
  $effect(() => {
    if (result && result.url !== url) result = null;
  });

  function edit(smart: CollectionView & { filters: Filters }) {
    const c = controlsOf(smart.filters);
    tag = c.tag;
    author = c.author;
    year = c.year;
    q = c.text;
    result = null;
    searchFailure = '';
    smartFailure = '';
    saving = false;
    editing = smart.id;
  }

  function stopEditing() {
    editing = null;
    saving = false;
    smartFailure = '';
    tag = author = year = q = '';
  }

  async function saveEdit() {
    if (!editedSmart || !filtersSet) return;
    smartFailure = '';
    try {
      await editCollection('PUT', `/api/collections/${encodeURIComponent(editedSmart.id)}`, { filters: filtersSet });
      stopEditing();
    } catch (e) {
      smartFailure = errorText(e);
    }
    await onchange();
  }

  // A new Smart collection was saved: the controls stay as the user left them, except after an edit, which ends (the saved ones are untouched).
  async function savedNew() {
    if (editing !== null) stopEditing();
    saving = false;
    await onchange();
  }

  // Returns the result shown, { error }, or null when a later search replaced this one.
  async function fullText(): Promise<SearchResult | { error: string } | null> {
    const query = q.trim();
    if (!query || editedSmart) return null;
    const asked = url;
    const mine = ++seq;
    busy = true;
    searchFailure = '';
    try {
      const r = await fetch(asked);
      const d = (await r.json()) as SearchResult & Partial<ApiError>;
      if (!r.ok) throw new Error(d.error || 'HTTP ' + String(r.status));
      if (mine !== seq) return null;
      result = { ...d, query, url: asked };
      return d;
    } catch (e) {
      if (mine !== seq) return null;
      searchFailure = String(e);
      return { error: searchFailure };
    } finally {
      if (mine === seq) busy = false;
    }
  }

  const controls: LibraryControls = {
    // The first load has ended (a failed one shows in the view).
    ready: () => firstLoad as Promise<void>,
    unsaved: () =>
      editedSmart?.filters && !sameAsSaved(controlValues, editedSmart.filters)
        ? `the filters of the smart collection \u201c${editedSmart.name}\u201d are edited and not saved`
        : saving && filtersSet
          ? 'the form of a new smart collection is open and not saved'
          : null,
    state: () => ({
      folder: open?.folder ?? null,
      filters: { tag, author, year, text: q },
      search: result ? { text: result.query, total: result.total, shown: result.hits.length } : null,
    }),
    editing: () => (editedSmart ? `the user is editing the saved filters of the smart collection \u201c${editedSmart.name}\u201d in the filter controls; the user must save or cancel that first` : null),
    take: takePapers,
    // Closes an open paper and sets the filters given.
    setFilters(f) {
      open = null;
      tag = f.tag ?? tag;
      author = f.author ?? author;
      year = f.year ?? year;
      q = f.text ?? q;
    },
    async search(text) {
      open = null;
      q = text;
      const found = await fullText();
      if (!found) throw new Error('another search replaced this one before it ended');
      if ('error' in found && found.error) throw new Error('the search failed: ' + found.error);
      return found as SearchResult;
    },
    openPaper(to) {
      open = to;
    },
    async focusSearch() {
      open = null;
      await tick();
      searchBox?.focus();
    },
    // `ingest: false`: without the Add papers panel (after an agent's change, which adds no PDF).
    async refresh(check: Check, { ingest = true } = {}) {
      const d = await fetchPapers();
      check();
      takePapers(d);
      if (result) {
        const found = await fullText();
        if (found && 'error' in found && found.error) throw new Error('the search failed: ' + found.error);
      }
      if (ingest) await views?.get('ingest')?.refresh(check);
    },
  };
  $effect(() => views?.register('library', controls));

  const kindLabel: Partial<Record<string, string>> = { lite: 'text', si: 'supplement', card: 'card', note: 'note' };

  function openHit(h: SearchResult['hits'][number]) {
    if (!h.paper || !byFolder[h.paper]) return;
    open = { folder: h.paper, page: h.page ?? 1, si: h.kind === 'si' };
  }
</script>

{#if open}
  {#key open.folder}
    <Paper folder={open.folder} page={open.page} si={open.si} tab={open.tab} {views} {collections} {onchange} onclose={() => (open = null)} onsaved={loadPapers} {onfilter} onopen={(f: string) => (open = { folder: f, page: 1, si: false })} />
  {/key}
{:else if loading}
  <p>Loading...</p>
{:else if failure}
  <p class="err">Cannot load papers: {failure}</p>
{:else}
  <Ingest {papers} bind:open={adding} click={addClick} ondone={loadPapers} {views} />
  <div class="card mb-4 flex flex-wrap items-center gap-3 p-3">
    <div class="relative min-w-[20rem] flex-1">
      <svg class="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-slate-400 dark:text-slate-500" viewBox="0 0 20 20" fill="currentColor"><path fill-rule="evenodd" d="M9 3.5a5.5 5.5 0 1 0 0 11 5.5 5.5 0 0 0 0-11ZM2 9a7 7 0 1 1 12.45 4.39l3.08 3.08a.75.75 0 1 1-1.06 1.06l-3.08-3.08A7 7 0 0 1 2 9Z" clip-rule="evenodd" /></svg>
      <input
        type="search"
        bind:this={searchBox}
        class="w-full pl-8"
        placeholder="Filter by key, title, tag or author — press Enter to search the full text"
        bind:value={q}
        onkeydown={(e) => e.key === 'Enter' && fullText()}
      />
    </div>
    <button class="btn" disabled={!q.trim() || busy || !!editedSmart} title={editedSmart ? 'The full-text search is off while the filters are edited' : undefined} onclick={fullText}>{busy ? 'Searching...' : 'Full text'}</button>
    <select bind:value={tag}>
      <option value="">All tags</option>
      {#each tags as t, i (i)}<option value={t}>{t}</option>{/each}
      <!-- A filter that no paper of the open entry has, set by a screen command (also below). -->
      {#if tag && !tags.includes(tag)}<option value={tag}>{tag}</option>{/if}
    </select>
    <select bind:value={author}>
      <option value="">All authors</option>
      {#each authorNames as a, i (i)}<option value={a}>{a}</option>{/each}
      {#if author && !authorNames.includes(author)}<option value={author}>{author}</option>{/if}
    </select>
    <select bind:value={year}>
      <option value="">All years</option>
      {#each years as y, i (i)}<option value={String(y)}>{y}</option>{/each}
      {#if year && !years.some((y) => String(y) === year)}<option value={year}>{year}</option>{/if}
    </select>
    <small>{shown.length} of {inEntry.length} papers{editedSmart ? (editedSmart.parent ? ` in “${entryName({ collection: editedSmart.parent }, collections)}”` : '') : isFixed(entry, 'all') ? '' : ` in “${entryName(entry, collections)}”`}</small>
    {#if !editedSmart && filtersSet}<button class="btn" onclick={() => (saving = true)}>Save as smart collection</button>{/if}
    <CollectionMenu label="Add to collection" list={collections} folders={tickedShown} disabled={tickedShown.length === 0} {onchange} />
    {#if tickedShown.length}<small>{tickedShown.length} ticked</small>{/if}
  </div>

  {#if saving && filtersSet}
    <SmartForm list={collections} filters={filtersSet} parent={editedSmart ? editedSmart.parent : openPicked} onsaved={savedNew} oncancel={() => (saving = false)} />
  {/if}
  {#if editedSmart}
    <div class="card mb-4 flex flex-wrap items-center gap-3 p-3">
      <span>Editing the filters of “{editedSmart.name}”; they match within {editedSmart.parent ? `“${entryName({ collection: editedSmart.parent }, collections)}”` : 'the whole base'}.</span>
      <button class="btn" disabled={!filtersSet} onclick={() => void saveEdit()}>Save</button>
      <button class="btn" disabled={!filtersSet} onclick={() => (saving = true)}>Save as new…</button>
      <button class="btn" onclick={stopEditing}>Cancel</button>
      {#if smartFailure}<span class="err" role="alert">{smartFailure}</span>{/if}
    </div>
  {:else if openSmart?.filters}
    <div class="card mb-4 flex flex-wrap items-center gap-3 p-3">
      <span>Smart collection, saved filters: <strong>{filtersLine(openSmart.filters)}</strong>{#if openSmart.tag_missing} (its tag no longer exists){/if}</span>
      <button class="btn" onclick={() => { if (openSmart.filters) edit({ ...openSmart, filters: openSmart.filters }); }}>Edit filters</button>
    </div>
  {/if}

  {#if errors.length}
    <div class="err mb-4">
      <strong>{errors.length} card(s) could not be read:</strong>
      <ul>
        {#each errors as e, i (i)}<li><code>{e.folder}</code>: {e.error}</li>{/each}
      </ul>
    </div>
  {/if}

  {#if searchFailure}<p class="err mb-4">Search failed: {searchFailure}</p>{/if}
  {#if result && !editedSmart}
    <section class="card mb-4 p-4">
      <div class="mb-2 flex items-baseline gap-3">
        <h2 class="m-0">Full-text matches for “{result.query}”</h2>
        <small>
          {result.total} match{result.total === 1 ? '' : 'es'} in {result.indexed_files} files
          {#if result.total > result.hits.length}(showing {result.hits.length}){/if}
        </small>
        <button class="btn ml-auto" onclick={() => (result = null)}>Close</button>
      </div>
      {#if result.hits.length === 0}
        <p>No match. Plain text, case and spacing ignored: <code>2 µm</code> finds <code>2 \( \mu \) m</code>.</p>
      {:else}
        <ul class="m-0 flex max-h-[45vh] list-none flex-col gap-2 overflow-auto p-0">
          {#each result.hits as h (h.file + ':' + String(h.offset))}
            <li>
              <button
                class="w-full rounded-lg border border-slate-200 p-2.5 text-left hover:border-indigo-400 hover:bg-indigo-50/50 dark:border-slate-700 dark:hover:border-indigo-400 dark:hover:bg-indigo-400/10 disabled:cursor-default disabled:hover:border-slate-200 dark:disabled:hover:border-slate-700 disabled:hover:bg-transparent"
                disabled={!h.paper || !byFolder[h.paper]}
                onclick={() => { openHit(h); }}>
                <div class="flex flex-wrap items-baseline gap-2 text-xs">
                  <span class="font-semibold text-slate-800 dark:text-slate-100">{byFolder[h.paper as string]?.key ?? h.paper ?? h.file}</span>
                  <span class="badge">{kindLabel[h.kind] ?? h.kind}</span>
                  {#if h.page != null}<span class="badge decided">{h.kind === 'si' ? 'SI' : 'PDF'} p. {h.page}</span>{/if}
                </div>
                <p class="mt-1 text-[0.85rem] break-words whitespace-pre-wrap text-slate-600 dark:text-slate-300">{h.before}<mark class="rounded bg-amber-200 px-0.5 dark:bg-amber-400/30 dark:text-amber-100">{h.matched}</mark>{h.after}</p>
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    </section>
  {/if}

  <div class="card overflow-hidden">
    <table>
      <thead>
        <tr>
          <th class="w-8">
            <input
              type="checkbox"
              aria-label="Tick all the shown papers"
              checked={allTicked}
              indeterminate={tickedShown.length > 0 && !allTicked}
              onchange={(e) => { tickAll(e.currentTarget.checked); }} />
          </th>
          {#each sortCols as [col, label], i (i)}
            <th aria-sort={sortBy === col ? (sortDir > 0 ? 'ascending' : 'descending') : 'none'}>
              <button
                type="button"
                class="inline-flex cursor-pointer items-center gap-1 uppercase tracking-wide hover:text-indigo-700 dark:hover:text-indigo-300"
                title="Sort by {label}"
                onclick={() => { sortOn(col); }}>
                {label}<span class="w-3 text-[0.7em]">{sortBy === col ? (sortDir > 0 ? '▲' : '▼') : ''}</span>
              </button>
            </th>
          {/each}
          <th>Tags</th>
        </tr>
      </thead>
      <tbody>
        {#each sorted as p (p.folder)}
          <tr
            class="cursor-pointer"
            data-folder={p.folder}
            tabindex="0"
            draggable="true"
            onclick={() => (open = { folder: p.folder, page: 1, si: false })}
            onkeydown={(e) => { if (e.key === 'Enter' && e.target === e.currentTarget) open = { folder: p.folder, page: 1, si: false }; }}
            oncontextmenu={(e) => { e.preventDefault(); context = { folder: p.folder, x: e.clientX, y: e.clientY }; }}
            ondragstart={(e) => {
              e.dataTransfer?.setData(PAPERS_TYPE, JSON.stringify(actedOn(shownFolders, ticked, p.folder)));
              if (e.dataTransfer) e.dataTransfer.effectAllowed = 'copy';
            }}>
            <td onclick={(e) => { e.stopPropagation(); }}>
              <input type="checkbox" aria-label="Tick {p.key}" checked={ticked.has(p.folder)} onchange={(e) => { tick1(p.folder, e.currentTarget.checked); }} />
            </td>
            <td class="font-medium whitespace-nowrap text-indigo-700 dark:text-indigo-300">{p.key}</td>
            <td>{p.year ?? ''}</td>
            <td class="whitespace-nowrap tabular-nums">{p.added ?? ''}</td>
            <td class="text-slate-800 dark:text-slate-200">{p.title}</td>
            <td><div class="flex flex-wrap gap-1">{#each p.tags as t, i (i)}<button
                  type="button"
                  class="badge cursor-pointer hover:ring-indigo-400 dark:hover:ring-indigo-400"
                  title={tagTitle(t) ?? `Show the ${t} papers`}
                  onclick={(e) => {
                    e.stopPropagation();
                    onfilter({ tag: t });
                  }}>{t}</button>{/each}</div></td>
          </tr>
        {:else}
          <tr><td colspan="7">{inEntry.length ? 'No paper matches the filters.' : 'No paper here.'}</td></tr>
        {/each}
      </tbody>
    </table>
  </div>
  {#if context}
    <CollectionMenu list={collections} folders={actedOn(shownFolders, ticked, context.folder)} at={context} removeFrom={openPicked} {onchange} onclose={(refocus: boolean) => { void closeContext(refocus); }} />
  {/if}
{/if}
