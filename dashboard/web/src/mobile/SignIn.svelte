<script lang="ts">
  // First launch: paste a GitHub token, then the first Sync runs (its progress shown here).
  // The parent owns the token and the Sync: `onsubmit(token)` stores it and syncs.
  interface Props {
    busy?: boolean;
    progress?: string;
    error?: string;
    onsubmit: (token: string) => Promise<void>;
  }
  let { busy = false, progress = '', error = '', onsubmit }: Props = $props();

  let token = $state('');

  function submit(e: SubmitEvent): void {
    e.preventDefault();
    if (!busy && token.trim()) void onsubmit(token);
  }
</script>

<div class="mx-auto flex max-w-xl flex-col gap-4">
  <div class="flex items-center gap-2">
    <span class="grid size-9 place-items-center rounded-lg bg-indigo-600 font-bold text-white">L</span>
    <h1 class="m-0">LiterArthur</h1>
  </div>
  <p>
    A read-only copy of the knowledge base for this phone. It downloads the papers' text, cards and
    issues from the <code>main</code> branch on GitHub once, then works offline.
  </p>

  <section class="card p-4">
    <h2>Create a GitHub token</h2>
    <ol class="list-decimal space-y-1 pl-5">
      <li>
        On GitHub, open
        <a class="text-indigo-700 underline dark:text-indigo-300" href="https://github.com/settings/personal-access-tokens/new" target="_blank" rel="noopener noreferrer"
          >Settings → Developer settings → Fine-grained tokens → Generate new token</a
        >.
      </li>
      <li><strong>Expiration</strong>: choose a date (for example 90 days).</li>
      <li><strong>Repository access</strong>: <em>Only select repositories</em> → <code>rtonneau/LiterArthur</code> only.</li>
      <li><strong>Permissions</strong> → Repository permissions → <strong>Contents: Read-only</strong>. Nothing else.</li>
      <li>Generate the token, copy it (<code>github_pat_…</code>) and paste it below.</li>
    </ol>
    <p class="mt-2">
      <small>The token is kept only on this phone. <strong>Sign out</strong> (menu ⋮) wipes it with the downloaded copy; revoke it on GitHub if the phone is lost.</small>
    </p>
  </section>

  <form class="card flex flex-col gap-3 p-4" onsubmit={submit}>
    <label class="flex flex-col items-stretch gap-1" for="token">Token</label>
    <input
      id="token"
      type="password"
      class="w-full font-mono"
      autocomplete="off"
      autocapitalize="off"
      spellcheck="false"
      placeholder="github_pat_…"
      disabled={busy}
      bind:value={token}
    />
    <button class="btn btn-primary justify-center" disabled={busy || !token.trim()}>{busy ? 'Syncing...' : 'Sign in and sync'}</button>
    {#if busy && progress}<p class="ok m-0" aria-live="polite">{progress}</p>{/if}
    {#if error}<p class="err m-0" role="alert">{error}</p>{/if}
  </form>
</div>
