<script lang="ts">
  import type { Outdated } from '../screen/index.js';

  // What the page says at the top, when there is something: a failed menu command, what the agent
  // changed, and what on screen is out of date because of it.
  interface Props {
    menuFailure: string;
    notes: { id: number; text: string }[];
    outdated: Outdated | null;
    ondismissmenu: () => void;
    ondismissnotes: () => void;
    onreload: () => void;
  }
  let { menuFailure, notes, outdated, ondismissmenu, ondismissnotes, onreload }: Props = $props();
</script>

{#if menuFailure}
  <div role="alert" class="mx-auto flex max-w-[110rem] items-start gap-3 px-4 pb-3 text-sm">
    <p class="err min-w-0 flex-1 break-words">The menu command failed: {menuFailure}</p>
    <button class="text-slate-500 hover:text-slate-800 dark:hover:text-slate-200" aria-label="Dismiss the message" onclick={ondismissmenu}>✕</button>
  </div>
{/if}
{#if notes.length || outdated}
  <div role="status" class="mx-auto flex max-w-[110rem] items-start gap-3 px-4 pb-3 text-sm">
    <div class="min-w-0 flex-1">
      {#each notes as note (note.id)}
        <p class="break-words text-violet-700 dark:text-violet-300">Agent: {note.text}</p>
      {/each}
      {#if outdated}
        <p class="font-medium break-words text-amber-700 dark:text-amber-400">
          The {outdated.view} view is out of date: {outdated.reason}.
          <button class="cursor-pointer underline" onclick={onreload}>Reload</button>
        </p>
      {/if}
    </div>
    <button class="text-slate-500 hover:text-slate-800 dark:hover:text-slate-200" aria-label="Dismiss the agent notice" onclick={ondismissnotes}>✕</button>
  </div>
{/if}
