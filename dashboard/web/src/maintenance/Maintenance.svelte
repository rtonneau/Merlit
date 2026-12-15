<script lang="ts">
  // Run the check, the rebuild, the Vector cache update and the template update. They run in the
  // server, so they go on when this view is left; the state is read again on return and while one runs.
  // An error of the check that names a paper opens it in the Library (`onopen`).
  import { errorText } from '../shared/errors.js';
  import type { MaintenanceState } from '../generated/api.js';
  import type { Check, MaintenanceControls, Views } from '../screen/index.js';
  import { failureText } from '../semantic/semantic.js';
  import { COMMANDS, INFO, POLL_MS, groupErrors, running, startUrl, statusLine, summary, type CommandName } from './maintenance.js';

  interface Props {
    onopen?: (folder: string) => void;
    views?: Views | null;
  }
  let { onopen = () => {}, views = null }: Props = $props();

  let snap = $state<MaintenanceState | null>(null);
  let failure = $state(''); // the state could not be read
  let refused = $state(''); // the last start was refused: kept until the next start
  let asking = $state<CommandName | null>(null); // the command awaiting confirmation
  let starting = $state(false);

  async function load() {
    try {
      const r = await fetch('/api/maintenance');
      if (!r.ok) throw new Error(await failureText(r));
      snap = (await r.json()) as MaintenanceState;
      failure = '';
    } catch (e) {
      failure = errorText(e);
    }
  }

  async function start(c: CommandName) {
    asking = null;
    refused = '';
    starting = true;
    try {
      const r = await fetch(startUrl(c), { method: 'POST' });
      if (!r.ok) refused = await failureText(r);
    } catch (e) {
      refused = errorText(e);
    } finally {
      starting = false;
    }
    await load();
  }

  function run(c: CommandName) {
    if (INFO[c].ask) asking = c;
    else void start(c);
  }

  const firstLoad = load();
  let busy = $derived(running(snap));
  $effect(() => {
    if (!busy) return;
    const timer = setInterval(() => { void load(); }, POLL_MS);
    return () => { clearInterval(timer); };
  });

  const controls: MaintenanceControls & { state(): Record<string, never> } = {
    ready: () => firstLoad,
    state: () => ({}),
    // The Run button: it is disabled while a command runs, so the menu is told why instead.
    run(c) {
      const other = running(snap);
      if (other) refused = `The ${INFO[other].title.toLowerCase()} command is running: wait for it to end.`;
      else if (!starting) run(c);
    },
    async refresh(check: Check) {
      check();
      await load();
    },
  };
  $effect(() => views?.register('maintenance', controls));
</script>

<p class="mb-4 text-sm text-slate-600 dark:text-slate-300">
  One command runs at a time, in the server: it goes on if you leave this view.
</p>

{#each [refused, failure].filter(Boolean) as text, i (i)}
  <p class="err mb-3" role="alert">{text}</p>
{/each}

{#if !snap}
  {#if !failure}<p>Loading...</p>{/if}
{:else}
  <div class="grid gap-4">
    {#each COMMANDS as c (c)}
      {@const st = snap[c]}
      <section class="rounded-lg border border-slate-200 p-4 dark:border-slate-800" aria-label={INFO[c].title}>
        <div class="flex flex-wrap items-center gap-3">
          <h2 class="m-0 text-base font-semibold">{INFO[c].title}</h2>
          <button class="btn" disabled={starting || busy !== null} onclick={() => { run(c); }}>Run</button>
        </div>
        <p class="mt-1 text-sm text-slate-600 dark:text-slate-300">{INFO[c].what}</p>
        {#if asking === c}
          <div class="mt-2 rounded bg-amber-50 p-3 dark:bg-amber-950/30" role="alertdialog" aria-label="Confirm {INFO[c].title}">
            <p class="font-medium">{INFO[c].ask}</p>
            <div class="mt-2 flex gap-2">
              <button class="btn btn-primary" onclick={() => { void start(c); }}>Run {INFO[c].title.toLowerCase()}</button>
              <button class="btn" onclick={() => (asking = null)}>Cancel</button>
            </div>
          </div>
        {/if}
        <p class="mt-2 text-sm" class:err={st.state === 'failed'}>{statusLine(st)}</p>
        {#if st.result}
          {@const r = st.result}
          <p class="text-sm">{summary(r)}</p>
          {#if r.kind === 'check'}
            {#each groupErrors(r.errors) as g (g.paper ?? '')}
              <div class="mt-2 text-sm">
                {#if g.paper}
                  <button class="cursor-pointer font-mono underline" onclick={() => { onopen(g.paper as string); }}>{g.paper}</button>
                {:else}
                  <span class="font-medium">Not about one paper</span>
                {/if}
                <ul class="err">
                  {#each g.errors as e, i (i)}<li>{e.message}</li>{/each}
                </ul>
              </div>
            {/each}
            {#if r.warnings.length}
              <p class="mt-2 text-sm font-medium">Warnings</p>
              <ul class="text-sm text-amber-700 dark:text-amber-400">
                {#each r.warnings as w, i (i)}<li>{w}</li>{/each}
              </ul>
            {/if}
          {:else if r.kind === 'rebuild'}
            <ul class="text-sm">
              {#each r.files as f (f.file)}
                <li class:err={f.error}><code>{f.file}</code>{f.error ? `: ${f.error}` : ''}</li>
              {/each}
            </ul>
          {:else if r.kind === 'templates' && r.lines.length}
            <ul class="text-sm">
              {#each r.lines as l, i (i)}<li><code>{l}</code></li>{/each}
            </ul>
          {/if}
        {/if}
      </section>
    {/each}
  </div>
{/if}
