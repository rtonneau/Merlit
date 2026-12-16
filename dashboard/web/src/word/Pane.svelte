<script lang="ts">
  import { untrack } from 'svelte';
  import { errorText } from '../shared/errors.js';
  import { insertCitation, missingText, notices, type Chosen, type WordDocument } from './document.js';
  import { updateDocument } from './update.js';
  import { format, health, search, type Hit, type Hits } from './service.js';

  let { opening }: { opening: Promise<WordDocument> } = $props();

  let doc = $state.raw<WordDocument | null>(null);
  /** Why nothing can be inserted here. */
  let closed = $state('');
  let left = $state.raw<string[]>([]);
  let count = $state<number | null>(null);

  let query = $state('');
  let found = $state.raw<Hits | null>(null);
  let searchError = $state('');
  let chosen = $state<Chosen[]>([]);

  /** What is being done: one thing at a time. */
  let busy = $state<'insert' | 'update' | 'bibliography' | null>(null);
  let failed = $state('');
  let done = $state('');
  let notes = $state.raw<string[]>([]);

  /** Count the citations and say what is left alone. */
  async function look(open: WordDocument): Promise<void> {
    try {
      const now = await open.read();
      count = now.citations.filter((c) => c.text !== '').length;
      left = notices(now);
    } catch (e) {
      failed ||= `Merlit could not read the citations of this document: ${errorText(e)}`;
    }
  }

  async function start(): Promise<void> {
    try {
      doc = await opening;
    } catch (e) {
      closed = errorText(e);
      return;
    }
    await look(doc);
  }
  void untrack(start);

  let timer: ReturnType<typeof setTimeout> | undefined;
  let asked = 0;
  function typed(): void {
    clearTimeout(timer);
    timer = setTimeout(() => void find(query.trim()), 200);
  }
  async function find(q: string): Promise<void> {
    const mine = ++asked;
    try {
      const hits = q ? await search(q) : null;
      if (mine === asked) [found, searchError] = [hits, ''];
    } catch (e) {
      if (mine === asked) [found, searchError] = [null, errorText(e)];
    }
  }

  function choose(hit: Hit): void {
    chosen.push({ hit, page: '', prefix: '', suffix: '', hideAuthor: false });
    failed = done = '';
  }

  async function act(what: NonNullable<typeof busy>): Promise<void> {
    if (!doc || busy) return;
    busy = what;
    failed = done = '';
    notes = [];
    let failure = 'The citation was not inserted';
    try {
      if (what === 'insert') {
        await insertCitation(doc, format, $state.snapshot(chosen));
        chosen = [];
        done = 'Citation inserted.';
      }
      failure = what === 'bibliography' ? 'The bibliography was not inserted' : 'The document was not updated';
      const updated = await updateDocument(doc, format, what === 'bibliography');
      notes = updated.notes;
      if (what === 'bibliography') done = 'Bibliography inserted.';
      if (what === 'update') done = updated.changed ? 'Document updated.' : 'The document is up to date.';
    } catch (e) {
      failed = `${failure}: ${errorText(e)}`;
    }
    await look(doc);
    busy = null;
  }

  const name = (hit: Hit): string => hit.title ?? hit.key;
  const line = (hit: Hit): string => [hit.authors?.replaceAll(' and ', '; '), hit.year, hit.container].filter(Boolean).join(' · ');
  function total({ hits, total }: Hits): string {
    if (total === 0) return 'No work found';
    return hits.length < total ? `The first ${String(hits.length)} of ${String(total)} works found` : `${String(total)} found`;
  }
</script>

<main class="flex flex-col gap-3 p-4">
  <h1 class="flex items-center gap-2"><img src="/merlit-icon.svg" alt="" class="h-6 w-6" />Merlit</h1>

  {#if closed}<p role="alert" class="warn">{closed}</p>{/if}
  {#each left as notice (notice)}<p class="warn" data-notice>{notice}</p>{/each}

  <label class="flex flex-col items-stretch gap-1">
    Find a work
    <input type="search" bind:value={query} oninput={typed} placeholder="Author, title, year or key" />
  </label>
  {#if searchError}<p role="alert" class="err">{searchError}</p>{/if}
  {#if found}
    {#each found.problems as problem (problem)}<p class="warn">{problem}</p>{/each}
    <p role="status"><small>{total(found)}</small></p>
    {#if found.hits.length > 0}
      <ul class="card max-h-64 list-none divide-y divide-slate-200 overflow-auto pl-0 dark:divide-slate-700" aria-label="Works found">
        {#each found.hits as hit (hit.key)}
          <li>
            <button
              type="button"
              class="w-full px-3 py-2 text-left hover:bg-slate-50 disabled:cursor-not-allowed disabled:opacity-50 dark:hover:bg-slate-800"
              disabled={busy !== null || chosen.some((c) => c.hit.key === hit.key)}
              data-key={hit.key}
              onclick={() => { choose(hit); }}
            >
              <span class="block font-medium">{name(hit)}</span>
              <small>{line(hit)}{hit.source === 'listed' ? ' · without a paper' : ''}</small>
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  {/if}

  {#if chosen.length > 0}
    <section aria-labelledby="chosen" class="flex flex-col gap-2">
      <h2 id="chosen">Citation</h2>
      {#each chosen as work, i (work.hit.key)}
        <fieldset class="card flex min-w-0 flex-col gap-2 p-3" disabled={busy !== null} data-chosen={work.hit.key}>
          <legend class="sr-only">{name(work.hit)}</legend>
          <div class="flex items-start justify-between gap-2">
            <span class="min-w-0">
              <span class="block font-medium">{name(work.hit)}</span>
              <small>{line(work.hit)}</small>
            </span>
            <button type="button" class="btn" aria-label={`Remove ${name(work.hit)}`} onclick={() => { chosen.splice(i, 1); }}>Remove</button>
          </div>
          {#if missingText(work.hit)}<p class="warn" data-missing>{missingText(work.hit)}</p>{/if}
          <div class="grid grid-cols-3 gap-2">
            {#each [['prefix', 'Before'], ['page', 'Page'], ['suffix', 'After']] as const as [field, label] (field)}
              <label class="flex min-w-0 flex-col items-stretch gap-1">{label}<input type="text" class="min-w-0" data-field={field} bind:value={work[field]} /></label>
            {/each}
          </div>
          <label><input type="checkbox" bind:checked={work.hideAuthor} />Leave the author out</label>
        </fieldset>
      {/each}
    </section>
  {/if}

  <button type="button" class="btn btn-primary justify-center" disabled={!doc || busy !== null || chosen.length === 0} onclick={() => void act('insert')} data-insert>
    {busy === 'insert' ? 'Inserting...' : 'Insert at the cursor'}
  </button>
  <div class="flex flex-wrap gap-2">
    <button type="button" class="btn" disabled={!doc || busy !== null} onclick={() => void act('update')} data-update>
      {busy === 'update' ? 'Updating...' : 'Update'}
    </button>
    <button type="button" class="btn" disabled={!doc || busy !== null} onclick={() => void act('bibliography')} data-bibliography title="Below the paragraph of the cursor. Merlit keeps it up to date and replaces what you type in it.">
      {busy === 'bibliography' ? 'Inserting...' : 'Insert bibliography'}
    </button>
  </div>
  <p role="status" data-done>{done}</p>
  {#if failed}<p role="alert" class="err" data-failed>{failed}</p>{/if}
  {#each notes as note (note)}<p class="warn" data-note>{note}</p>{/each}

  <footer>
    <small>
      {#if count !== null}<span class="block" data-count={count}>{count === 1 ? '1 citation' : `${String(count)} citations`} in this document</span>{/if}
      {#await health() then { root, problem }}
        {#if problem === null}Library: <span class="break-all">{root}</span>{:else}<span role="alert">{problem}</span>{/if}
      {:catch e}
        <span role="alert">Merlit does not answer: {errorText(e)}</span>
      {/await}
    </small>
  </footer>
</main>
