<script lang="ts">
  import type { LinkState } from '../link/index.js';
  import { errorMessage } from './errors.js';

  // The Dashboard link control: a badge when an agent has called recently, and a panel
  // with Pause / Resume and the activity list. The button is always there, so that Pause can be
  // reached before any agent calls. `link` is the state of src/link.
  interface Props {
    link: LinkState;
    onpause: () => Promise<void>;
    onresume: () => Promise<void>;
    up?: boolean; // the panel opens upwards (the status bar at the bottom)
  }
  let { link, onpause, onresume, up = false }: Props = $props();

  let open = $state(false);
  let busy = $state(false);
  let failed = $state('');
  let box: HTMLDivElement; // the button and its panel: a click outside closes the panel

  let label = $derived(link.paused ? 'Agent paused' : link.agentConnected ? 'Agent connected' : 'Agent link');
  let status = $derived(
    link.paused
      ? 'Paused: the agent is refused until you click Resume.'
      : link.agentConnected
        ? 'An agent used the link in the last few minutes.'
        : 'No agent has used the link recently.',
  );
  let offline = $derived(
    link.online
      ? ''
      : link.released && !link.unreachable
        ? 'More recently used tabs hold the channels. This tab takes one when focused or when one is free; until then it refreshes every few seconds.'
        : 'This tab is not connected to the server; it retries by itself.',
  );
  const colour: Record<string, string> = { ok: 'text-emerald-700 dark:text-emerald-400', refused: 'text-amber-700 dark:text-amber-400', failed: 'text-rose-700 dark:text-rose-400' };

  async function toggle() {
    busy = true;
    failed = '';
    const pausing = !link.paused;
    try {
      await (pausing ? onpause() : onresume());
    } catch (e) {
      failed = `${pausing ? 'Pause' : 'Resume'} failed: ${errorMessage(e)}`;
    }
    busy = false;
  }

  function outside(e: PointerEvent) {
    if (open && !box.contains(e.target as Node | null)) open = false;
  }

  function escape(e: KeyboardEvent) {
    if (e.key === 'Escape') open = false;
  }
</script>

<svelte:window onpointerdown={outside} onkeydown={escape} />

<div class="relative" bind:this={box}>
  <button
    class="inline-flex items-center gap-2 whitespace-nowrap rounded-lg px-3 py-1.5 text-sm font-medium transition-colors {link.paused
      ? 'bg-amber-400 text-amber-950 hover:bg-amber-300'
      : link.agentConnected
        ? 'bg-violet-600 text-white hover:bg-violet-500'
        : 'text-slate-500 hover:bg-slate-100 dark:text-slate-400 dark:hover:bg-slate-800'}"
    title={status}
    aria-expanded={open}
    onclick={() => (open = !open)}>
    {#if link.agentConnected && !link.paused}
      <span class="size-2 animate-pulse rounded-full bg-white"></span>
    {/if}
    {label}
  </button>
  {#if open}
    <div class="absolute right-0 z-20 w-96 {up ? 'bottom-full mb-2' : 'top-full mt-2'} max-w-[90vw] rounded-lg border border-slate-200 bg-white p-3 text-sm shadow-lg dark:border-slate-700 dark:bg-slate-900">
      <div class="flex items-start gap-3">
        <p class="flex-1 text-slate-700 dark:text-slate-200">{status}</p>
        <button
          class="rounded-lg px-3 py-1.5 font-medium {link.paused
            ? 'bg-indigo-600 text-white hover:bg-indigo-500'
            : 'bg-amber-400 text-amber-950 hover:bg-amber-300'}"
          disabled={busy}
          onclick={toggle}>{link.paused ? 'Resume' : 'Pause'}</button>
      </div>
      {#if offline}
        <p class="mt-2 text-slate-500 dark:text-slate-400">{offline}</p>
      {/if}
      {#if failed}
        <p class="mt-2 text-rose-700 dark:text-rose-400">{failed}</p>
      {/if}
      <h2 class="mt-3 text-xs font-semibold uppercase tracking-wide text-slate-500 dark:text-slate-400">Agent activity</h2>
      {#if link.activity.length === 0}
        <p class="mt-1 text-slate-500 dark:text-slate-400">Nothing yet.</p>
      {:else}
        <ul class="mt-1 max-h-72 list-none pl-0 divide-y divide-slate-100 overflow-y-auto dark:divide-slate-800">
          {#each link.activity as a, i (i)}
            <li class="py-1.5">
              <div class="flex items-baseline gap-2">
                <time class="font-mono text-xs text-slate-500 dark:text-slate-400" datetime={a.time} title={a.time}>{new Date(a.time).toLocaleTimeString()}</time>
                <span class="flex-1 break-all text-slate-800 dark:text-slate-100">{a.action}</span>
                <span class="text-xs font-medium {colour[a.outcome] ?? ''}">{a.outcome}</span>
              </div>
              {#if a.detail}
                <p class="mt-0.5 text-xs text-slate-500 dark:text-slate-400">{a.detail}</p>
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  {/if}
</div>
