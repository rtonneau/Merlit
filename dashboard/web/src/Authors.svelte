<script>
  // The authors of the base (/api/authors, same rule as the authors table of records.sqlite):
  // sortable list; a click on an author opens the Library filtered by that author.
  let { onfilter = () => {} } = $props();

  let authors = $state([]); // [{ name, full_name, count, papers: [{ key, folder }] }]
  let loading = $state(true);
  let failure = $state('');
  let q = $state('');
  let sortBy = $state('name'); // 'name' | 'full_name' | 'count'
  let sortDir = $state(1);

  $effect(() => {
    fetch('/api/authors')
      .then((r) => {
        if (!r.ok) throw new Error('HTTP ' + r.status);
        return r.json();
      })
      .then((d) => (authors = d.authors))
      .catch((e) => (failure = String(e.message || e)))
      .finally(() => (loading = false));
  });

  function sortOn(col) {
    if (sortBy === col) sortDir = -sortDir;
    else {
      sortBy = col;
      sortDir = col === 'count' ? -1 : 1;
    }
  }

  const byText = (a, b) => a.localeCompare(b, undefined, { sensitivity: 'base', numeric: true });
  let needle = $derived(q.trim().toLowerCase());
  let shown = $derived(
    authors.filter((a) => !needle || a.name.toLowerCase().includes(needle) || (a.full_name ?? '').toLowerCase().includes(needle))
  );
  let sorted = $derived(
    [...shown].sort((a, b) => {
      let c;
      if (sortBy === 'count') c = (a.count - b.count) * sortDir;
      else if (sortBy === 'full_name') {
        // an unknown full name sorts last, whatever the direction
        if (!a.full_name || !b.full_name) c = a.full_name ? -1 : b.full_name ? 1 : 0;
        else c = byText(a.full_name, b.full_name) * sortDir;
      } else c = byText(a.name, b.name) * sortDir;
      return c || byText(a.name, b.name);
    })
  );
  const cols = [
    ['name', 'Author'],
    ['full_name', 'Full name'],
    ['count', 'Papers'],
  ];
</script>

{#if loading}
  <p>Loading...</p>
{:else if failure}
  <p class="err">Cannot load the authors: {failure}</p>
{:else}
  <div class="card mb-4 flex flex-wrap items-center gap-3 p-3">
    <input type="search" class="min-w-[20rem] flex-1" placeholder="Filter by name" aria-label="Filter authors" bind:value={q} />
    <small>{shown.length} of {authors.length} authors</small>
  </div>
  <div class="card overflow-hidden">
    <table>
      <thead>
        <tr>
          {#each cols as [col, label]}
            <th aria-sort={sortBy === col ? (sortDir > 0 ? 'ascending' : 'descending') : 'none'}>
              <button
                type="button"
                class="inline-flex cursor-pointer items-center gap-1 uppercase tracking-wide hover:text-indigo-700 dark:hover:text-indigo-300"
                title="Sort by {label}"
                onclick={() => sortOn(col)}>
                {label}<span class="w-3 text-[0.7em]">{sortBy === col ? (sortDir > 0 ? '▲' : '▼') : ''}</span>
              </button>
            </th>
          {/each}
        </tr>
      </thead>
      <tbody>
        {#each sorted as a (a.name)}
          <tr>
            <td class="whitespace-nowrap">
              <button
                type="button"
                class="cursor-pointer font-medium text-indigo-700 hover:underline dark:text-indigo-300"
                title="Show the papers of {a.name} in the Library"
                onclick={() => onfilter({ author: a.name })}>{a.name}</button>
            </td>
            <td>{a.full_name ?? ''}</td>
            <td class="tabular-nums" title={a.papers.map((p) => p.key).join(', ')}>{a.count}</td>
          </tr>
        {:else}
          <tr><td colspan="3">No author matches.</td></tr>
        {/each}
      </tbody>
    </table>
  </div>
{/if}
