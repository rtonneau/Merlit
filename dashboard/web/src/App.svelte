<script>
  import Library from './Library.svelte';
  import Issues from './Issues.svelte';
  import Search from './Search.svelte';
  const views = ['Library', 'Issues', 'Search', 'Tasks'];
  let current = $state('Library');
  let root = $state('');

  $effect(() => {
    fetch('/api/health')
      .then((r) => r.json())
      .then((h) => (root = h.root))
      .catch(() => (root = '(server unreachable)'));
  });
</script>

<header>
  <strong>LiterArthur</strong>
  <nav>
    {#each views as v}
      <button class:active={current === v} onclick={() => (current = v)}>{v}</button>
    {/each}
  </nav>
  <small>{root}</small>
</header>

<main>
  <h1>{current}</h1>
  {#if current === 'Library'}
    <Library />
  {:else if current === 'Issues'}
    <Issues />
  {:else if current === 'Search'}
    <Search />
  {:else}
    <p>Placeholder: the {current} view is not built yet.</p>
  {/if}
</main>

<style>
  header { display: flex; gap: 1rem; align-items: center; padding: 0.5rem 1rem; border-bottom: 1px solid #ccc; }
  nav { display: flex; gap: 0.5rem; flex: 1; }
  button { padding: 0.3rem 0.8rem; cursor: pointer; }
  button.active { font-weight: bold; }
  main { padding: 1rem; }
</style>
