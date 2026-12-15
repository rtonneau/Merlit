<script lang="ts">
  import { LinkBadge } from '../shared/index.js';
  import type { LinkState } from '../link/index.js';
  import type { ViewName } from '../screen/index.js';
  import { issueTitle, issueTone, type IssueCount } from './shell.js';

  // The App window's bar at the bottom: the Data root, the counts (a click opens the view) and the agent link.
  interface Props {
    current: ViewName;
    root: string;
    issues: IssueCount;
    queued: number | null;
    link: LinkState;
    go: (view: ViewName) => void;
    onpause: () => Promise<void>;
    onresume: () => Promise<void>;
  }
  let { current, root, issues, queued, link, go, onpause, onresume }: Props = $props();
  let tone = $derived(issueTone(issues));
  const item = 'rounded-md px-2 py-0.5 text-xs font-medium whitespace-nowrap';
</script>

<footer class="sticky bottom-0 z-10 flex flex-wrap items-center gap-x-3 gap-y-1 border-t border-slate-200 bg-white/95 px-4 py-1 text-xs backdrop-blur dark:border-slate-800 dark:bg-slate-950/95">
  <small class="min-w-0 flex-1 basis-40 truncate font-mono" title={root}>{root}</small>
  <button
    class="{item} {current === 'Issues' ? 'ring-2 ring-offset-1 dark:ring-offset-slate-950' : ''} {tone === 'unknown'
      ? 'text-slate-600 hover:bg-slate-100 dark:text-slate-300 dark:hover:bg-slate-800'
      : tone === 'error'
        ? 'bg-rose-600 text-white hover:bg-rose-500 ring-rose-600'
        : 'bg-emerald-600 text-white hover:bg-emerald-500 ring-emerald-600'}"
    title={issueTitle(issues)}
    onclick={() => { go('Issues'); }}>Issues ({issues?.open ?? '?'})</button>
  <button
    class="{item} {current === 'Tasks' ? 'ring-2 ring-offset-1 ring-slate-500 dark:ring-offset-slate-950' : ''} {queued
      ? 'bg-amber-400 text-amber-950 hover:bg-amber-300'
      : 'bg-slate-200 text-slate-600 hover:bg-slate-300 dark:bg-slate-700 dark:text-slate-300 dark:hover:bg-slate-600'}"
    title="tasks waiting to run (queued)"
    onclick={() => { go('Tasks'); }}>Tasks {queued ?? '?'}</button>
  <LinkBadge {link} {onpause} {onresume} up />
</footer>
