<script lang="ts">
  import Paper from '../paper/Paper.svelte';
  import Ingest from '../ingest/Ingest.svelte';
  import { tagTitle } from '../tagInfo.svelte.js';
  import { readOnly } from '../mode.js';
  import type { OneUse } from '../oneUse.js';
  import type { LibraryFilter, FilterRequest, OpenRequest } from '../shared/types.js';
  import type { Check, LibraryControls, PaperEntry, PapersList, SearchHit, Views } from '../screen/index.js';

  /** A paper of the list (`GET /api/papers`, src/papers.rs `Paper`). */
  type LibraryPaper = PaperEntry & { title: string; added?: string | null };

  /** `GET /api/search`. */
  interface SearchResponse {
    query: string;
    total: number;
    indexed_files: number;
    hits: SearchHit[];
  }

  let papers = $state<LibraryPaper[]>([]);
  let errors = $state<PapersList['errors']>([]);
  let loading = $state(true);
  let failure = $state('');
  let tag = $state('');
  let author = $state('');
  let year = $state('');
  let q = $state('');
  let open = $state<{ folder: string; page: number; si: boolean; tab?: string } | null>(null); // the paper view
  // home, add: bumped by the top-nav Library and Add papers buttons. filterRequest: { tag } or
  // { author } plus a counter n, from the Authors view.
  // views: the registry of the agent's screen commands (src/screen; desktop only).
  interface Props {
    home?: number;
    add?: number;
    addClick?: OneUse | null;
    filterRequest?: FilterRequest | null;
    openRequest?: OpenRequest | null;
    views?: Views | null;
  }
  let { home = 0, add = 0, addClick = null, filterRequest = null, openRequest = null, views = null }: Props = $props();

  // Close the paper, clear every other filter and the text, set the requested filter.
  function applyFilter(f: LibraryFilter) {
    open = null;
    year = '';
    q = '';
    tag = f.tag ?? '';
    author = f.author ?? '';
  }

  $effect(() => {
    if (filterRequest) applyFilter(filterRequest);
  });

  // A paper to open, from the Authors view: { folder } plus a counter n.
  $effect(() => {
    if (openRequest) open = { folder: openRequest.folder, page: 1, si: false };
  });

  // The Library button goes back to the full Library: it closes a paper and clears every filter and
  // the text. Only a change of `home` does: the effects run in order at mount, and this one must not
  // undo a filter `filterRequest` set or close a paper `openRequest` just opened.
  let lastHome: number | undefined; // undefined until the first run, which only records the value seen at mount
  $effect(() => {
    if (lastHome !== undefined && home !== lastHome) applyFilter({});
    lastHome = home;
  });

  // Full-text search (Enter): { query, total, indexed_files, hits }
  let result = $state<SearchResponse | null>(null);
  let searchFailure = $state('');
  let busy = $state(false);
  let seq = 0;

  async function fetchPapers(): Promise<PapersList> {
    const r = await fetch('/api/papers');
    if (!r.ok) throw new Error('HTTP ' + String(r.status));
    return r.json() as Promise<PapersList>;
  }

  function takePapers(d: PapersList) {
    // The server's papers carry a title and an added date too (src/papers.rs `Paper`).
    papers = d.papers as LibraryPaper[];
    errors = d.errors;
    failure = '';
    loading = false;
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

  const uniq = <T,>(xs: T[]) => [...new Set(xs)].sort();
  let tags = $derived(uniq(papers.flatMap((p) => p.tags)));
  let authorNames = $derived(uniq(papers.flatMap((p) => p.authors ?? [])));
  let years = $derived(uniq(papers.map((p) => p.year).filter((y) => y != null)));
  let needle = $derived(q.trim().toLowerCase());
  // Filters combine: a paper must match every one that is set; the box matches key, title, tags, authors.
  let shown = $derived(
    papers.filter(
      (p) =>
        (!tag || p.tags.includes(tag)) &&
        (!author || (p.authors ?? []).includes(author)) &&
        (!year || String(p.year) === year) &&
        (!needle ||
          p.key.toLowerCase().includes(needle) ||
          p.title.toLowerCase().includes(needle) ||
          p.folder.toLowerCase().includes(needle) ||
          p.tags.some((t) => t.toLowerCase().includes(needle)) ||
          (p.authors ?? []).some((a) => a.toLowerCase().includes(needle)))
    )
  );
  // Column sort: a header click sorts ascending, a second click descending. With no
  // column chosen the server's folder order stays. No year (or added date) sorts last; ties by key.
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
  const cell = (p: LibraryPaper, col: SortCol) => (p as unknown as Partial<Record<string, string | number | null>>)[col];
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

  let byFolder = $derived<Partial<Record<string, LibraryPaper>>>(Object.fromEntries(papers.map((p) => [p.folder, p])));

  // A new query clears the full-text hits of the old one.
  $effect(() => {
    // eslint-disable-next-line @typescript-eslint/no-unused-expressions -- reads `q`, so that the effect runs again when it changes
    q;
    if (result && result.query !== q.trim()) result = null;
  });

  // Returns the result shown, { error }, or null when a later search replaced this one.
  async function fullText(): Promise<SearchResponse | { error: string } | null> {
    const query = q.trim();
    if (!query) return null;
    const mine = ++seq;
    busy = true;
    searchFailure = '';
    try {
      const r = await fetch('/api/search?q=' + encodeURIComponent(query));
      if (!r.ok) throw new Error('HTTP ' + String(r.status));
      const d = (await r.json()) as SearchResponse;
      if (mine !== seq) return null;
      result = { ...d, query };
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
    state: () => ({
      folder: open?.folder ?? null,
      filters: { tag, author, year, text: q },
      search: result ? { text: result.query, total: result.total, shown: result.hits.length } : null,
    }),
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
      return found as SearchResponse;
    },
    openPaper(to) {
      open = to;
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

  function openHit(h: SearchHit) {
    if (!h.paper || !byFolder[h.paper]) return;
    open = { folder: h.paper, page: h.page ?? 1, si: h.kind === 'si' };
  }
</script>

{#if open}
  {#key open.folder}
    <Paper folder={open.folder} page={open.page} si={open.si} tab={open.tab} {views} onclose={() => (open = null)} onsaved={loadPapers} onfilter={applyFilter} onopen={(f: string) => (open = { folder: f, page: 1, si: false })} />
  {/key}
{:else if loading}
  <p>Loading...</p>
{:else if failure}
  <p class="err">Cannot load papers: {failure}</p>
{:else}
  {#if !readOnly}<Ingest {papers} reveal={add} click={addClick} ondone={loadPapers} {views} />{/if}
  <div class="card mb-4 flex flex-wrap items-center gap-3 p-3">
    <div class="relative flex-1 {readOnly ? 'min-w-full sm:min-w-[20rem]' : 'min-w-[20rem]'}">
      <svg class="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-slate-400 dark:text-slate-500" viewBox="0 0 20 20" fill="currentColor"><path fill-rule="evenodd" d="M9 3.5a5.5 5.5 0 1 0 0 11 5.5 5.5 0 0 0 0-11ZM2 9a7 7 0 1 1 12.45 4.39l3.08 3.08a.75.75 0 1 1-1.06 1.06l-3.08-3.08A7 7 0 0 1 2 9Z" clip-rule="evenodd" /></svg>
      <input
        type="search"
        class="w-full pl-8"
        placeholder={readOnly ? 'Filter, or Enter for full text' : 'Filter by key, title, tag or author — press Enter to search the full text'}
        bind:value={q}
        onkeydown={(e) => e.key === 'Enter' && fullText()}
      />
    </div>
    <button class="btn" disabled={!q.trim() || busy} onclick={fullText}>{busy ? 'Searching...' : 'Full text'}</button>
    <select bind:value={tag}>
      <option value="">All tags</option>
      {#each tags as t, i (i)}<option value={t}>{t}</option>{/each}
      <!-- A tag of the tag list that no paper has, set by a screen command. -->
      {#if tag && !tags.includes(tag)}<option value={tag}>{tag}</option>{/if}
    </select>
    <select bind:value={author}>
      <option value="">All authors</option>
      {#each authorNames as a, i (i)}<option value={a}>{a}</option>{/each}
    </select>
    <select bind:value={year}>
      <option value="">All years</option>
      {#each years as y, i (i)}<option value={String(y)}>{y}</option>{/each}
    </select>
    <small>{shown.length} of {papers.length} papers</small>
  </div>

  {#if errors.length}
    <div class="err mb-4">
      <strong>{errors.length} card(s) could not be read:</strong>
      <ul>
        {#each errors as e, i (i)}<li><code>{e.folder}</code>: {e.error}</li>{/each}
      </ul>
    </div>
  {/if}

  {#if searchFailure}<p class="err mb-4">Search failed: {searchFailure}</p>{/if}
  {#if result}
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

  {#if readOnly}
    <!-- Phone width: one card per paper instead of the table (the table from md up). -->
    <div class="mb-2 flex flex-wrap items-center gap-2 md:hidden">
      <small>Sort</small>
      <select
        value={sortBy ? `${sortBy}:${String(sortDir)}` : ''}
        onchange={(e) => {
          const [col, dir] = e.currentTarget.value.split(':');
          sortBy = (col || '') as SortCol;
          sortDir = Number(dir) || 1;
        }}>
        <option value="">Folder</option>
        {#each sortCols as [col, label], i (i)}
          <option value="{col}:1">{label} ▲</option>
          <option value="{col}:-1">{label} ▼</option>
        {/each}
      </select>
    </div>
    <ul class="m-0 flex list-none flex-col gap-2 p-0 md:hidden">
      {#each sorted as p (p.folder)}
        <!-- The card opens the paper; a tag filters the Library by it. -->
        <li class="card p-3 hover:border-indigo-400 dark:hover:border-indigo-400">
          <button class="w-full text-left" onclick={() => (open = { folder: p.folder, page: 1, si: false })}>
            <div class="flex flex-wrap items-baseline gap-x-2 gap-y-1">
              <span class="font-medium text-indigo-700 dark:text-indigo-300">{p.key}</span>
              {#if p.year != null}<small>{p.year}</small>{/if}
            </div>
            <p class="mt-1 text-slate-800 dark:text-slate-200">{p.title}</p>
          </button>
          {#if p.tags.length}<div class="mt-1.5 flex flex-wrap gap-1">{#each p.tags as t, i (i)}<button
                type="button"
                class="badge cursor-pointer hover:ring-indigo-400 dark:hover:ring-indigo-400"
                title={tagTitle(t) ?? `Show the ${t} papers`}
                onclick={() => { applyFilter({ tag: t }); }}>{t}</button>{/each}</div>{/if}
        </li>
      {:else}
        <li><small>No paper matches the filters.</small></li>
      {/each}
    </ul>
  {/if}
  <div class="card overflow-hidden {readOnly ? 'hidden md:block' : ''}">
    <table>
      <thead>
        <tr>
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
          <tr class="cursor-pointer" onclick={() => (open = { folder: p.folder, page: 1, si: false })}>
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
                    applyFilter({ tag: t });
                  }}>{t}</button>{/each}</div></td>
          </tr>
        {:else}
          <tr><td colspan="6">No paper matches the filters.</td></tr>
        {/each}
      </tbody>
    </table>
  </div>
{/if}
