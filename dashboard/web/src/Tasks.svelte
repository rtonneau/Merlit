<script>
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

  async function api(url, opts) {
    const r = await fetch(url, opts);
    let data = null;
    try {
      data = await r.json();
    } catch {}
    if (!r.ok) throw new Error((data && data.error) || 'HTTP ' + r.status);
    return data;
  }

  async function load() {
    try {
      const d = await api('/api/tasks');
      tasks = d.tasks;
      errors = d.errors;
      selection = d.selection;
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
    }
  }

  function toggle(name) {
    saveSelection(selection.includes(name) ? selection.filter((n) => n !== name) : [...selection, name]);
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

  $effect(() => {
    load();
    loadLog();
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
    <section>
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
      {#if saveError}<p class="err">Cannot save the selection: {saveError}</p>{/if}

      <div class="start">
        <button disabled={starting || !selection.length} onclick={start}>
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

    <section>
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
  .err { color: #a00; }
  .ok { color: #060; }
  .warn { color: #960; font-weight: 600; }
  table { border-collapse: collapse; width: 100%; }
  th, td { text-align: left; padding: 0.25rem 0.5rem; border-bottom: 1px solid #eee; }
  td.num { text-align: right; }
  tr.picked { background: #eef3ff; }
  .badge { font-size: 0.75em; padding: 0 0.4em; border-radius: 0.6em; background: #ddd; }
  .badge.queued { background: #fd8; }
  .badge.running { background: #bdf; }
  .badge.done, .badge.accepted { background: #bda; }
  .badge.failed, .badge.rejected { background: #fbb; }
  .start { display: flex; flex-wrap: wrap; gap: 0.75rem; align-items: center; margin-top: 1rem; }
  .start input[type='number'] { width: 5rem; }
  pre.log { white-space: pre-wrap; overflow-wrap: anywhere; font-size: 0.85em; background: #fafafa; border: 1px solid #eee; padding: 0.6rem; max-height: 70vh; overflow: auto; }
</style>
