<script lang="ts">
  import type { Snippet } from 'svelte';
  import { LinkBadge } from '../shared/index.js';
  import type { LinkState } from '../link/index.js';
  import type { ViewName } from '../screen/index.js';
  import { issueTitle, issueTone, type IssueCount } from './shell.js';

  // The nav bar at the top of every page: the logo, the tabs and Settings. A browser tab (`counts`) also
  // shows the counts, the Data root and the agent link; the App window has them in the StatusBar.
  // `children` is what the page says under it (the notices).
  interface Props {
    counts: boolean;
    current: ViewName;
    root: string;
    issues: IssueCount;
    queued: number | null;
    /** The errors of the Log since its view was last opened. */
    logErrors: number;
    link: LinkState;
    go: (view: ViewName | 'Add papers') => void;
    onpause: () => Promise<void>;
    onresume: () => Promise<void>;
    children?: Snippet;
    /** The height of the bar in pixels, for what stays under it. */
    height?: number;
  }
  let { counts, current, root, issues, queued, logErrors, link, go, onpause, onresume, children, height = $bindable(0) }: Props = $props();
  let tone = $derived(issueTone(issues));

  const tab = 'inline-flex items-center gap-2 whitespace-nowrap rounded-lg px-2.5 py-1.5 text-sm font-medium transition-colors';
  const on = 'bg-slate-900 text-white dark:bg-slate-100 dark:text-slate-900';
  const off = 'text-slate-600 hover:bg-slate-100 dark:text-slate-300 dark:hover:bg-slate-800';
  // The plain tabs (Issues, Tasks and Add papers are below).
  const plain: { view: ViewName; title: string }[] = [
    { view: 'Library', title: '' },
    { view: 'Tags', title: 'the tag list: describe, add, rename, remove' },
    { view: 'References', title: 'the works you cite that have no paper in the base: add, edit, remove' },
    { view: 'Authors', title: 'the authors of the base, with their papers' },
    { view: 'Semantic', title: 'search the base by meaning, and find related papers' },
    { view: 'Maintenance', title: 'check, rebuild, update the Vector cache and the template files' },
  ];
</script>

<header bind:offsetHeight={height} class="sticky top-0 z-10 border-b border-slate-200 bg-white/85 backdrop-blur dark:border-slate-800 dark:bg-slate-950/85">
  <div class="mx-auto flex max-w-[110rem] items-center gap-3 px-4 py-3">
    <button
      class="flex shrink-0 items-center gap-2 rounded-lg"
      aria-label="Merlit: back to the Library"
      title="Back to the Library"
      onclick={() => { go('Library'); }}>
      <img src="/merlit-icon.svg" alt="" class="size-8" />
      <strong class="font-serif text-lg tracking-wide text-indigo-600 dark:text-amber-300">Merlit</strong>
    </button>
    <nav class="flex min-w-0 flex-1 flex-wrap items-center gap-1">
      {#each plain.slice(0, 1) as t (t.view)}
        <button class="{tab} {current === t.view ? on : off}" onclick={() => { go(t.view); }}>{t.view}</button>
      {/each}
      <button
        class="{tab} {current === 'Issues' ? 'ring-2 ring-offset-1 dark:ring-offset-slate-950' : ''} {!counts
          ? current === 'Issues' ? on : off
          : tone === 'unknown'
          ? off
          : tone === 'error'
            ? 'bg-rose-600 text-white hover:bg-rose-500 ring-rose-600'
            : 'bg-emerald-600 text-white hover:bg-emerald-500 ring-emerald-600'}"
        title={counts ? issueTitle(issues) : ''}
        onclick={() => { go('Issues'); }}>Issues{counts ? ` (${String(issues?.open ?? '?')})` : ''}</button>
      <button
        class="{tab} {current === 'Tasks' ? on : off}"
        title={counts ? 'tasks waiting to run (queued)' : ''}
        onclick={() => { go('Tasks'); }}>
        Tasks
        {#if counts}<span
          class="rounded-full px-1.5 text-xs {queued
            ? 'bg-amber-400 text-amber-950'
            : current === 'Tasks'
              ? 'bg-white/20 dark:bg-slate-900/20'
              : 'bg-slate-200 text-slate-600 dark:bg-slate-700 dark:text-slate-300'}">{queued ?? '?'}</span>{/if}
      </button>
      {#each plain.slice(1) as t (t.view)}
        <button class="{tab} {current === t.view ? on : off}" title={t.title} onclick={() => { go(t.view); }}>{t.view}</button>
      {/each}
      <button
        class="{tab} {current === 'Log' ? on : off}"
        title="what was asked of the server and how it went"
        onclick={() => { go('Log'); }}>
        Log
        {#if logErrors > 0}<span class="rounded-full bg-rose-600 px-1.5 text-xs text-white" title="{logErrors} new error(s)">{logErrors}</span>{/if}
      </button>
      <button
        class="{tab} {off}"
        title="scan, upload and ingest PDFs (Library panel)"
        onclick={() => { go('Add papers'); }}>Add papers</button>
    </nav>
    {#if counts}
      <div class="shrink-0"><LinkBadge {link} {onpause} {onresume} /></div>
      <small class="hidden min-w-0 max-w-[16rem] truncate font-mono 2xl:block" title={root}>{root}</small>
    {/if}
    <button
      class="grid size-9 shrink-0 place-items-center rounded-lg {current === 'Settings' ? on : 'text-slate-500 hover:bg-slate-100 dark:text-slate-400 dark:hover:bg-slate-800'}"
      title="Settings"
      aria-label="Settings"
      onclick={() => { go('Settings'); }}>
      <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" class="size-5">
          <path stroke-linecap="round" stroke-linejoin="round" d="M10.343 3.94c.09-.542.56-.94 1.11-.94h1.093c.55 0 1.02.398 1.11.94l.149.894c.07.424.384.764.78.93.398.164.855.142 1.205-.108l.737-.527a1.125 1.125 0 0 1 1.45.12l.773.774c.39.389.44 1.002.12 1.45l-.527.737c-.25.35-.272.806-.107 1.204.165.397.505.71.93.78l.893.15c.543.09.94.559.94 1.109v1.094c0 .55-.397 1.02-.94 1.11l-.894.149c-.424.07-.764.383-.929.78-.165.398-.143.854.107 1.204l.527.738c.32.447.269 1.06-.12 1.45l-.774.773a1.125 1.125 0 0 1-1.449.12l-.738-.527c-.35-.25-.806-.272-1.203-.107-.398.165-.71.505-.781.929l-.149.894c-.09.542-.56.94-1.11.94h-1.094c-.55 0-1.019-.398-1.11-.94l-.148-.894c-.071-.424-.384-.764-.781-.93-.398-.164-.854-.142-1.204.108l-.738.527c-.447.32-1.06.269-1.45-.12l-.773-.774a1.125 1.125 0 0 1-.12-1.45l.527-.737c.25-.35.272-.806.108-1.204-.165-.397-.506-.71-.93-.78l-.894-.15c-.542-.09-.94-.56-.94-1.109v-1.094c0-.55.398-1.02.94-1.11l.894-.149c.424-.07.765-.383.93-.78.165-.398.143-.854-.108-1.204l-.526-.738a1.125 1.125 0 0 1 .12-1.45l.773-.773a1.125 1.125 0 0 1 1.45-.12l.737.527c.35.25.807.272 1.204.107.397-.165.71-.505.78-.929l.15-.894Z" />
          <path stroke-linecap="round" stroke-linejoin="round" d="M15 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z" />
        </svg>
    </button>
  </div>
  {@render children?.()}
</header>
