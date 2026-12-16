<script lang="ts">
  import { errorText } from '../shared/errors.js';

  /** `GET /api/health` of the Word service. */
  interface Health {
    root: string | null;
    problem: string | null;
  }

  async function health(): Promise<Health> {
    const res = await fetch('/api/health');
    if (!res.ok) throw new Error(`the Word service answered ${String(res.status)}`);
    return (await res.json()) as Health;
  }
</script>

<main class="p-4">
  <h1 class="mb-3 flex items-center gap-2"><img src="/merlit-icon.svg" alt="" class="h-6 w-6" />Merlit</h1>
  {#await health()}
    <p role="status">Opening your library...</p>
  {:then found}
    {#if found.problem === null}
      <p>Library: <span class="break-all">{found.root}</span></p>
    {:else}
      <p role="alert">{found.problem}</p>
    {/if}
  {:catch e}
    <p role="alert">Merlit does not answer: {errorText(e)}</p>
  {/await}
</main>
