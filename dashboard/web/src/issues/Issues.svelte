<script lang="ts">
  import { tick } from 'svelte';
  import PdfPage from '../shared/PdfPage.svelte';
  import { readOnly } from '../mode.js';
  import { isDecided, resultLines, type TaskResult } from '../taskResults.js';
  import { errorText } from '../shared/errors.js';
  import type { Check, IssuesControls, IssuesList, Views } from '../screen/index.js';

  // views: the registry of the agent's screen commands (src/screen; desktop only).
  interface Props {
    onchange?: () => unknown;
    views?: Views | null;
  }
  let { onchange = () => {}, views = null }: Props = $props();

  /** An issue of the list (src/issues.rs). */
  interface Issue {
    id: string;
    status: string;
    severity: string;
    title: string;
    paper: string;
    raised_by?: string | null;
    task?: { name: string; status: string } | null;
    body: string;
    decision?: string | null;
  }

  /** `GET /api/issues/<id>`: the issue and the text it cites. */
  interface IssueDetail {
    issue: Issue;
    context: {
      folder?: string | null;
      page: number;
      page_cited?: number | null;
      passage_found: boolean;
      lite_file?: string | null;
      passage: string;
    };
  }

  /** `GET /api/issues`: what the view reads of it. */
  type IssueList = IssuesList & { issues: Issue[] };

  let issues = $state<Issue[]>([]);
  let errors = $state<IssuesList['errors']>([]);
  let loading = $state(true);
  let failure = $state('');
  let status = $state('open');
  let selected = $state<string | null>(null); // issue id
  let detail = $state<IssueDetail | null>(null); // { issue, context }
  let detailFailure = $state('');
  let ruling = $state('');
  let saving = $state(false);
  let saveError = $state('');
  let acting = $state(false);
  let actionLines = $state<string[]>([]);
  let actionError = $state('');

  async function api<T>(url: string, opts?: RequestInit): Promise<T> {
    const r = await fetch(url, opts);
    let data: unknown = null;
    try {
      data = await r.json();
    } catch {
      // not JSON: the HTTP status says what went wrong
    }
    const body = data as { error?: string } | null;
    if (!r.ok) throw new Error((body && body.error) || 'HTTP ' + String(r.status));
    return data as T;
  }

  async function loadList() {
    try {
      const d = await api<IssueList>('/api/issues');
      issues = d.issues;
      errors = d.errors;
    } catch (e) {
      failure = errorText(e);
    } finally {
      loading = false;
    }
  }

  let firstLoad: Promise<void> | undefined;
  $effect(() => {
    firstLoad = loadList();
  });

  let detailLoad: Promise<void> | undefined; // ends when the selected issue has loaded, or failed to
  $effect(() => {
    const id = selected;
    detail = null;
    detailFailure = '';
    ruling = '';
    saveError = '';
    actionLines = [];
    actionError = '';
    if (!id) return;
    detailLoad = api<IssueDetail>('/api/issues/' + encodeURIComponent(id))
      .then((d) => {
        if (selected === id) detail = d;
      })
      .catch((e: unknown) => {
        if (selected === id) detailFailure = errorText(e);
      });
  });

  function takeList(d: IssuesList) {
    // The server's issues carry every field above (src/issues.rs).
    issues = (d as IssueList).issues;
    errors = d.errors;
    failure = '';
    loading = false;
  }

  const controls: IssuesControls = {
    ready: () => firstLoad as Promise<void>,
    state: () => ({ issue: selected }),
    unsaved: () => (selected && ruling.trim() ? `the ruling box of issue ${selected} has unsaved text` : null),
    // `check` is the command's: it guards the second load of an issue that had failed to load.
    async open(id, list, check) {
      takeList(list);
      // So that the list shows the issue.
      if (status && list.issues.find((i) => i.id === id)?.status !== status) status = '';
      if (selected !== id) selected = id;
      else if (detailFailure) await controls.refresh(check);
      await tick(); // the effect above starts to load it
      await detailLoad;
      if (selected === id && detailFailure) throw new Error('cannot load the issue: ' + detailFailure);
    },
    // Loads the list and the selected issue again; the ruling box keeps its text.
    async refresh(check: Check) {
      const id = selected;
      const [list, fresh] = await Promise.all([
        api<IssueList>('/api/issues'),
        id ? api<IssueDetail>('/api/issues/' + encodeURIComponent(id)).catch((e: unknown) => ({ error: errorText(e) })) : null,
      ]);
      check();
      const current = id && selected === id;
      // `fresh` is there whenever `current` is: both need an issue selected.
      const got = fresh as (IssueDetail & { error?: undefined }) | { error: string };
      // The box is there only for an open issue without a decision.
      if (current && ruling.trim() && (got.error || (got as IssueDetail).issue.decision || (got as IssueDetail).issue.status !== 'open')) {
        const why = `the ruling box of issue ${id} has unsaved text, and the issue can no longer take it`;
        throw Object.assign(new Error('it would discard unsaved input: ' + why), { refused: true });
      }
      takeList(list);
      if (!current) return;
      detailFailure = got.error ?? '';
      detail = got.error ? null : (got as IssueDetail);
    },
  };
  $effect(() => views?.register('issues', controls));

  let shown = $derived(issues.filter((i) => !status || i.status === status));
  let counts = $derived<Record<string, number>>(
    Object.fromEntries(['open', 'decided', 'done'].map((s) => [s, issues.filter((i) => i.status === s).length]))
  );

  async function save() {
    saving = true;
    saveError = '';
    try {
      // Save shows while an issue is selected.
      const d = await api<{ issue: Issue }>('/api/issues/' + encodeURIComponent(selected as string) + '/ruling', {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ text: ruling }),
      });
      detail = { ...(detail as IssueDetail), issue: d.issue };
      issues = issues.map((i) => (i.id === d.issue.id ? d.issue : i));
      ruling = '';
      onchange();
    } catch (e) {
      saveError = errorText(e);
    } finally {
      saving = false;
    }
  }

  async function act(kind: string) {
    // The buttons show while an issue is selected.
    const id = selected as string;
    acting = true;
    actionError = '';
    actionLines = [];
    try {
      const d = await api<{ results?: TaskResult[] | null }>('/api/issues/' + encodeURIComponent(id) + '/' + kind, { method: 'POST' });
      if (kind === 'task') actionLines = resultLines(d.results);
      const [fresh] = await Promise.all([api<IssueDetail>('/api/issues/' + encodeURIComponent(id)), loadList()]);
      if (selected === id) detail = fresh;
      onchange();
    } catch (e) {
      actionError = errorText(e);
    } finally {
      acting = false;
    }
  }
</script>

{#if loading}
  <p>Loading...</p>
{:else if failure}
  <p class="err">Cannot load issues: {failure}</p>
{:else}
  <!-- Read-only (Mobile Dashboard): one column below md, the list or the selected issue. -->
  <div class="layout" class:ro={readOnly}>
    <aside class="card p-3 {readOnly && selected ? 'max-md:hidden' : ''}">
      <div class="filters mb-3">
        <label>Status
          <select bind:value={status}>
            <option value="">all</option>
            {#each ['open', 'decided', 'done'] as s, i (i)}<option value={s}>{s} ({counts[s]})</option>{/each}
          </select>
        </label>
      </div>
      {#if errors.length}
        <div class="err">
          <strong>{errors.length} issue file(s) could not be read:</strong>
          <ul>{#each errors as e, i (i)}<li><code>{e.id}</code>: {e.error}</li>{/each}</ul>
        </div>
      {/if}
      <ul class="queue">
        {#each shown as i (i.id)}
          <li>
            <button class:sel={selected === i.id} onclick={() => (selected = i.id)}>
              <span class="flex gap-1"><span class="badge {i.status}">{i.status}</span><span class="badge {i.severity}">{i.severity}</span></span>
              <span class="font-medium text-slate-800 dark:text-slate-100">{i.title}</span>
              <small>{i.paper}</small>
            </button>
          </li>
        {:else}
          <li><small>No {status || ''} issue.</small></li>
        {/each}
      </ul>
    </aside>

    <section class="card {readOnly ? 'min-w-0 p-3 sm:p-5' : 'p-5'} {readOnly && !selected ? 'max-md:hidden' : ''}">
      {#if readOnly && selected}
        <button class="btn mb-3 md:hidden" onclick={() => (selected = null)}>← Issues</button>
      {/if}
      {#if !selected}
        <p>Select an issue.</p>
      {:else if detailFailure}
        <p class="err">Cannot load the issue: {detailFailure}</p>
      {:else if !detail}
        <p>Loading...</p>
      {:else}
        {@const issue = detail.issue}
        {@const ctx = detail.context}
        <h2>{issue.title}</h2>
        <p>
          <span class="badge {issue.status}">{issue.status}</span>
          <span class="badge {issue.severity}">{issue.severity}</span>
          paper <code>{issue.paper}</code>
          {#if issue.raised_by}raised by <code>{issue.raised_by}</code>{/if}
          {#if issue.task}task <code>{issue.task.name}</code> <span class="badge {issue.task.status}">{issue.task.status}</span>{/if}
        </p>
        {#if !readOnly && isDecided(issue)}
          <div class="mb-3">
            {#if !issue.task}
              <button class="btn btn-primary" disabled={acting} onclick={() => act('task')}>Make task</button>
            {/if}
            <button class="btn" disabled={acting} onclick={() => act('done')}>Mark done</button>
            {#each actionLines as line, i (i)}<p class="ok">{line}</p>{/each}
            {#if actionError}<p class="err">{actionError}</p>{/if}
          </div>
        {/if}
        <pre class="text">{issue.body}</pre>

        {#if issue.decision}
          <h3>Decision</h3>
          <pre class="text decision">{issue.decision}</pre>
        {:else if issue.status === 'open' && !readOnly}
          <h3>Ruling</h3>
          <textarea rows="4" bind:value={ruling} placeholder="Your ruling on this issue"></textarea>
          <div>
            <button class="btn btn-primary" disabled={saving || !ruling.trim()} onclick={save}>Save ruling</button>
            <small>Sets the issue to decided and appends a Decision section. Nothing is committed.</small>
          </div>
          {#if saveError}<p class="err">{saveError}</p>{/if}
        {/if}

        <div class="split" class:ro={readOnly}>
          <div>
            <h3>Text, PDF p. {ctx.page}</h3>
            {#if ctx.page_cited && !ctx.passage_found}
              <p class="warn">The issue cites PDF p. {ctx.page_cited}, which has no marker in the text. Showing the start of the text.</p>
            {:else if !ctx.page_cited}
              <p class="warn">The issue cites no page. Showing the start of the text.</p>
            {/if}
            {#if ctx.folder}
              <small>{ctx.lite_file ?? 'no .lite.md in this paper'}</small>
              <pre class="text">{ctx.passage}</pre>
            {:else}
              <p class="err">The paper <code>{issue.paper}</code> is not in papers/.</p>
            {/if}
          </div>
          {#if !readOnly}
          <div>
            <h3>PDF</h3>
            {#if ctx.folder}
              <PdfPage folder={ctx.folder} page={ctx.page} />
            {:else}
              <p>No PDF: the paper is unknown.</p>
            {/if}
          </div>
          {/if}
        </div>
      {/if}
    </section>
  </div>
{/if}

<style>
  .layout { display: grid; grid-template-columns: 22rem minmax(0, 1fr); gap: 1.5rem; align-items: start; }
  ul.queue { list-style: none; padding: 0; margin: 0; display: flex; flex-direction: column; gap: 0.4rem; }
  ul.queue button { width: 100%; text-align: left; padding: 0.6rem 0.75rem; border: 1px solid var(--color-slate-200); border-radius: 0.6rem; background: white; display: flex; flex-direction: column; gap: 0.25rem; }
  ul.queue button:hover { border-color: var(--color-slate-300); background: var(--color-slate-50); }
  ul.queue button.sel { border-color: var(--color-indigo-500); background: var(--color-indigo-50); }
  :global(.dark) ul.queue button { border-color: var(--color-slate-700); background: var(--color-slate-900); }
  :global(.dark) ul.queue button:hover { border-color: var(--color-slate-600); background: var(--color-slate-800); }
  :global(.dark) ul.queue button.sel { border-color: var(--color-indigo-400); background: color-mix(in oklab, var(--color-indigo-400) 15%, transparent); }
  ul.queue small { display: block; overflow-wrap: anywhere; }
  pre.decision { background: var(--color-sky-50); }
  :global(.dark) pre.decision { background: color-mix(in oklab, var(--color-sky-400) 12%, transparent); }
  textarea { width: 100%; box-sizing: border-box; }
  .split { display: grid; grid-template-columns: 1fr 1fr; gap: 1rem; align-items: start; }
  .split.ro { grid-template-columns: minmax(0, 1fr); }
  @media (max-width: 767.98px) {
    .layout.ro { grid-template-columns: minmax(0, 1fr); }
  }
</style>
