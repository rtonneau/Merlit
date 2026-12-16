<script lang="ts">
  // The Listed references (references.bib): the works the user cites that have no paper in the base.
  // Add by DOI, by a title search or by hand, edit, filter, remove. Every change carries the version of
  // the list this view read: when the file changed since, the server refuses, this view shows the new
  // list and keeps what was typed.
  import { errorText } from '../shared/errors.js';
  import type {
    ReferenceCandidate,
    ReferenceCandidates,
    ReferenceDuplicate,
    ReferenceList,
    ReferenceLookup,
    ReferenceMatch,
    ReferenceSaved,
    ReferenceStale,
    ReferenceView,
  } from '../generated/api.js';
  import type { Check, ViewControls, Views } from '../screen/index.js';
  import { TYPES, doiHref, fieldsOf, formFields, matches, safeHref, summary, typeOf, valuesOf, type Values } from './references.js';

  // views: the registry of the agent's screen commands (src/screen; desktop only).
  // onopen: shows a paper of the base in the Library.
  interface Props {
    onopen?: (folder: string) => void;
    views?: Views | null;
  }
  let { onopen = () => {}, views = null }: Props = $props();

  /** A refused request: its status and what the server answered. */
  class Refusal extends Error {
    status: number;
    body: unknown;
    constructor(message: string, status: number, body: unknown) {
      super(message);
      this.status = status;
      this.body = body;
    }
  }

  async function api<T>(method: string, url: string, body?: object): Promise<T> {
    const r = await fetch(url, { method, headers: body ? { 'content-type': 'application/json' } : undefined, body: body ? JSON.stringify(body) : undefined });
    let data: unknown = null;
    try {
      data = await r.json();
    } catch {
      // not JSON: the HTTP status says what went wrong
    }
    if (!r.ok) throw new Refusal((data as { error?: string } | null)?.error || 'HTTP ' + String(r.status), r.status, data);
    return data as T;
  }

  /** The form: a new reference (`key` empty: the server gives one) or the edit of a listed one. */
  interface Draft {
    editing: string | null;
    key: string;
    kind: string;
    values: Values;
    /** What it was when it opened, to tell what the user changed. */
    start: string;
    /** Why it may not be what the user wants: same title and year as a listed work. */
    warning: string;
    /** The server refused it as a likely duplicate: the next save keeps both. */
    anyway: boolean;
  }

  let list = $state<ReferenceList | null>(null);
  let loading = $state(true);
  let failure = $state('');
  let busy = $state(false);
  let error = $state('');
  let notice = $state('');
  let shown = $state<ReferenceMatch | null>(null); // the work of the base a refused add is
  let filter = $state('');
  let by = $state<'doi' | 'title' | null>(null);
  let doi = $state('');
  let query = $state('');
  let candidates = $state<ReferenceCandidate[] | null>(null);
  let draft = $state<Draft | null>(null);
  let removing = $state<string | null>(null);

  const snapshot = (d: Pick<Draft, 'key' | 'kind' | 'values'>) => JSON.stringify([d.key, d.kind, fieldsOf(d.kind, d.values)]);

  function open(from: { editing: string | null; key: string; kind: string; values: Values }, warning = '') {
    draft = { ...from, start: snapshot(from), warning, anyway: false };
    by = null;
    candidates = null;
    removing = null;
  }

  const startHand = () => {
    clear();
    open({ editing: null, key: '', kind: TYPES[0].kind, values: {} });
  };

  function startEdit(r: ReferenceView) {
    clear();
    open({ editing: r.key, key: r.key, kind: r.kind, values: valuesOf(r.fields) });
  }

  function clear() {
    error = '';
    notice = '';
    shown = null;
  }

  async function load() {
    try {
      list = await api<ReferenceList>('GET', '/api/references');
      failure = '';
    } catch (e) {
      failure = errorText(e);
    } finally {
      loading = false;
    }
  }

  let firstLoad: Promise<void> | undefined;
  $effect(() => {
    firstLoad = load();
  });

  /** What a failed request leaves on screen. */
  function failed(e: unknown): void {
    if (e instanceof Refusal && e.status === 409) {
      // The file changed: the new content shows, what was typed stays.
      list = (e.body as ReferenceStale).current;
      error = e.message + ' The list shows the new content; what you typed is kept: check it, then save again.';
      if (removing !== null && !list.references.some((r) => r.key === removing)) removing = null;
      return;
    }
    if (e instanceof Refusal && e.status === 422 && (e.body as ReferenceDuplicate | null)?.duplicate) {
      const d = (e.body as ReferenceDuplicate).duplicate;
      error = e.message;
      if (d.same_doi) shown = d;
      else if (draft) draft.anyway = true;
      return;
    }
    error = errorText(e);
  }

  async function lookup(doiText: string) {
    busy = true;
    clear();
    try {
      const found = await api<ReferenceLookup>('GET', '/api/references/lookup?doi=' + encodeURIComponent(doiText.trim()));
      const d = found.duplicate;
      if (d?.same_doi) {
        shown = d;
        error = d.paper ? `Nothing to add: it is already the paper ${d.paper}.` : `Nothing to add: it is already listed as ${d.key}.`;
        return;
      }
      const r = found.reference;
      open(
        { editing: null, key: r.key, kind: r.kind, values: valuesOf(r.fields) },
        d ? `It has the title and year of ${d.paper ? 'the paper ' + d.paper : 'the listed reference ' + d.key}. Save it only if it is another work.` : '',
      );
      doi = '';
      query = '';
    } catch (e) {
      error = errorText(e) + ' Nothing was saved; you can still type the reference by hand.';
    } finally {
      busy = false;
    }
  }

  async function search() {
    busy = true;
    clear();
    candidates = null;
    try {
      candidates = (await api<ReferenceCandidates>('GET', '/api/references/search?q=' + encodeURIComponent(query.trim()))).candidates;
    } catch (e) {
      error = errorText(e) + ' Nothing was saved; you can still type the reference by hand.';
    } finally {
      busy = false;
    }
  }

  async function save() {
    const d = draft;
    if (!d || !list) return;
    busy = true;
    clear();
    const body = { version: list.version, kind: d.kind, fields: fieldsOf(d.kind, d.values), key: d.key.trim() || undefined, accept_likely: d.anyway || undefined };
    try {
      const saved = await api<ReferenceSaved>(d.editing ? 'PUT' : 'POST', d.editing ? url(d.editing) : '/api/references', body);
      list = saved.list;
      notice = (d.editing ? 'Saved ' : 'Added ') + saved.key + '.';
      draft = null;
    } catch (e) {
      failed(e);
    } finally {
      busy = false;
    }
  }

  const url = (key: string) => '/api/references/' + encodeURIComponent(key);

  async function remove(key: string) {
    if (!list) return;
    busy = true;
    clear();
    try {
      const saved = await api<ReferenceSaved>('DELETE', url(key) + '?version=' + encodeURIComponent(list.version));
      list = saved.list;
      notice = `Removed ${key}. Documents that cite it keep their own copy.`;
      removing = null;
      if (draft?.editing === key) draft = null;
    } catch (e) {
      failed(e);
    } finally {
      busy = false;
    }
  }

  const dirty = (d: Draft | null) => d !== null && snapshot(d) !== d.start;

  const controls: ViewControls & { state(): Record<string, never> } = {
    ready: () => firstLoad as Promise<void>,
    state: () => ({}),
    unsaved: () =>
      busy || doi.trim() || query.trim() || dirty(draft) ? 'the References view has unsaved input' : null,
    // Loads the list again; the form and what is typed stay.
    async refresh(check: Check) {
      const now = await api<ReferenceList>('GET', '/api/references');
      check();
      if (draft?.editing && dirty(draft) && !now.references.some((r) => r.key === draft?.editing)) {
        throw Object.assign(new Error('it would discard unsaved input: the reference being edited is no longer in the list'), { refused: true });
      }
      list = now;
      if (draft?.editing && !dirty(draft) && !now.references.some((r) => r.key === draft?.editing)) draft = null;
      failure = '';
      loading = false;
    },
  };
  $effect(() => views?.register('references', controls));

  let shownRefs = $derived((list?.references ?? []).filter((r) => matches(r, filter)));
  // a type the form does not offer (mastersthesis, a type of the user's file) stays selectable
  let kinds = $derived(draft?.editing ? [list?.references.find((r) => r.key === draft?.editing)?.kind ?? draft.kind].filter((k) => !TYPES.some((t) => t.kind === k)) : []);
  // Opening another form would drop what is typed in this one.
  let held = $derived(busy || dirty(draft));
</script>

{#snippet link(href: string | null, text: string)}
  {#if href}<a {href} target="_blank" rel="noopener noreferrer" class="underline">{text}</a>{:else}{text}{/if}
{/snippet}

{#if failure}
  <p class="err">Cannot load the references: {failure}</p>
{:else if loading || !list}
  <p>Loading...</p>
{:else}
  <p class="mb-4 max-w-4xl text-slate-600 dark:text-slate-300">
    The works you cite that have no paper in the base, kept in <code>references.bib</code>. They never appear in the Library or in
    <code>library.bib</code>. Documents that cite one keep their own copy when it is removed.
  </p>

  {#if error}<p class="err mb-3 whitespace-pre-wrap">{error}</p>{/if}
  {#if shown}
    <p class="mb-3">
      {#if shown.paper}
        <button class="btn" onclick={() => { onopen(shown?.paper as string); }}>Show the paper {shown.paper}</button>
      {:else}
        The listed reference <span class="badge">{shown.key}</span> is the same work.
      {/if}
    </p>
  {/if}
  {#if notice}<p class="ok mb-3">{notice}</p>{/if}

  <div class="card mb-4 flex flex-wrap items-center gap-3 p-4">
    <input type="search" class="w-64" bind:value={filter} placeholder="filter: author, title, key..." aria-label="Filter the references" />
    <span class="grow"></span>
    <button class="btn" disabled={held} onclick={() => { clear(); draft = null; by = 'doi'; }}>Add by DOI</button>
    <button class="btn" disabled={held} onclick={() => { clear(); draft = null; by = 'title'; }}>Find by title</button>
    <button class="btn" disabled={held} onclick={startHand}>Type by hand</button>
  </div>

  {#if by === 'doi'}
    <form class="card mb-4 flex flex-wrap items-center gap-3 p-4" onsubmit={(e) => { e.preventDefault(); void lookup(doi); }}>
      <span class="font-medium">DOI</span>
      <input type="text" class="w-96 font-mono" bind:value={doi} placeholder="10.1000/xyz or https://doi.org/..." aria-label="DOI to look up" />
      <button class="btn btn-primary" type="submit" disabled={busy || !doi.trim()}>Look up</button>
      <button class="btn" type="button" onclick={() => { by = null; doi = ''; }}>Cancel</button>
    </form>
  {:else if by === 'title'}
    <form class="card mb-4 p-4" onsubmit={(e) => { e.preventDefault(); void search(); }}>
      <div class="flex flex-wrap items-center gap-3">
        <span class="font-medium">Title or author</span>
        <input type="text" class="min-w-96 flex-1" bind:value={query} placeholder="words of the title, an author" aria-label="Search Crossref" />
        <button class="btn btn-primary" type="submit" disabled={busy || !query.trim()}>Search Crossref</button>
        <button class="btn" type="button" onclick={() => { by = null; query = ''; candidates = null; }}>Cancel</button>
      </div>
      {#if candidates}
        <ul class="mt-3 divide-y divide-slate-200 dark:divide-slate-700">
          {#each candidates as c (c.doi)}
            <li class="flex items-start gap-3 py-2">
              <div class="min-w-0 flex-1">
                <div class="font-medium">{c.title ?? '(no title)'}</div>
                <small>{[c.first_author, c.year, c.container].filter(Boolean).join(' · ')} · <code>{c.doi}</code></small>
              </div>
              <button class="btn shrink-0" type="button" disabled={busy} onclick={() => { void lookup(c.doi); }}>Use</button>
            </li>
          {:else}
            <li class="py-2">Crossref found nothing for this search.</li>
          {/each}
        </ul>
      {/if}
    </form>
  {/if}

  {#if draft}
    <form class="card mb-4 p-4" onsubmit={(e) => { e.preventDefault(); void save(); }}>
      <p class="mb-3 font-medium text-slate-800 dark:text-slate-100">{draft.editing ? `Edit ${draft.editing}` : 'New reference'}</p>
      {#if draft.warning}<p class="mb-3 rounded-md bg-amber-50 px-3 py-2 text-amber-800 dark:bg-amber-950/40 dark:text-amber-300">{draft.warning}</p>{/if}
      <div class="grid max-w-4xl grid-cols-[10rem_1fr] items-center gap-x-3 gap-y-2">
        <label for="ref-kind">Type</label>
        <select id="ref-kind" bind:value={draft.kind} class="w-64">
          {#each TYPES as t (t.kind)}<option value={t.kind}>{t.name}</option>{/each}
          {#each kinds as k (k)}<option value={k}>{k}</option>{/each}
        </select>
        {#if !draft.editing}
          <label for="ref-key">Key</label>
          <input id="ref-key" type="text" class="w-64 font-mono" bind:value={draft.key} placeholder="empty: first author and year" />
        {/if}
        {#each formFields(draft.kind, Object.keys(draft.values)) as name (name)}
          {@const needed = typeOf(draft.kind)?.required.includes(name)}
          <label for="ref-{name}">{name}{needed ? ' *' : ''}</label>
          <input id="ref-{name}" type="text" class="w-full" bind:value={draft.values[name]} />
        {/each}
      </div>
      <div class="mt-3 flex gap-2">
        <button class="btn btn-primary" type="submit" disabled={busy}>{draft.anyway ? 'Add anyway' : draft.editing ? 'Save' : 'Add'}</button>
        <button class="btn" type="button" disabled={busy} onclick={() => { draft = null; }}>Cancel</button>
      </div>
    </form>
  {/if}

  <div class="card overflow-hidden">
    <table>
      <thead>
        <tr>
          <th class="w-48">Key</th>
          <th>Reference</th>
          <th class="w-40"></th>
        </tr>
      </thead>
      <tbody>
        {#each shownRefs as r (r.key)}
          {@const s = summary(r)}
          {@const u = r.fields.find((f) => f.name === 'url')?.value ?? ''}
          {@const d = r.fields.find((f) => f.name === 'doi')?.value ?? ''}
          <tr>
            <td><span class="badge font-mono">{r.key}</span></td>
            <td>
              <div>{s.authors} {s.year ? `(${s.year})` : ''} <span class="font-medium">{s.title}</span></div>
              <small>
                <span class="badge">{typeOf(r.kind)?.name ?? r.kind}</span>
                {#if d}{@render link(doiHref(d), d)}{/if}
                {#if u}{@render link(safeHref(u), u)}{/if}
              </small>
              {#if r.missing.length}<div class="mt-1"><span class="badge warning">missing: {r.missing.join(', ')}</span></div>{/if}
              {#if r.paper}
                <div class="mt-1 rounded-md bg-sky-50 px-3 py-2 text-sky-800 dark:bg-sky-950/40 dark:text-sky-300">
                  The paper {r.paper} now has this DOI: citations use the paper's details from the next Update. This entry can go.
                  <button class="btn ml-2" disabled={busy} onclick={() => { onopen(r.paper as string); }}>Show the paper</button>
                  <button class="btn ml-1" disabled={busy} onclick={() => { removing = r.key; }}>Remove</button>
                </div>
              {/if}
            </td>
            <td>
              <div class="flex justify-end gap-2">
                <button class="btn" disabled={held} onclick={() => { startEdit(r); }}>Edit</button>
                <button class="btn" disabled={busy} onclick={() => { clear(); removing = r.key; }}>Remove</button>
              </div>
            </td>
          </tr>
          {#if removing === r.key}
            <tr>
              <td colspan="3" class="bg-amber-50 dark:bg-amber-950/30">
                <p class="font-medium text-slate-900 dark:text-slate-100">Remove <span class="badge">{r.key}</span> from the references?</p>
                <p class="mt-1 text-slate-600 dark:text-slate-300">Documents that cite it keep their own copy of it.</p>
                <div class="my-2 flex gap-2">
                  <button class="btn btn-primary" disabled={busy} onclick={() => { void remove(r.key); }}>Remove the reference</button>
                  <button class="btn" onclick={() => (removing = null)}>Cancel</button>
                </div>
              </td>
            </tr>
          {/if}
        {:else}
          <tr><td colspan="3">{list.references.length ? 'No reference matches the filter.' : 'No Listed reference yet.'}</td></tr>
        {/each}
      </tbody>
    </table>
  </div>
{/if}
