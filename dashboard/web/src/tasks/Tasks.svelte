<script lang="ts">
  import { diffLines, fileNote, resultLines } from '../taskResults.js';
  import { errorText } from '../shared/errors.js';
  import type {
    BatchLog,
    BatchReview,
    BatchStarted,
    GeneratedTasks,
    LogTail,
    ReviewDiff,
    ReviewSettled,
    SelectionSaved,
    Task,
    TaskListing,
  } from '../generated/api.js';
  import type { Check, TasksControls, Views } from '../screen/index.js';

  // views: the registry of the agent's screen commands (src/screen; desktop only).
  interface Props {
    onchange?: () => unknown;
    views?: Views | null;
  }
  let { onchange = () => {}, views = null }: Props = $props();

  let tasks = $state<Task[]>([]);
  let errors = $state<TaskListing['errors']>([]);
  let lock = $state<TaskListing['lock']>(null);
  let selection = $state<string[]>([]); // task names, saved on the server at every tick
  let loading = $state(true);
  let failure = $state('');
  let saveError = $state('');
  let starting = $state(false);
  let startError = $state('');
  let started = $state<BatchStarted | null>(null);
  // A number input: null while it is empty.
  let ocrCap = $state<number | null>(0);
  let log = $state<LogTail | null>(null);
  let logFailure = $state('');
  // Bound to the log's <pre>; read only after a load, outside any effect.
  let logBox = $state<HTMLPreElement>();
  let making = $state(false);
  let makeLines = $state<string[]>([]);
  let makeError = $state('');
  // Batch review: the Change sets a batch left, the files opened (by date, task and path) and what settling said.
  let review = $state<BatchReview>({ batches: [], errors: [] });
  let reviewFailure = $state('');
  let opened = $state<Record<string, ReviewDiff | string>>({}); // a diff, or 'loading', or the error
  let settling = $state(false);
  let settleMessage = $state('');
  let settleError = $state('');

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

  // The saves of the Selection started and still on their way: a list asked for around one may
  // hold the Selection from before it, so that one is not taken.
  let saves = 0;
  let unanswered = 0;

  async function load() {
    const sent = saves;
    const during = unanswered > 0;
    try {
      const d = await api<TaskListing>('/api/tasks');
      tasks = d.tasks;
      errors = d.errors;
      lock = d.lock;
      if (!during && saves === sent) selection = d.selection;
      failure = '';
    } catch (e) {
      failure = errorText(e);
    } finally {
      loading = false;
    }
  }

  async function saveSelection(next: string[]) {
    const before = selection;
    selection = next;
    saveError = '';
    saves++;
    unanswered++;
    try {
      const d = await api<SelectionSaved>('/api/tasks/selection', {
        method: 'PUT',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ tasks: next }),
      });
      selection = d.selection;
    } catch (e) {
      selection = before;
      saveError = errorText(e);
    } finally {
      unanswered--;
    }
  }

  function toggle(name: string) {
    void saveSelection(selection.includes(name) ? selection.filter((n) => n !== name) : [...selection, name]);
  }

  async function makeFromIssues() {
    making = true;
    makeError = '';
    makeLines = [];
    try {
      const d = await api<GeneratedTasks>('/api/tasks/from-issues', { method: 'POST' });
      makeLines = resultLines(d.results);
      await load();
      onchange();
    } catch (e) {
      makeError = errorText(e);
    } finally {
      making = false;
    }
  }

  async function start() {
    starting = true;
    startError = '';
    started = null;
    try {
      started = await api<BatchStarted>('/api/tasks/start', {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ ocr_cap: Number(ocrCap) || 0 }),
      });
      await Promise.all([load(), loadLog(), loadReview()]);
      onchange();
    } catch (e) {
      startError = errorText(e);
    } finally {
      starting = false;
    }
  }

  async function loadLog() {
    try {
      const d = await api<BatchLog>('/api/tasks/log');
      const grew = !log || !d.log || d.log.text !== log.text;
      log = d.log;
      logFailure = '';
      if (grew && logBox) {
        // keep the newest lines in view
        queueMicrotask(() => {
          if (logBox) logBox.scrollTop = logBox.scrollHeight;
        });
      }
    } catch (e) {
      logFailure = errorText(e);
    }
  }

  async function loadReview() {
    try {
      review = await api<BatchReview>('/api/tasks/review');
      reviewFailure = '';
    } catch (e) {
      reviewFailure = errorText(e);
    }
  }

  const fileKey = (date: string, task: string, path: string) => `${date}\n${task}\n${path}`;

  // Open or close one file of a Change set: its two sides come from the server when it is first opened.
  async function toggleFile(date: string, task: string, path: string) {
    const key = fileKey(date, task, path);
    if (key in opened) {
      opened = Object.fromEntries(Object.entries(opened).filter(([k]) => k !== key));
      return;
    }
    opened = { ...opened, [key]: 'loading' };
    try {
      const q = new URLSearchParams({ date, task, path });
      opened = { ...opened, [key]: await api<ReviewDiff>('/api/tasks/review/file?' + q.toString()) };
    } catch (e) {
      opened = { ...opened, [key]: errorText(e) };
    }
  }

  // Accept or reject the named tasks of a batch, or all of its Change sets: the CLI's own code runs.
  async function settle(verb: 'accept' | 'reject', date: string, names: string[]) {
    settling = true;
    settleError = '';
    settleMessage = '';
    try {
      const d = await api<ReviewSettled>('/api/tasks/review/' + verb, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ date, tasks: names }),
      });
      settleMessage = d.message;
      opened = {};
      await Promise.all([load(), loadReview()]);
      onchange();
    } catch (e) {
      settleError = errorText(e);
    } finally {
      settling = false;
    }
  }

  let firstLoad: Promise<void> | undefined;
  const controls: TasksControls & { state(): Record<string, never> } = {
    ready: () => firstLoad as Promise<void>,
    state: () => ({}),
    // The button's own function; it does nothing while one runs, as the button is then disabled.
    makeFromIssues: () => (making ? Promise.resolve() : makeFromIssues()),
    // The Selection is saved at every tick; nothing here waits to be saved.
    async refresh(check: Check) {
      check();
      await Promise.all([load(), loadLog(), loadReview()]);
      if (failure) throw new Error('cannot load the tasks: ' + failure);
    },
  };
  $effect(() => views?.register('tasks', controls));

  $effect(() => {
    firstLoad = load();
    void loadLog();
    void loadReview();
    fetch('/api/settings')
      .then((r) => (r.ok ? (r.json() as Promise<{ settings: { default_ocr_cap?: number | null } }>) : null))
      .then((d) => d && d.settings.default_ocr_cap != null && (ocrCap = d.settings.default_ocr_cap))
      .catch(() => {});
    const timer = setInterval(() => {
      void loadLog();
      void loadReview();
    }, 2000);
    return () => {
      clearInterval(timer);
    };
  });

  // The status of a task being run is written in the batch's Staging copy, not in the Data root.
  const isRunning = (t: Task) => t.status === 'running' || t.batch_running.length > 0;

  let chosen = $derived(tasks.filter((t) => selection.includes(t.name)));
  let ocrPages = $derived(chosen.reduce((n, t) => n + (t.ocr_pages ?? 0), 0));
</script>

{#if loading}
  <p>Loading...</p>
{:else if failure}
  <p class="err">Cannot load tasks: {failure}</p>
{:else}
  <div class="layout">
    <section class="card p-4">
      {#if lock}
        <p class="warn">
          The Data root is locked by {lock.machine}: a {lock.kind} run started {lock.started}.
          Start is refused while that run is live; a lock left by a dead run of this machine is taken over (<code>merlit tasks unlock --force</code> for another machine's lock whose run is gone).
        </p>
      {/if}
      {#if errors.length}
        <div class="err">
          <strong>{errors.length} task file(s) could not be read:</strong>
          <ul>{#each errors as e, i (i)}<li><code>{e.name}</code>: {e.error}</li>{/each}</ul>
        </div>
      {/if}
      <table>
        <thead>
          <tr><th></th><th>Task</th><th>Status</th><th>Paper</th><th>OCR pages</th></tr>
        </thead>
        <tbody>
          {#each tasks as t (t.name)}
            <tr class:picked={selection.includes(t.name)}>
              <td>
                <input
                  type="checkbox"
                  checked={selection.includes(t.name)}
                  disabled={isRunning(t) && !selection.includes(t.name)}
                  title={isRunning(t) ? 'running: cannot be queued again (untick it to start the others)' : ''}
                  onchange={() => { toggle(t.name); }}
                />
              </td>
              <td><code>{t.name}</code></td>
              <td>
                <span class="badge {t.status}">{t.status || '?'}</span>
                {#if t.batch_running.length}
                  <span class="badge running" title="the task file in the batch's Staging copy says running">
                    running in {t.batch_running.join(', ')}
                  </span>
                {/if}
              </td>
              <td>{t.paper}</td>
              <td class="num">{t.ocr_pages ?? '?'}</td>
            </tr>
          {:else}
            <tr><td colspan="5"><small>No task in tasks/.</small></td></tr>
          {/each}
        </tbody>
      </table>
      <div class="start">
        <button class="btn" disabled={making} onclick={makeFromIssues}>Tasks from decided issues</button>
        <small>Makes a task for each decided issue that has none, and adds them to the selection.</small>
      </div>
      {#if makeError}<p class="err">{makeError}</p>{/if}
      {#each makeLines as line, i (i)}<p class="ok">{line}</p>{/each}
      {#if saveError}<p class="err">Cannot save the selection: {saveError}</p>{/if}

      <div class="start">
        <button class="btn btn-primary" disabled={starting || !selection.length} onclick={start}>
          Start {selection.length} task{selection.length === 1 ? '' : 's'}
        </button>
        <label>OCR page cap
          <input type="number" min="0" step="1" bind:value={ocrCap} />
        </label>
        <small>
          Sets the selected tasks to queued in the Data root, then runs the batch launcher in the background. It works in a
          Staging copy: what each task changed is listed under Batch review, for you to accept or reject.
          {#if ocrPages > (ocrCap as number)}
            Selected tasks declare {ocrPages} OCR pages: the launcher skips those that do not fit the cap (0 spends no Mistral credits).
          {/if}
        </small>
      </div>
      {#if startError}<p class="err">Start refused: {startError}</p>{/if}
      {#if started}
        <p class="ok">
          Started {started.tasks.length} task(s).
          The batch keeps running if this server stops; its log is <code>{started.log}</code>.
        </p>
        {#each started.warnings as w, i (i)}<p class="warn">Warning: {w}</p>{/each}
      {/if}
    </section>


    <section class="card p-4">
      <h2>Batch log</h2>
      {#if logFailure}<p class="err">Cannot read the log: {logFailure}</p>{/if}
      {#if !log}
        <p><small>No batch was started from the dashboard yet.</small></p>
      {:else}
        <small><code>{log.file}</code>{log.truncated ? ' (start cut off)' : ''}</small>
        <pre class="log" bind:this={logBox}>{log.text || '(empty so far)'}</pre>
      {/if}
    </section>

    <section class="card p-4 review">
      <h2>Batch review</h2>
      <small>
        What each task of a batch changed, kept apart from the Data root until you accept it. Accepting refuses a file that
        changed in the Data root since the batch started.
      </small>
      {#if reviewFailure}<p class="err">Cannot read the Change sets: {reviewFailure}</p>{/if}
      {#each review.errors as e, i (i)}<p class="err">{e}</p>{/each}
      {#if settleError}<p class="err">{settleError}</p>{/if}
      {#if settleMessage}<p class="ok">{settleMessage}</p>{/if}
      {#each review.batches as b (b.date)}
        <h3>Batch {b.date}</h3>
        <div class="start">
          <button class="btn btn-primary" disabled={settling} onclick={() => settle('accept', b.date, [])}>Accept all</button>
          <button class="btn" disabled={settling} onclick={() => settle('reject', b.date, [])}>Reject all</button>
        </div>
        {#each b.tasks as t (t.task)}
          <div class="change-set">
            <div class="start">
              <code>{t.task}</code>
              <span class="badge {t.status}">{t.status}</span>
              <small>{t.files.length} file(s){t.note ? ': ' + t.note : ''}</small>
              <button
                class="btn"
                disabled={settling || t.status !== 'done'}
                title={t.status === 'done' ? '' : 'a failed task is kept by Accept all (its issue), not by itself'}
                onclick={() => settle('accept', b.date, [t.task])}>Accept</button>
              <button class="btn" disabled={settling} onclick={() => settle('reject', b.date, [t.task])}>Reject</button>
            </div>
            <ul class="files">
              {#each t.files as f (f.path)}
                {@const key = fileKey(b.date, t.task, f.path)}
                <li>
                  <button class="link" onclick={() => toggleFile(b.date, t.task, f.path)}><code>{f.path}</code></button>
                  <small>{fileNote(f)}</small>
                  {#if key in opened}
                    {@const d = opened[key]}
                    {#if d === 'loading'}
                      <p><small>Loading...</small></p>
                    {:else if typeof d === 'string'}
                      <p class="err">{d}</p>
                    {:else if d.binary}
                      <p><small>Not shown as text (binary, or too large).</small></p>
                    {:else}
                      <pre class="diff">{#each diffLines(d.before, d.after) as l, i (i)}<span class="line {l.kind}">{l.kind === 'add' ? '+' : l.kind === 'del' ? '-' : ' '} {l.text}</span>{/each}</pre>
                    {/if}
                  {/if}
                </li>
              {/each}
            </ul>
          </div>
        {/each}
      {:else}
        <p><small>No Change set is waiting: a batch leaves one per task, deleted once accepted or rejected.</small></p>
      {/each}
    </section>
  </div>
{/if}

<style>
  .layout { display: grid; grid-template-columns: minmax(0, 1.4fr) minmax(0, 1fr); gap: 1.5rem; align-items: start; }
  td.num { text-align: right; }
  tr.picked { background: var(--color-indigo-50); }
  :global(.dark) tr.picked { background: color-mix(in oklab, var(--color-indigo-400) 15%, transparent); }
  .start { display: flex; flex-wrap: wrap; gap: 0.75rem; align-items: center; margin-top: 1rem; }
  .start input[type='number'] { width: 5rem; }
  .review { grid-column: 1 / -1; }
  .change-set { margin-top: 0.75rem; }
  ul.files { list-style: none; margin: 0.25rem 0 0; padding-left: 1rem; }
  button.link { background: none; border: none; padding: 0; cursor: pointer; text-align: left; }
  pre.diff { max-height: 24rem; overflow: auto; margin: 0.25rem 0 0.5rem; font-size: 0.8rem; }
  .line { display: block; white-space: pre-wrap; }
  .line.add { background: color-mix(in oklab, var(--color-green-500, #22c55e) 18%, transparent); }
  .line.del { background: color-mix(in oklab, var(--color-red-500, #ef4444) 18%, transparent); }
</style>
