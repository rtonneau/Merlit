<script lang="ts">
  // The authors of the base (/api/authors: cards plus authors.toml): sortable list; a click on an author
  // opens the Library filtered by that author. Edit opens a side panel to change the details, rename,
  // merge or delete an entry and to fetch proposals from OpenAlex/Crossref; Fetch all reviews proposals
  // for every author. Nothing is committed.
  // Read-only (Mobile Dashboard): the list only, with the ORCID and affiliation columns (a card
  // per author below md); no Edit, panel, Fetch or Accept.
  import { loadAuthorInfo } from '../authorInfo.svelte.js';
  import { readOnly } from '../mode.js';
  import { errorText } from '../shared/errors.js';
  import type { LibraryFilter } from '../shared/types.js';
  import type { Check, ViewControls, Views } from '../screen/index.js';

  // views: the registry of the agent's screen commands (src/screen; desktop only).
  interface Props {
    onfilter?: (filter: LibraryFilter) => void;
    onopen?: (folder: string) => void;
    views?: Views | null;
  }
  let { onfilter = () => {}, onopen = () => {}, views = null }: Props = $props();

  /** An author of `GET /api/authors` (src/authors.rs). */
  interface Author {
    name: string;
    full_name?: string | null;
    orcid?: string | null;
    orcid_source?: string | null;
    affiliation?: string | null;
    affiliation_source?: string | null;
    email?: string | null;
    used: boolean;
    count: number;
    papers: { key: string; folder: string }[];
  }

  type Field = 'name' | 'full_name' | 'orcid' | 'affiliation' | 'email';
  type Form = Record<Field, string>;
  type SortCol = 'name' | 'full_name' | 'orcid' | 'affiliation' | 'count';

  /** A proposal of a Fetch (tools/base/authors.py fetch). */
  interface Proposal {
    name: string;
    field: string;
    proposed: string;
    source: string;
    current?: string | null;
    paper?: string | null;
  }

  /** A paper of a conflict: its key (an object with a key is read too). */
  type PaperRef = string | { key?: string | null } | null;

  /** One name with different ORCIDs on different papers. */
  interface Conflict {
    name: string;
    orcids?: { orcid: string; source?: string | null; papers?: PaperRef[] | null }[] | null;
  }

  /** The review of a Fetch: scope null (all) or a name, and a tick per proposal. */
  interface Review {
    scope: string | null;
    proposals: Proposal[];
    conflicts: Conflict[];
    errors: { doi: string; message: string }[];
    checked: boolean[];
  }

  /** One field of a merge: both values and what the merge keeps. */
  interface MergeField {
    field: string;
    from?: string | null;
    into?: string | null;
    result?: string | null;
  }

  /** The 409 `merge` object of a rename onto an existing name. */
  interface MergePreview {
    from: string;
    into: string;
    can_merge: boolean;
    conflicts?: MergeField[] | null;
    fields?: MergeField[] | null;
    cards?: { key: string; folder: string }[] | null;
  }

  /** What a write answers: the new list, the entry it left (if any) and the cards it rewrote. */
  interface Write {
    authors: Author[];
    author?: Author | null;
    changed: string[];
  }

  /** The JSON of an answer, as far as the view reads it before telling which answer it is. */
  interface Body {
    error?: string;
    merge?: MergePreview | null;
    problems?: Partial<Record<string, string>> | null;
  }

  let authors = $state<Author[]>([]); // [AuthorInfo]: { name, full_name, orcid, affiliation, email, used, count, papers, ... }
  let loading = $state(true);
  let failure = $state('');
  let q = $state('');
  let sortBy = $state<SortCol>('name'); // 'name' | 'full_name' | 'orcid' | 'affiliation' | 'count'
  let sortDir = $state(1);

  let busy = $state(false);
  let notice = $state('');
  let error = $state(''); // a failure outside the panel (Fetch all, Accept of a Fetch all)

  // The panel
  let editing = $state<string | null>(null); // the name of the entry being edited, or null (panel closed)
  let form = $state<Form>({ name: '', full_name: '', orcid: '', affiliation: '', email: '' });
  let problems = $state<Partial<Record<string, string>>>({});
  let panelErr = $state('');
  let mergePreview = $state<MergePreview | null>(null); // the 409 `merge` object awaiting confirmation
  let deleting = $state(false);

  // The review of a Fetch: { scope: null (all) | name, proposals, conflicts, errors, checked: [bool] }
  let review = $state<Review | null>(null);
  let fetching = $state<string | null>(null); // null | 'all' | name
  let reviewErr = $state('');

  const FIELDS: Field[] = ['name', 'full_name', 'orcid', 'affiliation', 'email'];

  async function api(url: string, opts?: RequestInit) {
    const r = await fetch(url, opts);
    let data: unknown = null;
    try {
      data = await r.json();
    } catch {
      // not JSON: the HTTP status says what went wrong
    }
    return { status: r.status, ok: r.ok, data: data as Body | null };
  }

  const send = (method: string, url: string, body?: object) =>
    api(url, { method, headers: { 'content-type': 'application/json' }, body: body === undefined ? undefined : JSON.stringify(body) });

  const url = (name: string) => '/api/authors/' + encodeURIComponent(name);

  async function fetchAuthors() {
    const r = await api('/api/authors');
    if (!r.ok) throw new Error((r.data && r.data.error) || 'HTTP ' + String(r.status));
    return (r.data as { authors: Author[] }).authors;
  }

  let firstLoad: Promise<unknown> | undefined;
  $effect(() => {
    firstLoad = fetchAuthors()
      .then((list) => (authors = list))
      .catch((e: unknown) => (failure = errorText(e)))
      .finally(() => (loading = false));
  });

  function sortOn(col: SortCol) {
    if (sortBy === col) sortDir = -sortDir;
    else {
      sortBy = col;
      sortDir = col === 'count' ? -1 : 1;
    }
  }

  const byText = (a: string, b: string) => a.localeCompare(b, undefined, { sensitivity: 'base', numeric: true });
  let needle = $derived(q.trim().toLowerCase());
  let shown = $derived(
    authors.filter(
      (a) => !needle || [a.name, a.full_name, a.orcid, a.affiliation].some((v) => (v ?? '').toLowerCase().includes(needle))
    )
  );
  let sorted = $derived(
    [...shown].sort((a, b) => {
      const col = sortBy;
      let c;
      if (col === 'count') c = (a.count - b.count) * sortDir;
      else if (col === 'name') c = byText(a.name, b.name) * sortDir;
      else if (!a[col] || !b[col]) {
        // an unknown value sorts last, whatever the direction
        c = a[col] ? -1 : b[col] ? 1 : 0;
      } else c = byText(a[col], b[col]) * sortDir;
      return c || byText(a.name, b.name);
    })
  );
  const cols: [SortCol, string][] = [
    ['name', 'Author'],
    ['full_name', 'Full name'],
    ['orcid', 'ORCID'],
    ['affiliation', 'Affiliation'],
    ['count', 'Papers'],
  ];

  let current = $derived(authors.find((a) => a.name === editing) ?? null);
  // Is the review on screen? Fetch all's shows at the top of the view, one author's in that panel only.
  let reviewShown = $derived(!!review && (review.scope === null || review.scope === current?.name));
  const formOf = (a: Author): Form => ({ name: a.name, full_name: a.full_name ?? '', orcid: a.orcid ?? '', affiliation: a.affiliation ?? '', email: a.email ?? '' });
  // formOf gives a string for every field.
  let dirty = $derived(current ? FIELDS.some((f) => form[f].trim() !== formOf(current)[f]) : false);

  function edit(a: Author) {
    editing = a.name;
    form = formOf(a);
    problems = {};
    panelErr = '';
    mergePreview = null;
    deleting = false;
    if (review && review.scope !== a.name) review = null;
  }

  function closePanel() {
    editing = null;
    mergePreview = null;
    deleting = false;
    if (review && review.scope !== null) review = null;
  }

  // Take a write's result: the new list, the panel on the entry the write returned.
  function applyWrite(w: Write, message: string) {
    authors = w.authors;
    void loadAuthorInfo();
    notice = message;
    if (w.author && editing) {
      editing = w.author.name;
      form = formOf(w.author);
    } else if (!w.author) editing = null;
  }

  async function save(merge = false) {
    const a = current;
    if (!a) return;
    const body: Partial<Form> & { merge?: boolean } = {};
    for (const f of FIELDS) if (form[f].trim() !== formOf(a)[f]) body[f] = form[f].trim();
    if (!Object.keys(body).length) return;
    if (merge) body.merge = true;
    busy = true;
    panelErr = '';
    problems = {};
    notice = '';
    try {
      const r = await send('PUT', url(a.name), body);
      if (r.ok) {
        const w = r.data as unknown as Write;
        const n = w.changed.length;
        mergePreview = null;
        applyWrite(w, `Saved ${body.name ?? a.name}.` + (n ? ` ${String(n)} card${n === 1 ? '' : 's'} rewritten.` : ''));
      } else if (r.status === 409 && r.data?.merge) {
        mergePreview = r.data.merge;
        // A 409 always carries its error.
        panelErr = r.data.merge.can_merge ? '' : (r.data.error as string);
      } else if (r.status === 400 && r.data?.problems) {
        problems = r.data.problems;
        // A 400 always carries its error.
        panelErr = r.data.error as string;
      } else panelErr = (r.data && r.data.error) || 'HTTP ' + String(r.status);
    } catch (e) {
      panelErr = errorText(e);
    } finally {
      busy = false;
    }
  }

  async function remove() {
    const a = current;
    if (!a) return;
    busy = true;
    panelErr = '';
    try {
      const r = await send('DELETE', url(a.name));
      if (r.ok) {
        deleting = false;
        applyWrite(r.data as unknown as Write, `Removed ${a.name} from authors.toml.`);
      } else panelErr = (r.data && r.data.error) || 'HTTP ' + String(r.status);
    } catch (e) {
      panelErr = errorText(e);
    } finally {
      busy = false;
    }
  }

  // Fetch proposals for one author (name) or for all (null): OpenAlex and Crossref, a few seconds.
  async function fetchProposals(name: string | null) {
    fetching = name ?? 'all';
    review = null;
    reviewErr = '';
    error = '';
    notice = '';
    // The panel that asked may have closed, or gone to another author, by the time of the answer:
    // nothing would show it, so it is dropped.
    const panelGone = () => name !== null && editing !== name;
    try {
      const r = await send('POST', '/api/authors/fetch', name ? { author: name } : undefined);
      if (panelGone()) return;
      if (!r.ok) throw new Error((r.data && r.data.error) || 'HTTP ' + String(r.status));
      const d = r.data as unknown as { proposals: Proposal[]; conflicts?: Conflict[] | null; errors?: Review['errors'] | null };
      review = {
        scope: name ?? null,
        proposals: d.proposals,
        conflicts: d.conflicts ?? [],
        errors: d.errors ?? [],
        checked: d.proposals.map(() => true),
      };
    } catch (e) {
      if (panelGone()) return;
      if (name) reviewErr = errorText(e);
      else error = errorText(e);
    } finally {
      fetching = null;
    }
  }

  async function accept() {
    // Accept shows inside the review.
    const rv = review as Review;
    const rows = rv.proposals
      .filter((_, i) => rv.checked[i])
      .map((p) => ({ name: p.name, field: p.field, proposed: p.proposed, source: p.source }));
    if (!rows.length) return;
    busy = true;
    reviewErr = '';
    try {
      const r = await send('POST', '/api/authors/accept', { proposals: rows });
      if (!r.ok) {
        const pr = r.data?.problems ? Object.entries(r.data.problems).map(([k, v]) => `${k}: ${String(v)}`).join('\n') : '';
        throw new Error(((r.data && r.data.error) || 'HTTP ' + String(r.status)) + (pr ? '\n' + pr : ''));
      }
      review = null;
      authors = (r.data as unknown as { authors: Author[] }).authors;
      void loadAuthorInfo();
      notice = `Accepted ${String(rows.length)} proposal${rows.length === 1 ? '' : 's'}.`;
      if (editing) {
        const cur = authors.find((a) => a.name === editing);
        if (cur) form = formOf(cur);
      }
    } catch (e) {
      reviewErr = errorText(e);
    } finally {
      busy = false;
    }
  }

  const controls: ViewControls & { state(): Record<string, never> } = {
    ready: () => firstLoad as Promise<void>,
    state: () => ({}),
    unsaved() {
      if (current && dirty) return `the author panel of ${current.name} has unsaved changes`;
      // A fetch and its proposals count only while there is a place on screen for them.
      const running = fetching === 'all' || (!!current && fetching === current.name);
      // reviewShown holds only while there is a review.
      if (running || (reviewShown && (review as Review).proposals.length)) {
        return 'an author fetch is running, or its proposals wait for Accept or Cancel';
      }
      return null;
    },
    // Loads the list again; the panel keeps what was typed in it.
    async refresh(check: Check) {
      const list = await fetchAuthors();
      check();
      const before = current;
      const after = editing ? list.find((a) => a.name === editing) : null;
      if (before && !after) {
        // What would go with the panel.
        const held = dirty
          ? 'unsaved changes'
          : fetching === before.name
            ? 'a running author fetch'
            : review?.scope === before.name && review.proposals.length
              ? 'fetched proposals waiting for Accept or Cancel'
              : '';
        if (held) {
          const why = `the author panel of ${before.name} has ${held}, and the author is no longer in the list`;
          throw Object.assign(new Error('it would discard unsaved input: ' + why), { refused: true });
        }
      }
      if (before && after) {
        // A field not typed in follows the new data, so that Save does not put the old value back.
        const was = formOf(before);
        const is = formOf(after);
        // Spaces alone are not an edit (Save trims): such a field follows a value that changed.
        const follows = (f: Field) => form[f] === was[f] || (form[f].trim() === was[f] && is[f] !== was[f]);
        form = Object.fromEntries(FIELDS.map((f) => [f, follows(f) ? is[f] : form[f]])) as Form;
      } else if (editing && !after) closePanel();
      authors = list;
      failure = '';
      void loadAuthorInfo();
    },
  };
  $effect(() => views?.register('authors', controls));

  // eslint-disable-next-line @typescript-eslint/no-base-to-string -- authors.py sends keys (strings); the fallback is kept as it was
  const papersText = (ps: PaperRef[] | null | undefined) => (ps ?? []).map((p) => (p as { key?: string | null } | null)?.key ?? p).join(', ');
  let nChecked = $derived(review ? review.checked.filter(Boolean).length : 0);
  const labels: Partial<Record<string, string>> = { name: 'Name', full_name: 'Full name', orcid: 'ORCID', affiliation: 'Affiliation', email: 'E-mail' };

  function onkey(e: KeyboardEvent) {
    if (e.key === 'Escape' && editing) closePanel();
  }
</script>

<svelte:window onkeydown={onkey} />

{#snippet reviewBlock()}
  {#if review}
    <div class="mt-3 grid gap-2">
      {#if review.conflicts.length}
        <div class="warn">
          <p class="font-medium">Conflicts (no proposal made for these)</p>
          <ul>
            {#each review.conflicts as c, i (i)}
              <li>
                <code>{c.name}</code>:
                {#if c.orcids}{c.orcids.map((o) => `${o.orcid} (${o.source ?? ''}${o.papers ? ': ' + papersText(o.papers) : ''})`).join(' / ')}{:else}{JSON.stringify(c)}{/if}
              </li>
            {/each}
          </ul>
        </div>
      {/if}
      {#if review.errors.length}
        <div class="err">
          <p class="font-medium">Errors</p>
          <ul>{#each review.errors as e, i (i)}<li><code>{e.doi}</code> {e.message}</li>{/each}</ul>
        </div>
      {/if}
      {#if review.proposals.length}
        <div class="max-h-[50vh] overflow-auto rounded-lg border border-slate-200 dark:border-slate-700">
          <table>
            <thead>
              <tr>
                <th class="w-8"></th><th>Name</th><th>Field</th><th>Current</th><th>Proposed</th><th>Source</th><th>Paper</th>
              </tr>
            </thead>
            <tbody>
              {#each review.proposals as p, i (i)}
                <tr>
                  <td><input type="checkbox" bind:checked={review.checked[i]} aria-label="Accept {p.field} of {p.name}" /></td>
                  <td class="whitespace-nowrap">{p.name}</td>
                  <td>{labels[p.field] ?? p.field}</td>
                  <td class="text-slate-500">{p.current ?? ''}</td>
                  <td class="font-medium">{p.proposed}</td>
                  <td>{p.source}</td>
                  <td class="text-xs">{p.paper ?? ''}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {:else}
        <p class="text-slate-600 dark:text-slate-300">No proposal.</p>
      {/if}
      {#if reviewErr}<p class="err whitespace-pre-wrap">{reviewErr}</p>{/if}
      <div class="flex gap-2">
        <button class="btn btn-primary" disabled={busy || !nChecked} onclick={accept}>Accept {nChecked} checked</button>
        <button class="btn" disabled={busy} onclick={() => (review = null)}>Cancel</button>
      </div>
    </div>
  {/if}
{/snippet}

{#if loading}
  <p>Loading...</p>
{:else if failure}
  <p class="err">Cannot load the authors: {failure}</p>
{:else}
  <div class="card mb-4 flex flex-wrap items-center gap-3 p-3">
    <input type="search" class="{readOnly ? 'min-w-full sm:min-w-[20rem]' : 'min-w-[20rem]'} flex-1" placeholder="Filter by name, full name, ORCID or affiliation" aria-label="Filter authors" bind:value={q} />
    <small>{shown.length} of {authors.length} authors</small>
    {#if !readOnly}
    <button class="btn" disabled={busy || fetching !== null} onclick={() => { void fetchProposals(null); }}>
      {fetching === 'all' ? 'Fetching...' : 'Fetch all'}
    </button>
    {/if}
  </div>

  {#if error}<p class="err mb-3 whitespace-pre-wrap">{error}</p>{/if}
  {#if notice}<p class="ok mb-3">{notice}</p>{/if}
  {#if fetching === 'all'}
    <p class="warn mb-3">Fetching proposals from OpenAlex and Crossref for every author; this takes a few seconds...</p>
  {/if}
  {#if review && review.scope === null}
    <div class="card mb-4 p-4">
      <p class="font-medium text-slate-900 dark:text-slate-100">Proposals for all authors: uncheck what you do not want, then Accept. Nothing is written until then.</p>
      {@render reviewBlock()}
    </div>
  {/if}

  {#if readOnly}
    <!-- Phone width: one card per author (the table from md up). -->
    <div class="mb-2 flex flex-wrap items-center gap-2 md:hidden">
      <small>Sort</small>
      <select
        value="{sortBy}:{sortDir}"
        onchange={(e) => {
          const [col, dir] = e.currentTarget.value.split(':');
          sortBy = col as SortCol;
          sortDir = Number(dir) || 1;
        }}>
        {#each cols as [col, label], i (i)}
          <option value="{col}:1">{label} ▲</option>
          <option value="{col}:-1">{label} ▼</option>
        {/each}
      </select>
    </div>
    <ul class="m-0 flex list-none flex-col gap-2 p-0 md:hidden">
      {#each sorted as a (a.name)}
        <li class="card flex flex-col gap-1 p-3 {a.used ? '' : 'text-slate-400 dark:text-slate-500'}">
          <div class="flex flex-wrap items-baseline gap-x-2 gap-y-1">
            <button
              type="button"
              class="cursor-pointer font-medium hover:underline {a.used ? 'text-indigo-700 dark:text-indigo-300' : 'text-slate-500 dark:text-slate-400'}"
              title="Show the papers of {a.name} in the Library"
              onclick={() => { onfilter({ author: a.name }); }}>{a.name}</button>
            {#if !a.used}<span class="badge" title="In authors.toml, but no card has this author">unused</span>{/if}
            <small class="ml-auto tabular-nums">{a.count} paper{a.count === 1 ? '' : 's'}</small>
          </div>
          {#if a.full_name}<p class="text-sm text-slate-800 dark:text-slate-200">{a.full_name}</p>{/if}
          {#if a.affiliation}<p class="text-sm text-slate-600 dark:text-slate-300" title={a.affiliation_source ? 'source: ' + a.affiliation_source : undefined}>{a.affiliation}</p>{/if}
          {#if a.orcid}
            <p class="text-sm">
              ORCID <a class="text-indigo-700 hover:underline dark:text-indigo-300" href="https://orcid.org/{a.orcid}" target="_blank" rel="noreferrer" title={a.orcid_source ? 'source: ' + a.orcid_source : undefined}>{a.orcid}</a>
            </p>
          {/if}
          {#if a.papers.length}
            <div class="flex flex-wrap gap-x-2 text-sm">
              {#each a.papers as p (p.folder)}
                <button type="button" class="cursor-pointer text-indigo-700 hover:underline dark:text-indigo-300" title="Open {p.folder}" onclick={() => { onopen(p.folder); }}>{p.key}</button>
              {/each}
            </div>
          {/if}
        </li>
      {:else}
        <li><small>No author matches.</small></li>
      {/each}
    </ul>
  {/if}

  <div class="{readOnly ? 'hidden md:grid' : 'grid'} items-start gap-4 {editing ? 'xl:grid-cols-[minmax(0,1fr)_28rem]' : ''}">
    <div class="card overflow-hidden">
      <table>
        <thead>
          <tr>
            {#each cols as [col, label], i (i)}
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
            {#if !readOnly}<th class="w-16"></th>{/if}
          </tr>
        </thead>
        <tbody>
          {#each sorted as a (a.name)}
            <tr class="{a.used ? '' : 'text-slate-400 dark:text-slate-500'} {editing === a.name ? 'bg-indigo-50 dark:bg-indigo-950/30' : ''}">
              <td class="whitespace-nowrap">
                <button
                  type="button"
                  class="cursor-pointer font-medium hover:underline {a.used ? 'text-indigo-700 dark:text-indigo-300' : 'text-slate-500 dark:text-slate-400'}"
                  title="Show the papers of {a.name} in the Library"
                  onclick={() => { onfilter({ author: a.name }); }}>{a.name}</button>
                {#if !a.used}<span class="badge ml-1" title="In authors.toml, but no card has this author">unused</span>{/if}
              </td>
              <td>{a.full_name ?? ''}</td>
              <td class="whitespace-nowrap">
                {#if a.orcid}
                  <a class="text-indigo-700 hover:underline dark:text-indigo-300" href="https://orcid.org/{a.orcid}" target="_blank" rel="noreferrer" title={a.orcid_source ? 'source: ' + a.orcid_source : undefined}>{a.orcid}</a>
                {/if}
              </td>
              <td title={a.affiliation_source ? 'source: ' + a.affiliation_source : undefined}>{a.affiliation ?? ''}</td>
              <td class="tabular-nums" title={a.papers.map((p) => p.key).join(', ')}>{a.count}</td>
              {#if !readOnly}<td><button class="btn" onclick={() => { edit(a); }} aria-label="Edit {a.name}">Edit</button></td>{/if}
            </tr>
          {:else}
            <tr><td colspan={readOnly ? 5 : 6}>No author matches.</td></tr>
          {/each}
        </tbody>
      </table>
    </div>

    {#if current && !readOnly}
      <aside class="card sticky top-20 max-h-[calc(100vh-6rem)] overflow-auto p-4" aria-label="Edit {current.name}">
        <div class="mb-3 flex items-center gap-2">
          <h2 class="m-0 flex-1 truncate">{current.name}</h2>
          {#if !current.used}<span class="badge">unused</span>{/if}
          <button class="btn" onclick={closePanel} aria-label="Close the panel" title="Close (Escape)">✕</button>
        </div>

        <form
          class="grid grid-cols-[6.5rem_1fr] items-start gap-x-3 gap-y-2 text-sm"
          onsubmit={(e) => {
            e.preventDefault();
            void save();
          }}>
          {#each FIELDS as f, i (i)}
            <label for="a-{f}" class="block pt-1">{labels[f]}</label>
            <div class="flex flex-col">
              <input id="a-{f}" type="text" class="w-full" bind:value={form[f]} placeholder={f === 'orcid' ? '0000-0000-0000-0000' : ''} />
              {#if f === 'orcid' && current.orcid_source}<small>source: {current.orcid_source}</small>{/if}
              {#if f === 'affiliation' && current.affiliation_source}<small>source: {current.affiliation_source}</small>{/if}
              {#if problems[f]}<small class="err">{problems[f]}</small>{/if}
            </div>
          {/each}

          {#if panelErr}<p class="err col-span-2 whitespace-pre-wrap">{panelErr}</p>{/if}

          {#if mergePreview}
            <div class="col-span-2 rounded-lg bg-amber-50 p-3 dark:bg-amber-950/30">
              <p class="font-medium text-slate-900 dark:text-slate-100">
                <code>{mergePreview.into}</code> exists already. Merge <code>{mergePreview.from}</code> into it?
              </p>
              {#if mergePreview.fields?.length}
                <table class="mt-2 text-xs">
                  <thead><tr><th>Field</th><th>From</th><th>Into</th><th>Result</th></tr></thead>
                  <tbody>
                    {#each mergePreview.fields as m, i (i)}
                      <tr><td>{labels[m.field] ?? m.field}</td><td>{m.from ?? ''}</td><td>{m.into ?? ''}</td><td class="font-medium">{m.result ?? ''}</td></tr>
                    {/each}
                  </tbody>
                </table>
              {/if}
              {#if mergePreview.cards?.length}
                <p class="mt-2 text-slate-600 dark:text-slate-300">These cards change (only their <code>authors:</code> line):</p>
                <ul class="mt-1 max-h-40 overflow-auto">
                  {#each mergePreview.cards as c (c.folder)}<li><code>{c.key}</code></li>{/each}
                </ul>
              {/if}
              {#each mergePreview.conflicts ?? [] as c, i (i)}
                <p class="err mt-2">Different {labels[c.field] ?? c.field}: {c.from} / {c.into}. They cannot be merged.</p>
              {/each}
              <div class="mt-2 flex gap-2">
                <button type="button" class="btn btn-primary" disabled={busy || !mergePreview.can_merge} onclick={() => { void save(true); }}>Merge</button>
                <button type="button" class="btn" onclick={() => (mergePreview = null)}>Cancel</button>
              </div>
            </div>
          {/if}

          <div class="col-span-2 flex flex-wrap gap-2">
            <button class="btn btn-primary" disabled={busy || !dirty}>{busy ? 'Saving...' : 'Save'}</button>
            <button type="button" class="btn" disabled={busy || fetching !== null} onclick={() => { void fetchProposals(current.name); }}>
              {fetching === current.name ? 'Fetching...' : 'Fetch'}
            </button>
            {#if !current.used}
              <button type="button" class="btn ml-auto" disabled={busy} onclick={() => (deleting = true)}>Delete</button>
            {/if}
          </div>
        </form>

        {#if deleting}
          <div class="mt-3 rounded-lg bg-amber-50 p-3 dark:bg-amber-950/30">
            <p class="font-medium text-slate-900 dark:text-slate-100">Remove <code>{current.name}</code> from <code>authors.toml</code>? No card uses it.</p>
            <div class="mt-2 flex gap-2">
              <button class="btn btn-primary" disabled={busy} onclick={remove}>Delete</button>
              <button class="btn" onclick={() => (deleting = false)}>Cancel</button>
            </div>
          </div>
        {/if}

        {#if fetching === current.name}
          <p class="warn mt-3">Fetching from OpenAlex and Crossref; this takes a few seconds...</p>
        {/if}
        {#if reviewErr && !review}<p class="err mt-3 whitespace-pre-wrap">{reviewErr}</p>{/if}
        {#if review && review.scope === current.name}
          <h3>Proposals</h3>
          {@render reviewBlock()}
        {/if}

        <h3>Papers ({current.count})</h3>
        {#if current.papers.length}
          <ul class="max-h-56 overflow-auto">
            {#each current.papers as p (p.folder)}
              <li>
                <button type="button" class="cursor-pointer text-indigo-700 hover:underline dark:text-indigo-300" title="Open {p.folder}" onclick={() => { onopen(p.folder); }}>{p.key}</button>
              </li>
            {/each}
          </ul>
        {:else}
          <p class="text-slate-500">No paper.</p>
        {/if}
      </aside>
    {/if}
  </div>
{/if}
