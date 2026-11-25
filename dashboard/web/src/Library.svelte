<script>
  import Search from './Search.svelte';
  let papers = $state([]);
  let errors = $state([]);
  let loading = $state(true);
  let failure = $state('');
  let topic = $state('');
  let tag = $state('');
  let year = $state('');

  $effect(() => {
    fetch('/api/papers')
      .then((r) => {
        if (!r.ok) throw new Error('HTTP ' + r.status);
        return r.json();
      })
      .then((d) => {
        papers = d.papers;
        errors = d.errors;
      })
      .catch((e) => (failure = String(e)))
      .finally(() => (loading = false));
  });

  const uniq = (xs) => [...new Set(xs)].sort();
  let topics = $derived(uniq(papers.map((p) => p.topic)));
  let tags = $derived(uniq(papers.flatMap((p) => p.tags)));
  let years = $derived(uniq(papers.map((p) => p.year).filter((y) => y != null)));
  // Filters combine: a paper must match every one that is set.
  let shown = $derived(
    papers.filter(
      (p) =>
        (!topic || p.topic === topic) &&
        (!tag || p.tags.includes(tag)) &&
        (!year || String(p.year) === year)
    )
  );
</script>

{#if loading}
  <p>Loading...</p>
{:else if failure}
  <p class="err">Cannot load papers: {failure}</p>
{:else}
  <div class="filters">
    <label>Topic
      <select bind:value={topic}>
        <option value="">all</option>
        {#each topics as t}<option value={t}>{t}</option>{/each}
      </select>
    </label>
    <label>Tag
      <select bind:value={tag}>
        <option value="">all</option>
        {#each tags as t}<option value={t}>{t}</option>{/each}
      </select>
    </label>
    <label>Year
      <select bind:value={year}>
        <option value="">all</option>
        {#each years as y}<option value={String(y)}>{y}</option>{/each}
      </select>
    </label>
    <small>{shown.length} of {papers.length} papers</small>
  </div>

  {#if errors.length}
    <div class="err">
      <strong>{errors.length} card(s) could not be read:</strong>
      <ul>
        {#each errors as e}<li><code>{e.folder}</code>: {e.error}</li>{/each}
      </ul>
    </div>
  {/if}

  <table>
    <thead>
      <tr><th>Key</th><th>Year</th><th>Topic</th><th>Title</th><th>Tags</th></tr>
    </thead>
    <tbody>
      {#each shown as p (p.folder)}
        <tr>
          <td>{p.key}</td>
          <td>{p.year ?? ''}</td>
          <td>{p.topic}</td>
          <td>{p.title}</td>
          <td>{p.tags.join(', ')}</td>
        </tr>
      {:else}
        <tr><td colspan="5">No paper matches the filters.</td></tr>
      {/each}
    </tbody>
  </table>
{/if}

<div class="mt-6"><Search /></div>

<style>
  .filters { display: flex; gap: 1rem; align-items: center; margin-bottom: 1rem; }
  .err { color: #a00; }
  table { border-collapse: collapse; width: 100%; }
  th, td { text-align: left; padding: 0.3rem 0.5rem; border-bottom: 1px solid #ddd; vertical-align: top; }
</style>
