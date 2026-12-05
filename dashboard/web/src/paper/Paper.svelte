<script lang="ts">
  // One paper: card, text or bibliography next to the PDF; the text and the PDF scroll on their own or synced.
  import { untrack } from 'svelte';
  import PdfPage from '../shared/PdfPage.svelte';
  import TextScroll from './TextScroll.svelte';
  import { tagTitle } from '../tagInfo.svelte.js';
  import { toggleTag as toggled, makePrimary } from '../primaryTag.js';
  import { authorTitle, loadAuthorInfo } from '../authorInfo.svelte.js';
  import { Marked } from 'marked';
  import { readOnly } from '../mode.js';
  import { errorText } from '../shared/errors.js';
  import type { LibraryFilter } from '../shared/types.js';
  import type { Check, PaperControls, Views } from '../screen/index.js';

  // card.md rendered as Markdown; raw HTML in it is shown as text, never injected.
  const esc = (t: string) => t.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
  const md = new Marked({ gfm: true, renderer: { html: (tok) => esc(tok.text) } });
  // marked parses synchronously unless asked for `async`.
  const parse = (src: string) => md.parse(src) as string;

  // views: the registry of the agent's screen commands (src/screen; desktop only).
  interface Props {
    folder: string;
    page?: number;
    si?: boolean;
    tab?: string;
    views?: Views | null;
    onclose: () => void;
    onsaved?: () => void;
    onfilter?: (filter: LibraryFilter) => void;
    onopen?: (folder: string) => void;
  }
  let { folder, page: startPage = 1, si: startSi = false, tab: startTab = 'card', views = null, onclose, onsaved = () => {}, onfilter = () => {}, onopen = () => {} }: Props = $props();

  /** A paper of the base this one cites, or that cites it: entry `n` of the citing bibliography. */
  interface Cite {
    n: number;
    folder: string;
    key: string;
  }

  /** `GET /api/papers/<folder>`. */
  interface PaperDetail {
    paper: { key: string; title: string; tags: string[]; authors?: string[] | null };
    card: string;
    references?: string | null;
    citations?: { cites?: Cite[] | null; cited_by?: Cite[] | null } | null;
    si_file?: string | null;
    pages?: number[] | null;
    si_pages?: number[] | null;
    error?: string;
  }

  /** An entry of the "Open with" menu (`GET /api/viewers`). */
  interface Viewer {
    id: string;
    label: string;
    available: boolean;
  }

  /** The card's metadata fields as the server has them (`GET /api/papers/<folder>/meta`). */
  type MetaFields = Record<string, string | string[] | null | undefined>;
  interface Meta {
    key: string;
    fields: MetaFields;
    tags: string[];
  }

  /** The edit form: field -> string (authors comma-separated), tags an array. */
  type FormValue = string | string[];
  interface CardForm {
    tags: string[];
    authors: string;
    [field: string]: FormValue;
  }

  let detail = $state<PaperDetail | null>(null);
  let failure = $state('');
  // The props give the start only: from then on the view moves on its own.
  let si = $state(untrack(() => startSi));
  let page = $state(untrack(() => startPage)); // the PDF pane's page (the toolbar drives it)
  let textPage = $state(untrack(() => startPage)); // the Text pane's page; the panes scroll independently
  let total = $state<number | null>(null); // PDF page count, known once the PDF is loaded
  // Keep synced: each pane follows the other. On by default; the last choice is remembered.
  // Read-only (Mobile Dashboard): no PDF pane, so the page toolbar always drives the text.
  let synced = $state(readOnly || localStorage.getItem('paperSync') !== 'off');
  let tab = $state(untrack(() => startTab)); // 'card' | 'text' | 'refs'
  let textRev = $state(0); // bumped by a screen command's refresh: the text pane loads again
  let openMsg = $state('');
  let openErr = $state('');
  let viewers = $state<Viewer[]>([]); // the "Open with" menu
  let chosen = $state('pdfcraft'); // the default entry: the one used last (settings last_viewer)
  let menu = $state(false);
  let goto = $state('');

  // Bibliography: split at the ref-N anchors so a matched entry gets its "→ Key" link.
  const CITE_NONE = 'none';
  let refChunks = $derived.by(() => {
    const src = detail?.references;
    if (!src) return [];
    const parts = src.split(/<a id="ref-(\d+)"><\/a>/);
    const links: Partial<Record<string, Cite[]>> = {};
    for (const c of detail?.citations?.cites ?? []) (links[c.n] ??= []).push(c);
    const out: { n: number | null; html: string; links: Cite[] }[] = [{ n: null, html: parse(parts[0]), links: [] }];
    for (let i = 1; i < parts.length; i += 2) {
      out.push({ n: +parts[i], html: parse(parts[i + 1]), links: links[parts[i]] ?? [] });
    }
    return out;
  });
  // The papers this one cites, once each (several entries can cite the same paper).
  let citesUnique = $derived.by(() => {
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local to this derivation, never kept
    const seen = new Map<string, Cite & { ns: number[] }>();
    for (const c of detail?.citations?.cites ?? []) {
      if (!seen.has(c.folder)) seen.set(c.folder, { ...c, ns: [] });
      // Set just above when it was missing.
      (seen.get(c.folder) as Cite & { ns: number[] }).ns.push(c.n);
    }
    return [...seen.values()];
  });
  // The papers that cite this one.
  let citedBy = $derived(detail?.citations?.cited_by ?? []);

  $effect(() => {
    void loadAuthorInfo();
  });

  function loadViewers() {
    fetch('/api/viewers')
      .then((r) => (r.ok ? (r.json() as Promise<{ viewers: Viewer[]; last: string }>) : null))
      .then((d) => {
        if (!d) return;
        viewers = d.viewers;
        chosen = d.last;
      })
      .catch(() => {});
  }

  $effect(() => {
    if (readOnly) return; // no Open with on the Mobile Dashboard
    loadViewers();
  });

  async function fetchDetail(f: string): Promise<PaperDetail> {
    const r = await fetch('/api/papers/' + encodeURIComponent(f));
    const d = (await r.json()) as PaperDetail;
    if (!r.ok) throw new Error(d.error || 'HTTP ' + String(r.status));
    return d;
  }

  function loadDetail(f: string) {
    return fetchDetail(f)
      .then((d) => (detail = d))
      .catch((e: unknown) => (failure = errorText(e)));
  }

  let firstLoad: Promise<unknown> | undefined;
  $effect(() => {
    firstLoad = loadDetail(folder);
  });

  // Card metadata editor (Card tab, Edit): GET/PUT /api/papers/<folder>/meta.
  const LISTS = ['authors', 'tags'];
  const TEXTS = ['title', 'year', 'added', 'journal', 'doi', 'type', 'volume', 'number', 'pages', 'publisher', 'url'];
  let meta = $state<Meta | null>(null); // the server's Meta while editing
  // Filled by startEdit before the form shows.
  let form = $state<CardForm>({} as CardForm);
  let problems = $state<Partial<Record<string, string>>>({});
  let editErr = $state('');
  let editMsg = $state('');
  let saving = $state(false);

  const toForm = (f: MetaFields) =>
    Object.fromEntries(
      Object.entries(f).map(([k, v]) => [k, k === 'authors' ? ((v as string[] | null | undefined) || []).join(', ') : k === 'tags' ? [...((v as string[] | null | undefined) || [])] : (v ?? '')])
    ) as CardForm;
  // Authors: comma separated (newlines also split).
  const fromForm = (k: string, v: FormValue) =>
    k === 'authors' ? (v as string).split(/[\n,]/).map((a) => a.trim()).filter(Boolean) : k === 'tags' ? v : (v as string).trim();
  const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

  async function fetchMeta(): Promise<Meta> {
    const r = await fetch(`/api/papers/${encodeURIComponent(folder)}/meta`);
    const d = (await r.json()) as Meta & { error?: string };
    if (!r.ok) throw new Error(d.error || 'HTTP ' + String(r.status));
    return d;
  }

  async function startEdit() {
    editErr = '';
    editMsg = '';
    keyWarning = '';
    problems = {};
    try {
      const d = await fetchMeta();
      meta = d;
      form = toForm(d.fields);
    } catch (e) {
      editErr = errorText(e);
    }
  }

  // What Save would send: the fields of the form that differ from the card.
  function changedFields() {
    // Called while editing only: `meta` is set.
    const fields = (meta as Meta).fields;
    const changed: Record<string, FormValue> = {};
    for (const [k, v] of Object.entries(form)) {
      const nv = fromForm(k, v);
      const old = LISTS.includes(k) ? fields[k] || [] : fields[k] ?? '';
      if (!same(nv, old)) changed[k] = nv;
    }
    return changed;
  }

  async function saveEdit() {
    const body = changedFields();
    if (!Object.keys(body).length) {
      meta = null;
      return;
    }
    saving = true;
    editErr = '';
    problems = {};
    try {
      const r = await fetch(`/api/papers/${encodeURIComponent(folder)}/meta`, {
        method: 'PUT',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify(body),
      });
      const d = (await r.json()) as { changed: string[]; key_warning?: string | null; problems?: Record<string, string> | null; error: string };
      if (r.status === 422) {
        problems = d.problems || {};
        editErr = d.error;
        return;
      }
      if (!r.ok) throw new Error(d.error || 'HTTP ' + String(r.status));
      meta = null;
      editMsg = `Saved: ${d.changed.join(', ')}; INDEX.md and library.bib rebuilt.`;
      keyWarning = d.key_warning || '';
      await loadDetail(folder);
      onsaved();
    } catch (e) {
      editErr = errorText(e);
    } finally {
      saving = false;
    }
  }
  let keyWarning = $state('');

  // The first tag is the Primary tag (ADR 0007): the star sets it, the other tags stay sorted after it.
  function toggleTag(t: string, on: boolean) {
    form.tags = toggled(form.tags, t, on);
  }

  function setPage(n: number) {
    const max = total ?? Infinity;
    page = Math.min(Math.max(1, Math.floor(n) || 1), max);
    if (synced) textPage = page;
  }

  function setSynced(on: boolean) {
    synced = on;
    localStorage.setItem('paperSync', on ? 'on' : 'off');
    if (on) textPage = page;
  }

  function pdfScrolled(n: number) {
    page = n;
    if (synced) textPage = n;
  }

  function textScrolled(n: number) {
    textPage = n;
    if (synced) page = n;
  }

  // "← Text": move the text to the PDF's page (and show it).
  function textToPdf() {
    textPage = page;
    tab = 'text';
  }

  function switchText(toSi: boolean) {
    if (si === toSi) return;
    si = toSi;
    page = 1;
    textPage = 1;
    total = null;
  }

  // Read-only: the page count comes from the text's markers (there is no PDF to count them).
  $effect(() => {
    if (!readOnly || !detail) return;
    const pages = (si ? detail.si_pages : detail.pages) ?? [];
    total = pages.length ? Math.max(...pages) : null;
  });

  let chosenLabel = $derived(viewers.find((v) => v.id === chosen)?.label ?? 'PdfCraft');

  // Open the PDF with a viewer; the server remembers it as the next default.
  async function openWith(id: string) {
    menu = false;
    openMsg = '';
    openErr = '';
    try {
      const r = await fetch(`/api/papers/${encodeURIComponent(folder)}/open`, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ si, viewer: id }),
      });
      const d = (await r.json()) as { viewer: string; opened: string; label: string; error?: string };
      if (!r.ok) throw new Error(d.error || 'HTTP ' + String(r.status));
      chosen = d.viewer;
      openMsg = `Opened ${d.opened} with ${d.label}`;
    } catch (e) {
      openErr = errorText(e);
    }
  }

  async function revealFolder() {
    menu = false;
    openMsg = '';
    openErr = '';
    try {
      const r = await fetch(`/api/papers/${encodeURIComponent(folder)}/reveal`, { method: 'POST' });
      const d = (await r.json()) as { opened: string; error?: string };
      if (!r.ok) throw new Error(d.error || 'HTTP ' + String(r.status));
      openMsg = `Opened folder ${d.opened}`;
    } catch (e) {
      openErr = errorText(e);
    }
  }

  function onkey(e: KeyboardEvent) {
    if ((e.target as Element).closest('input, textarea, select')) return;
    if (e.key === 'ArrowRight' || e.key === 'PageDown') setPage(page + 1);
    else if (e.key === 'ArrowLeft' || e.key === 'PageUp') setPage(page - 1);
    else if (e.key === 'Escape') {
      if (menu) menu = false;
      else onclose();
    }
  }

  const controls: PaperControls = {
    get folder() {
      return folder;
    },
    async ready() {
      await firstLoad;
      if (failure) throw new Error('cannot load the paper: ' + failure);
    },
    state: () => ({ folder, key: detail?.paper.key ?? null, tab, si, page, textPage }),
    unsaved: () =>
      meta && (saving || Object.keys(changedFields()).length)
        ? `the card edit form of ${meta.key} has unsaved changes`
        : null,
    // Moves the paper on screen; the card edit form keeps what is typed in it.
    show({ tab: toTab, si: toSi, page: toPage }) {
      if (toSi !== undefined) switchText(toSi);
      if (toTab) tab = toTab;
      if (toPage !== undefined) {
        setPage(toPage);
        textPage = page;
      }
    },
    reloadViewers: () => {
      loadViewers();
    },
    // Loads the paper and its text again (`text: false`: the card alone, so that the text pane
    // stays where it is). A card edit form with input is left alone; one with nothing typed in
    // it follows the new card.
    async refresh(check: Check, { text = true } = {}) {
      await firstLoad;
      const editing = meta;
      const [d, m] = await Promise.all([fetchDetail(folder), editing ? fetchMeta() : null]);
      check();
      detail = d;
      failure = '';
      if (m && editing && meta === editing && !saving && same(form, toForm(editing.fields))) {
        meta = m;
        form = toForm(m.fields);
      }
      if (si && !d.si_file) switchText(false);
      if (text) textRev++;
    },
  };
  $effect(() => views?.register('paper', controls));

  const tabBtn = 'rounded-md px-3 py-1 text-sm font-medium';
</script>

<svelte:window
  onkeydown={onkey}
  onclick={(e: MouseEvent) => {
    if (menu && !(e.target as Element).closest('[data-openwith]')) menu = false;
  }} />

<div class="mb-4 flex flex-wrap items-center gap-3">
  <button class="btn" onclick={onclose}>← Library</button>
  {#if detail}
    <div class="min-w-0 flex-1">
      <div class="flex flex-wrap items-baseline gap-2">
        <span class="text-lg font-semibold text-slate-900 dark:text-slate-100">{detail.paper.key}</span>
        {#each detail.paper.tags as t, i (i)}<button
            type="button"
            class="badge cursor-pointer hover:ring-indigo-400 dark:hover:ring-indigo-400"
            title={tagTitle(t) ?? `Show the ${t} papers`}
            onclick={() => { onfilter({ tag: t }); }}>{t}</button>{/each}
      </div>
      {#if detail.paper.authors?.length}
        <p class="flex flex-wrap gap-x-2 text-sm text-slate-500 dark:text-slate-400">
          {#each detail.paper.authors as a, i (i)}<button
              type="button"
              class="cursor-pointer hover:text-indigo-700 hover:underline dark:hover:text-indigo-300"
              title={authorTitle(a, `Show the papers of ${a}`)}
              onclick={() => { onfilter({ author: a }); }}>{a}{i < detail.paper.authors.length - 1 ? ',' : ''}</button>{/each}
        </p>
      {/if}
      <p class="{readOnly ? '' : 'truncate'} text-slate-600 dark:text-slate-300" title={detail.paper.title}>{detail.paper.title}</p>
    </div>
  {/if}
</div>

{#if failure}
  <p class="err">Cannot load the paper: {failure}</p>
{:else if !detail}
  <p>Loading...</p>
{:else}
  {#if !readOnly || detail.si_file || tab === 'text'}
  <div class="card mb-4 flex flex-wrap items-center gap-3 p-3">
    {#if detail.si_file}
      <div class="flex rounded-lg bg-slate-100 p-0.5 dark:bg-slate-800">
        <button class="{tabBtn} {!si ? 'bg-white shadow-sm dark:bg-slate-600 dark:text-slate-50' : 'text-slate-500 dark:text-slate-400'}" onclick={() => { switchText(false); }}>Main</button>
        <button class="{tabBtn} {si ? 'bg-white shadow-sm dark:bg-slate-600 dark:text-slate-50' : 'text-slate-500 dark:text-slate-400'}" onclick={() => { switchText(true); }}>Supplement</button>
      </div>
    {/if}
    {#if !readOnly || tab === 'text'}
    <div class="flex items-center gap-1">
      <button class="btn" disabled={page <= 1} onclick={() => { setPage(page - 1); }} aria-label="Previous page">‹</button>
      <span class="px-2 tabular-nums">{si ? 'SI' : 'PDF'} p. {page}{total ? ` / ${String(total)}` : ''}</span>
      <button class="btn" disabled={total != null && page >= total} onclick={() => { setPage(page + 1); }} aria-label="Next page">›</button>
    </div>
    <form class="flex items-center gap-1" onsubmit={(e) => { e.preventDefault(); setPage(Number(goto)); goto = ''; }}>
      <input type="number" min="1" class="w-20" placeholder="page" bind:value={goto} />
      <button class="btn">Go</button>
    </form>
    {/if}
    {#if !readOnly}
    <label class="flex items-center gap-1.5 text-sm" title="Scrolling either pane moves the other to the same page">
      <input type="checkbox" checked={synced} onchange={(e) => { setSynced(e.currentTarget.checked); }} />
      Keep synced
    </label>
    <div class="ml-auto flex items-center gap-2">
      {#if openMsg}<small class="text-emerald-700 dark:text-emerald-300">{openMsg}</small>{/if}
      <button class="btn" onclick={revealFolder} title="Open the paper's folder (card, markdown text, assets) in the file explorer">Open folder</button>
      <div class="relative flex" data-openwith>
        <button class="btn btn-primary rounded-r-none" onclick={() => openWith(chosen)} title="Open the PDF with {chosenLabel}">Open with {chosenLabel}</button>
        <button class="btn btn-primary rounded-l-none border-l border-white/30 px-2" aria-label="Choose the viewer" aria-expanded={menu} onclick={() => (menu = !menu)}>▾</button>
        {#if menu}
          <ul class="absolute top-full right-0 z-20 mt-1 min-w-48 list-none rounded-lg border border-slate-200 bg-white p-1 shadow-lg dark:border-slate-700 dark:bg-slate-800" role="menu">
            {#each viewers as v (v.id)}
              <li>
                <button
                  class="flex w-full items-center gap-2 rounded-md px-3 py-1.5 text-left text-sm hover:bg-slate-100 disabled:opacity-50 dark:hover:bg-slate-700"
                  role="menuitem"
                  disabled={!v.available}
                  title={v.available ? '' : 'Not configured: see Settings (gear icon)'}
                  onclick={() => openWith(v.id)}>
                  <span class="w-3">{v.id === chosen ? '✓' : ''}</span>{v.label}
                </button>
              </li>
            {/each}
          </ul>
        {/if}
      </div>
    </div>
    {/if}
  </div>
  {/if}
  {#if openErr}<p class="err mb-4">{openErr}</p>{/if}

  <div class="grid grid-cols-1 items-start gap-4 {readOnly ? '' : 'xl:grid-cols-2'}">
    <section class="card {readOnly ? 'min-w-0 p-3 sm:p-4' : 'p-4'}">
      <div class="mb-3 flex items-center gap-2">
      <div class="flex rounded-lg bg-slate-100 p-0.5 dark:bg-slate-800 w-fit">
        <button class="{tabBtn} {tab === 'card' ? 'bg-white shadow-sm dark:bg-slate-600 dark:text-slate-50' : 'text-slate-500 dark:text-slate-400'}" onclick={() => (tab = 'card')}>Card</button>
        <button class="{tabBtn} {tab === 'text' ? 'bg-white shadow-sm dark:bg-slate-600 dark:text-slate-50' : 'text-slate-500 dark:text-slate-400'}" onclick={() => (tab = 'text')}>Text</button>
        <button class="{tabBtn} {tab === 'refs' ? 'bg-white shadow-sm dark:bg-slate-600 dark:text-slate-50' : 'text-slate-500 dark:text-slate-400'}" onclick={() => (tab = 'refs')}>Bibliography</button>
      </div>
      {#if tab === 'text' && !readOnly}
        <button class="btn ml-auto" disabled={synced} title={synced ? 'Keep synced is on' : 'Move the PDF to the page of the text'} onclick={() => (page = textPage)}>→ PDF</button>
      {/if}
      </div>
      {#if tab === 'card' && meta}
        <form class="grid max-h-[80vh] grid-cols-[8rem_1fr] items-start gap-x-3 gap-y-2 overflow-auto text-sm" onsubmit={(e) => { e.preventDefault(); void saveEdit(); }}>
          <label for="f-key" class="block pt-1">Key (not editable)</label>
          <input id="f-key" value={meta.key} disabled />
          <span class="pt-1">Tags</span>
          <div>
            <p class="mb-1 text-xs text-slate-500 dark:text-slate-400">
              Primary tag: <strong>{form.tags[0] ?? 'none'}</strong> (★). Click ☆ on a ticked tag to make it primary.
            </p>
            <div class="flex flex-wrap gap-x-3 gap-y-1">
              {#each meta.tags as t, i (i)}
                <span class="flex items-center gap-1">
                  <label class="flex items-center gap-1" title={tagTitle(t)}>
                    <input type="checkbox" checked={form.tags.includes(t)} onchange={(e) => { toggleTag(t, e.currentTarget.checked); }} />{t}
                  </label>
                  {#if form.tags.includes(t)}
                    {#if form.tags[0] === t}
                      <span class="text-amber-500" title="Primary tag" aria-label="{t} is the primary tag">★</span>
                    {:else}
                      <button
                        type="button"
                        class="cursor-pointer text-slate-400 hover:text-amber-500"
                        title="Make {t} the primary tag"
                        aria-label="Make {t} the primary tag"
                        onclick={() => (form.tags = makePrimary(form.tags, t))}>☆</button>
                    {/if}
                  {/if}
                </span>
              {/each}
            </div>
            {#if problems.tags}<small class="err">{problems.tags}</small>{/if}
          </div>
          <label for="f-authors" class="block pt-1">Authors</label>
          <div class="flex flex-col">
            <input id="f-authors" bind:value={form.authors} placeholder="Cui J., Gao P., Deng Y." />
            {#if problems.authors}<small class="err">{problems.authors}</small>{/if}
          </div>
          {#each TEXTS as k, i (i)}
            <label for="f-{k}" class="block pt-1">{k}</label>
            <div class="flex flex-col">
              <input id="f-{k}" bind:value={form[k]} placeholder={k === 'added' ? 'YYYY-MM-DD' : ''} />
              {#if problems[k]}<small class="err">{problems[k]}</small>{/if}
            </div>
          {/each}
          {#if editErr}<p class="err col-span-2">{editErr}</p>{/if}
          <div class="col-start-2 flex gap-2">
            <button class="btn btn-primary" disabled={saving}>{saving ? 'Saving...' : 'Save'}</button>
            <button type="button" class="btn" disabled={saving} onclick={() => { meta = null; problems = {}; editErr = ''; }}>Cancel</button>
          </div>
        </form>
      {:else if tab === 'card'}
        <div class="flex items-center gap-2">
          <small class="font-mono">card.md</small>
          {#if !readOnly}<button class="btn ml-auto" onclick={startEdit}>Edit</button>{/if}
        </div>
        {#if editErr}<p class="err">{editErr}</p>{/if}
        {#if keyWarning}<p class="warn">{keyWarning}</p>{/if}
        {#if editMsg}<small class="text-emerald-700 dark:text-emerald-300">{editMsg}</small>{/if}
        <!-- eslint-disable-next-line svelte/no-at-html-tags -- marked output with raw HTML escaped (renderer.html above) -->
        <div class="md max-h-[80vh] overflow-auto" data-pane="card">{@html parse(detail.card)}</div>
      {:else if tab === 'refs'}
        <div data-pane="bibliography">
        <small class="font-mono">assets/references.md</small>
        <div class="mt-2 grid gap-1 text-sm">
          <p>
            <strong>Cites in base:</strong>
            {#each citesUnique as c, i (i)}<button type="button" class="cursor-pointer text-indigo-700 hover:underline dark:text-indigo-300" title="entries {c.ns.join(', ')}" onclick={() => { onopen(c.folder); }}>{c.key}</button>{i < citesUnique.length - 1 ? ', ' : ''}{:else}{CITE_NONE}{/each}
          </p>
          <p>
            <strong>Cited by in base:</strong>
            {#each citedBy as c, i (i)}<button type="button" class="cursor-pointer text-indigo-700 hover:underline dark:text-indigo-300" title="entry {c.n} of its bibliography" onclick={() => { onopen(c.folder); }}>{c.key}</button>{i < citedBy.length - 1 ? ', ' : ''}{:else}{CITE_NONE}{/each}
          </p>
        </div>
        {#if detail.references}
          <div class="max-h-[80vh] overflow-auto">
            {#each refChunks as c, i (i)}
              <!-- eslint-disable-next-line svelte/no-at-html-tags -- marked output with raw HTML escaped (renderer.html above) -->
              <div class="md">{@html c.html}</div>
              {#each c.links as l, j (j)}
                <button type="button" class="-mt-2 mb-2 block cursor-pointer text-sm text-indigo-700 hover:underline dark:text-indigo-300" title="Open {l.key}" onclick={() => { onopen(l.folder); }}>→ {l.key}</button>
              {/each}
            {/each}
          </div>
        {:else}
          <p class="warn mt-2">No bibliography for this paper (no assets/references.md).</p>
        {/if}
        </div>
      {:else}
        <div data-pane="text">
          {#key textRev}
            <TextScroll {folder} {si} page={textPage} onvisible={textScrolled} />
          {/key}
        </div>
      {/if}
    </section>
    {#if !readOnly}
    <section class="card p-4">
      <div class="mb-1 flex">
        <button class="btn" disabled={synced && tab === 'text'} title={synced && tab === 'text' ? 'Keep synced is on' : 'Move the text to the page of the PDF'} onclick={textToPdf}>← Text</button>
      </div>
      <PdfPage {folder} {page} {si} ontotal={(n: number) => (total = n)} onvisible={pdfScrolled} />
    </section>
    {/if}
  </div>
{/if}
