<script>
  import { resultLines } from './taskResults.js';

  // views: the registry of the agent's screen commands (src/screen; desktop only).
  let { onchange = () => {}, views = null } = $props();
  let tasks = $state([]);
  let errors = $state([]);
  let selection = $state([]); // task names, saved on the server at every tick
  let loading = $state(true);
  let failure = $state('');
  let saveError = $state('');
  let starting = $state(false);
  let startError = $state('');
  let started = $state(null);
  let ocrCap = $state(0);
  let log = $state(null); // { file, date, text, size, truncated } or null
  let logFailure = $state('');
  let logBox;
  let making = $state(false);
  let makeLines = $state([]);
  let makeError = $state('');

  async function api(url, opts) {
    const r = await fetch(url, opts);
    let data = null;
    try {
      data = await r.json();
    } catch {}
    if (!r.ok) throw new Error((data && data.error) || 'HTTP ' + r.status);
    return data;
  }

  // The saves of the Selection started and still on their way: a list asked for around one may
  // hold the Selection from before it, so that one is not taken.
  let saves = 0;
  let unanswered = 0;

  async function load() {
    const sent = saves;
    const during = unanswered > 0;
    try {
      const d = await api('/api/tasks');
      tasks = d.tasks;
      errors = d.errors;
      if (!during && saves === sent) selection = d.selection;
      failure = '';
    } catch (e) {
      failure = String(e.message || e);
    } finally {
      loading = false;
    }
  }

  async function saveSelection(next) {
    const before = selection;
    selection = next;
    saveError = '';
    saves++;
    unanswered++;
    try {
      const d = await api('/api/tasks/selection', {
        method: 'PUT',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ tasks: next }),
      });
      selection = d.selection;
    } catch (e) {
      selection = before;
      saveError = String(e.message || e);
    } finally {
      unanswered--;
    }
  }

  function toggle(name) {
    saveSelection(selection.includes(name) ? selection.filter((n) => n !== name) : [...selection, name]);
  }

  async function makeFromIssues() {
    making = true;
    makeError = '';
    makeLines = [];
    try {
      const d = await api('/api/tasks/from-issues', { method: 'POST' });
      makeLines = resultLines(d.results);
      await load();
      onchange();
    } catch (e) {
      makeError = String(e.message || e);
    } finally {
      making = false;
    }
  }

  async function start() {
    starting = true;
    startError = '';
    started = null;
    try {
      started = await api('/api/tasks/start', {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ ocr_cap: Number(ocrCap) || 0 }),
      });
      await Promise.all([load(), loadLog()]);
      onchange();
    } catch (e) {
      startError = String(e.message || e);
    } finally {
      starting = false;
    }
  }

  async function loadLog() {
    try {
      const d = await api('/api/tasks/log');
      const grew = !log || !d.log || d.log.text !== log.text;
      log = d.log;
      logFailure = '';
      if (grew && logBox) {
        // keep the newest lines in view
        queueMicrotask(() => logBox && (logBox.scrollTop = logBox.scrollHeight));
      }
    } catch (e) {
      logFailure = String(e.message || e);
    }
  }

  let firstLoad;
  const controls = {
    ready: () => firstLoad,
    state: () => ({}),
    // The Selection is saved at every tick; nothing here waits to be saved.
    async refresh(check) {
      check();
      await Promise.all([load(), loadLog()]);
      if (failure) throw new Error('cannot load the tasks: ' + failure);
    },
  };
  $effect(() => views?.register('tasks', controls));

  $effect(() => {
    firstLoad = load();
    loadLog();
    fetch('/api/settings')
      .then((r) => (r.ok ? r.json() : null))
      .then((d) => d && d.settings.default_ocr_cap != null && (ocrCap = d.settings.default_ocr_cap))
      .catch(() => {});
    const timer = setInterval(loadLog, 2000);
    return () => clearInterval(timer);
  });

  // The status of a task being run is written in the batch worktree, not in this checkout.
  const isRunning = (t) => t.status === 'running' || t.batch_running.length > 0;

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
      {#if errors.length}
        <div class="err">
          <strong>{errors.length} task file(s) could not be read:</strong>
          <ul>{#each errors as e}<li><code>{e.name}</code>: {e.error}</li>{/each}</ul>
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
                  onchange={() => toggle(t.name)}
                />
              </td>
              <td><code>{t.name}</code></td>
              <td>
                <span class="badge {t.status}">{t.status || '?'}</span>
                {#if t.batch_running.length}
                  <span class="badge running" title="the task file in the batch worktree says running">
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
      {#each makeLines as line}<p class="ok">{line}</p>{/each}
      {#if saveError}<p class="err">Cannot save the selection: {saveError}</p>{/if}

      <div class="start">
        <button class="btn btn-primary" disabled={starting || !selection.length} onclick={start}>
          Start {selection.length} task{selection.length === 1 ? '' : 's'}
        </button>
        <label>OCR page cap
          <input type="number" min="0" step="1" bind:value={ocrCap} />
        </label>
        <small>
          Sets the selected tasks to queued, commits those files only, then runs the batch launcher in the background.
          {#if ocrPages > ocrCap}
            Selected tasks declare {ocrPages} OCR pages: the launcher skips those that do not fit the cap (0 spends no Mistral credits).
          {/if}
        </small>
      </div>
      {#if startError}<p class="err">Start refused: {startError}</p>{/if}
      {#if started}
        <p class="ok">
          Started {started.tasks.length} task(s){started.commit ? `, commit ${started.commit}` : ' (already queued and committed)'}.
          The batch keeps running if this server stops; its log is <code>{started.log}</code>.
        </p>
        {#each started.warnings as w}<p class="warn">Warning: {w}</p>{/each}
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
  </div>
{/if}

<style>
  .layout { display: grid; grid-template-columns: minmax(0, 1.4fr) minmax(0, 1fr); gap: 1.5rem; align-items: start; }
  td.num { text-align: right; }
  tr.picked { background: var(--color-indigo-50); }
  :global(.dark) tr.picked { background: color-mix(in oklab, var(--color-indigo-400) 15%, transparent); }
  .start { display: flex; flex-wrap: wrap; gap: 0.75rem; align-items: center; margin-top: 1rem; }
  .start input[type='number'] { width: 5rem; }
</style>
