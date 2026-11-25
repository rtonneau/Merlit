<script>
  let q = $state('');
  let result = $state(null);
  let failure = $state('');
  let busy = $state(false);
  let seq = 0;

  const kindLabel = { lite: 'text', si: 'supplement', card: 'card', note: 'note' };

  // Search as the user types, after a short pause; answers that arrive late are dropped.
  $effect(() => {
    const query = q.trim();
    if (!query) {
      result = null;
      failure = '';
      busy = false;
      return;
    }
    const mine = ++seq;
    busy = true;
    const timer = setTimeout(() => {
      fetch('/api/search?q=' + encodeURIComponent(query))
        .then((r) => {
          if (!r.ok) throw new Error('HTTP ' + r.status);
          return r.json();
        })
        .then((d) => {
          if (mine !== seq) return;
          result = d;
          failure = '';
        })
        .catch((e) => {
          if (mine === seq) failure = String(e);
        })
        .finally(() => {
          if (mine === seq) busy = false;
        });
    }, 200);
    return () => clearTimeout(timer);
  });

  const where = (h) => (h.page != null ? 'p. ' + h.page : '');
</script>

<div class="bar">
  <input type="search" placeholder="Search the papers, cards and notes" bind:value={q} autofocus />
  {#if result}
    <small>
      {result.total} match{result.total === 1 ? '' : 'es'} in {result.indexed_files} files
      {#if result.total > result.hits.length}(showing {result.hits.length}){/if}
    </small>
  {/if}
  {#if busy}<small>searching...</small>{/if}
</div>

{#if failure}
  <p class="err">Search failed: {failure}</p>
{:else if result && result.hits.length === 0}
  <p>No match.</p>
{:else if result}
  <ul class="hits">
    {#each result.hits as h (h.file + ':' + h.offset)}
      <li>
        <div class="meta">
          <code>{h.paper ?? h.file}</code>
          <span class="kind">{kindLabel[h.kind] ?? h.kind}</span>
          {#if where(h)}<span class="page">{where(h)}</span>{/if}
        </div>
        <pre class="snippet">{h.before}<mark>{h.matched}</mark>{h.after}</pre>
      </li>
    {/each}
  </ul>
{:else}
  <p class="hint">
    Plain text, case and spacing ignored: <code>2 µm</code> finds text written
    <code>2 \( \mu \) m</code>. The snippet shows the original text.
  </p>
{/if}

<style>
  .bar { display: flex; gap: 1rem; align-items: center; margin-bottom: 1rem; }
  input { flex: 1; max-width: 40rem; padding: 0.4rem 0.6rem; font-size: 1rem; }
  .err { color: #a00; }
  .hint { color: #555; }
  .hits { list-style: none; padding: 0; margin: 0; }
  .hits li { padding: 0.5rem 0; border-bottom: 1px solid #ddd; }
  .meta { display: flex; gap: 0.75rem; align-items: baseline; font-size: 0.85rem; color: #444; }
  .kind { color: #666; }
  .snippet { margin: 0.25rem 0 0; white-space: pre-wrap; word-break: break-word; font-family: inherit; }
  mark { background: #fde68a; }
</style>
