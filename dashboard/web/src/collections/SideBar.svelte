<script lang="ts">
  import type { CollectionList } from '../generated/api.js';
  import { FIXED, isCollection, isFixed, rememberSideBar, sideBarShown, treeOf, type Entry } from './collections.js';

  // The column at the left of every view: the fixed entries, then the tree of Collections, each with
  // its number of papers. One button collapses and shows it.
  interface Props {
    /** The last list that could be read; null before the first. */
    list: CollectionList | null;
    /** Why the list could not be read now, or ''. */
    failure: string;
    /** The entry the Library shows; null in another view. */
    open: Entry | null;
    /** The height of the nav bar, under which the column stays when the page scrolls. */
    top: number;
    onopen: (entry: Entry) => void;
  }
  let { list, failure, open, top, onopen }: Props = $props();

  let shown = $state(sideBarShown());
  let tree = $derived(treeOf(list?.collections ?? []));

  function toggle() {
    shown = !shown;
    rememberSideBar(shown);
  }
</script>

{#snippet row(name: string, count: number | undefined, marked: boolean, entry: Entry)}
  <button
    class="flex w-full items-center gap-2 rounded-lg px-2.5 py-1 text-left text-sm disabled:cursor-default disabled:opacity-50 {marked
      ? 'bg-slate-900 text-white dark:bg-slate-100 dark:text-slate-900'
      : 'text-slate-600 hover:bg-slate-100 dark:text-slate-300 dark:hover:bg-slate-800'}"
    title={name}
    aria-current={marked ? 'page' : undefined}
    disabled={count === undefined && !('entry' in entry && entry.entry === 'all')}
    onclick={() => { onopen(entry); }}>
    <span class="min-w-0 flex-1 truncate">{name}</span>
    <span class="text-xs tabular-nums opacity-70">{count ?? '?'}</span>
  </button>
{/snippet}

<div class="shrink-0 border-r border-slate-200 dark:border-slate-800 {shown ? 'w-60' : 'w-12'}">
  <!-- pb-12: the last entry scrolls clear of the App window's status bar. -->
  <nav class="sticky overflow-y-auto p-2 pb-12" style:top="{top}px" style:max-height="calc(100vh - {top}px)" aria-label="Collections">
    <button
      class="grid size-8 place-items-center rounded-lg text-slate-500 hover:bg-slate-100 dark:text-slate-400 dark:hover:bg-slate-800"
      title={shown ? 'Hide the side bar' : 'Show the side bar'}
      aria-label={shown ? 'Hide the side bar' : 'Show the side bar'}
      aria-expanded={shown}
      onclick={toggle}>
      <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" class="size-5" aria-hidden="true"><rect x="2.5" y="3.5" width="15" height="13" rx="2" /><path d="M7.5 3.5v13" /></svg>
    </button>
    {#if shown}
      <ul class="mt-1 list-none p-0">
        {#each FIXED as f (f.entry)}
          <li>{@render row(f.name, list?.[f.entry].length, isFixed(open, f.entry), { entry: f.entry })}</li>
        {/each}
      </ul>
      {#if failure}<p class="err mt-2 text-xs break-words" role="alert">Cannot load the collections: {failure}</p>{/if}
      {#if tree.length}
        <ul class="mt-2 list-none border-t border-slate-200 p-0 pt-2 dark:border-slate-800">
          {#each tree as { collection: c, depth } (c.id)}
            <li aria-level={depth + 1} style:padding-left="{depth}rem">{@render row(c.name, c.papers.length, isCollection(open, c.id), { collection: c.id })}</li>
          {/each}
        </ul>
      {/if}
    {/if}
  </nav>
</div>
