<script lang="ts">
  // Search the base by meaning (Semantic) or by meaning and terms together (Hybrid), and list the
  // papers nearest to one paper (Related).
  // A passage opens its paper at that page in the Library (`onopen`).
  import { errorText } from '../shared/errors.js';
  import type { RelatedResult, SemanticResult } from '../generated/api.js';
  import type { Check, ViewControls, Views } from '../screen/index.js';
  import { failureText, groupResults, relatedRows, relatedUrl, semanticUrl, type PaperRow, type RelatedRow } from './semantic.js';

  interface Props {
    onopen?: (folder: string, page: number, si: boolean) => void;
    views?: Views | null;
  }
  let { onopen = () => {}, views = null }: Props = $props();

  let query = $state('');
  let hybrid = $state(true);
  let rerank = $state(true);
  let busy = $state(false);
  let failure = $state('');
  let rows = $state<PaperRow[] | null>(null); // null: nothing searched yet
  let searched = $state(''); // the query the rows answer
  let picked = $state(''); // the paper of the picker
  let related = $state<{ key: string; rows: RelatedRow[] } | null>(null);
  let papers = $state<{ key: string; folder: string; title: string }[]>([]);
  let seq = 0;

  async function get<T>(url: string): Promise<T> {
    const r = await fetch(url);
    if (!r.ok) throw new Error(await failureText(r));
    return r.json() as Promise<T>;
  }

  let firstLoad: Promise<void> | undefined;
  $effect(() => {
    firstLoad = get<{ papers: { key: string; folder: string; title: string }[] }>('/api/papers')
      .then((d) => { papers = d.papers; })
      .catch(() => {}); // the picker still takes a typed key
  });

  async function search() {
    const text = query.trim();
    if (!text) return;
    const mine = ++seq;
    busy = true;
    failure = '';
    try {
      const d = await get<SemanticResult>(semanticUrl(text, hybrid, undefined, rerank));
      if (mine !== seq) return;
      rows = groupResults(d);
      searched = text;
      related = null;
    } catch (e) {
      if (mine === seq) failure = errorText(e);
    } finally {
      if (mine === seq) busy = false;
    }
  }

  async function showRelated(key: string) {
    const k = key.trim();
    if (!k) return;
    const mine = ++seq;
    busy = true;
    failure = '';
    try {
      const d = await get<RelatedResult>(relatedUrl(k));
      if (mine !== seq) return;
      related = { key: d.key, rows: relatedRows(d) };
    } catch (e) {
      if (mine === seq) failure = errorText(e);
    } finally {
      if (mine === seq) busy = false;
    }
  }

  const controls: ViewControls & { state(): Record<string, never> } = {
    ready: () => firstLoad ?? Promise.resolve(),
    state: () => ({}),
    // eslint-disable-next-line @typescript-eslint/require-await -- a throw of check() must reject
    async refresh(check: Check) {
      check();
    },
  };
  $effect(() => views?.register('semantic', controls));
</script>

<form class="mb-4 flex flex-wrap items-center gap-3" onsubmit={(e) => { e.preventDefault(); void search(); }}>
  <input
    class="min-w-64 flex-1"
    type="search"
    placeholder="Describe what you look for, e.g. hydrated electron decay at high dose rate"
    aria-label="Semantic query"
    bind:value={query} />
  <label class="inline-flex items-center gap-2 text-sm" title="Hybrid adds the exact-term ranking to the meaning ranking">
    <input type="checkbox" bind:checked={hybrid} />
    {hybrid ? 'Hybrid' : 'Semantic'}
  </label>
  <label class="inline-flex items-center gap-2 text-sm" title="A cross-encoder rereads the top candidates and reorders them (about 2.5 s more on CPU)">
    <input type="checkbox" bind:checked={rerank} />
    Rerank
  </label>
  <button class="btn" type="submit" disabled={busy || !query.trim()}>Search</button>
</form>

<div class="mb-4 flex flex-wrap items-center gap-3 text-sm">
  <span class="text-slate-600 dark:text-slate-300">Related papers of</span>
  <input class="w-72" list="semantic-papers" placeholder="paper key, e.g. Chappuis_2024" aria-label="Paper for Related papers" bind:value={picked} />
  <datalist id="semantic-papers">
    {#each papers as p (p.folder)}
      <option value={p.key}>{p.title}</option>
    {/each}
  </datalist>
  <button class="btn" type="button" disabled={busy || !picked.trim()} onclick={() => { void showRelated(picked); }}>Show related</button>
</div>

{#if failure}
  <p class="err" role="alert">{failure}</p>
{:else if busy}
  <p>Loading...</p>
{/if}

{#if related}
  <section class="mb-6">
    <h2 class="mb-2 text-lg font-semibold">Related to {related.key}</h2>
    {#if related.rows.length === 0}
      <p class="text-slate-600 dark:text-slate-300">No related paper.</p>
    {:else}
      <ul class="space-y-1">
        {#each related.rows as r (r.folder)}
          <li class="flex items-baseline gap-3">
            <span class="w-12 shrink-0 font-mono text-xs text-slate-500">{r.similarity}</span>
            <button class="text-left text-indigo-600 hover:underline dark:text-indigo-400" onclick={() => { onopen(r.folder, 1, false); }}>
              <strong>{r.key}</strong> {r.title}
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  </section>
{/if}

{#if rows && !failure}
  {#if rows.length === 0}
    <p class="text-slate-600 dark:text-slate-300">No paper matches "{searched}".</p>
  {:else}
    <ul class="space-y-4">
      {#each rows as p (p.folder)}
        <li class="rounded-lg border border-slate-200 p-3 dark:border-slate-800">
          <div class="flex flex-wrap items-baseline gap-3">
            <button class="text-left font-semibold text-indigo-600 hover:underline dark:text-indigo-400" onclick={() => { onopen(p.folder, 1, false); }}>
              {p.key}
            </button>
            <span class="min-w-0 flex-1">{p.title}</span>
            <span class="font-mono text-xs text-slate-500" title="score{p.card ? `, card similarity ${p.card}` : ''}">score {p.score}</span>
            <button class="text-sm text-slate-600 underline hover:text-slate-900 dark:text-slate-300 dark:hover:text-slate-100" onclick={() => { picked = p.key; void showRelated(p.key); }}>Related</button>
          </div>
          {#if p.passages.length}
            <ul class="mt-2 space-y-1 text-sm">
              {#each p.passages as x (x.where + x.text)}
                <li class="flex items-baseline gap-3">
                  <button class="w-20 shrink-0 text-left text-indigo-600 hover:underline dark:text-indigo-400" onclick={() => { onopen(p.folder, x.page, x.si); }}>{x.where}</button>
                  <span class="w-10 shrink-0 font-mono text-xs text-slate-500">{x.similarity}</span>
                  <span class="min-w-0 text-slate-700 dark:text-slate-300">{x.text}</span>
                </li>
              {/each}
            </ul>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
{/if}
