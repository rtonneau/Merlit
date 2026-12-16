<script lang="ts">
  // The Log: what was asked of the server and how it went, newest first, read again while the view is open.
  // Opening it marks the errors as seen (the red count of the tab).
  import { errorText } from '../shared/errors.js';
  import type { LogEntry, LogView } from '../generated/api.js';
  import type { Views } from '../screen/index.js';
  import { failureText } from '../semantic/semantic.js';
  import {
    POLL_MS, copyText, countText, detailsShown, isError, newestId, rememberDetails, rememberSeen,
    resultText, sourceText, timeText, visible,
  } from './log.js';

  interface Props {
    /** The errors were seen: the count of the tab goes to 0. */
    onseen?: () => void;
    views?: Views | null;
  }
  let { onseen = () => {}, views = null }: Props = $props();

  let entries = $state.raw<LogEntry[]>([]);
  let loaded = $state(false);
  let failure = $state(''); // the Log could not be read: kept until the next read works
  let errorsOnly = $state(false);
  let details = $state(detailsShown());
  let query = $state('');
  let copied = $state(''); // the result of the last Copy

  async function load() {
    try {
      const r = await fetch('/api/log');
      if (!r.ok) throw new Error(await failureText(r));
      entries = ((await r.json()) as LogView).entries;
      failure = '';
      loaded = true;
      rememberSeen(newestId(entries));
      onseen();
    } catch (e) {
      failure = errorText(e);
    }
  }

  $effect(() => {
    const timer = setInterval(() => { void load(); }, POLL_MS);
    return () => { clearInterval(timer); };
  });

  const firstLoad = load();
  $effect(() => views?.register('log', { ready: () => firstLoad, refresh: async (check) => { check(); await load(); } }));

  let shown = $derived(visible(entries, { errorsOnly, details, query }));

  async function copy() {
    try {
      await navigator.clipboard.writeText(copyText(shown));
      copied = `Copied ${String(shown.length)} line(s).`;
    } catch (e) {
      copied = `Cannot copy: ${errorText(e)}`;
    }
  }
</script>

<div class="mb-4 flex flex-wrap items-center gap-3">
  <div class="inline-flex gap-4" role="radiogroup" aria-label="Which entries">
    <label class="inline-flex items-center gap-1.5 text-sm"><input type="radio" bind:group={errorsOnly} value={false} /> All</label>
    <label class="inline-flex items-center gap-1.5 text-sm"><input type="radio" bind:group={errorsOnly} value={true} /> Errors only</label>
  </div>
  <input class="w-64" type="search" placeholder="Search the Log" aria-label="Search the Log" bind:value={query} />
  <label class="inline-flex items-center gap-1.5 text-sm" title="the buttons and boxes that sent nothing">
    <input type="checkbox" bind:checked={details} onchange={() => { rememberDetails(details); }} /> Show details
  </label>
  <button class="btn" disabled={shown.length === 0} onclick={() => { void copy(); }}>Copy</button>
  {#if copied}<span class="text-sm text-slate-600 dark:text-slate-300" role="status">{copied}</span>{/if}
</div>

{#if failure}
  <p class="err mb-3" role="alert">The Log cannot be read: {failure}</p>
{/if}

{#if !loaded}
  {#if !failure}<p>Loading...</p>{/if}
{:else if shown.length === 0}
  <p class="text-sm text-slate-600 dark:text-slate-300">{entries.length === 0 ? 'Nothing in the Log yet.' : 'No entry matches.'}</p>
{:else}
  <div class="overflow-x-auto">
    <table class="w-full text-left text-sm">
      <thead>
        <tr class="border-b border-slate-200 dark:border-slate-800">
          <th class="py-1 pr-4 font-medium">Time</th>
          <th class="py-1 pr-4 font-medium">Action</th>
          <th class="py-1 pr-4 font-medium">Source</th>
          <th class="py-1 pr-4 font-medium">Result</th>
          <th class="py-1 pr-4 font-medium">Note</th>
          <th class="py-1 font-medium">Count</th>
        </tr>
      </thead>
      <tbody>
        {#each shown as e (e.id)}
          <tr class="border-b border-slate-100 align-top dark:border-slate-900">
            <td class="whitespace-nowrap py-1 pr-4 font-mono text-xs">{timeText(e.time)}</td>
            <td class="py-1 pr-4 break-all">{e.name}</td>
            <td class="py-1 pr-4">{sourceText(e)}</td>
            <td class="py-1 pr-4 {isError(e) ? 'font-medium text-rose-700 dark:text-rose-300' : ''}">{resultText(e)}</td>
            <td class="py-1 pr-4 break-words">{e.reason}</td>
            <td class="whitespace-nowrap py-1" title={countText(e)}>{e.count > 1 ? `×${String(e.count)}` : ''}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
{/if}
