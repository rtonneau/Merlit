<script>
  // One paper: card, the text of the current page and the PDF page, side by side.
  import PdfPage from './PdfPage.svelte';
  import { Marked } from 'marked';

  // card.md rendered as Markdown; raw HTML in it is shown as text, never injected.
  const esc = (t) => t.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
  const md = new Marked({ gfm: true, renderer: { html: (tok) => esc(tok.text) } });

  let { folder, page: startPage = 1, si: startSi = false, onclose } = $props();

  let detail = $state(null);
  let failure = $state('');
  let si = $state(startSi);
  let page = $state(startPage);
  let total = $state(null); // PDF page count, known once the PDF is loaded
  let text = $state(null); // { page, text } or null when the page has no text
  let textFailure = $state('');
  let tab = $state('card'); // 'card' | 'text'
  let pdfcraftMsg = $state('');
  let pdfcraftErr = $state('');
  let goto = $state('');

  $effect(() => {
    const f = folder;
    fetch('/api/papers/' + encodeURIComponent(f))
      .then(async (r) => {
        const d = await r.json();
        if (!r.ok) throw new Error(d.error || 'HTTP ' + r.status);
        detail = d;
      })
      .catch((e) => (failure = String(e.message || e)));
  });

  $effect(() => {
    const f = folder;
    const p = page;
    const s = si;
    textFailure = '';
    fetch(`/api/papers/${encodeURIComponent(f)}/page?page=${p}&si=${s}`)
      .then(async (r) => {
        const d = await r.json();
        if (r.status === 404) return null;
        if (!r.ok) throw new Error(d.error || 'HTTP ' + r.status);
        return d;
      })
      .then((d) => {
        if (folder === f && page === p && si === s) text = d;
      })
      .catch((e) => (textFailure = String(e.message || e)));
  });

  function setPage(n) {
    const max = total ?? Infinity;
    page = Math.min(Math.max(1, Math.floor(n) || 1), max);
  }

  function switchText(toSi) {
    if (si === toSi) return;
    si = toSi;
    page = 1;
    total = null;
  }

  async function openPdfcraft() {
    pdfcraftMsg = '';
    pdfcraftErr = '';
    try {
      const r = await fetch(`/api/papers/${encodeURIComponent(folder)}/pdfcraft`, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ si }),
      });
      const d = await r.json();
      if (!r.ok) throw new Error(d.error || 'HTTP ' + r.status);
      pdfcraftMsg = `Opened ${d.opened} in PdfCraft`;
    } catch (e) {
      pdfcraftErr = String(e.message || e);
    }
  }

  function onkey(e) {
    if (e.target.closest('input, textarea, select')) return;
    if (e.key === 'ArrowRight' || e.key === 'PageDown') setPage(page + 1);
    else if (e.key === 'ArrowLeft' || e.key === 'PageUp') setPage(page - 1);
    else if (e.key === 'Escape') onclose();
  }

  const tabBtn = 'rounded-md px-3 py-1 text-sm font-medium';
</script>

<svelte:window onkeydown={onkey} />

<div class="mb-4 flex flex-wrap items-center gap-3">
  <button class="btn" onclick={onclose}>← Library</button>
  {#if detail}
    <div class="min-w-0 flex-1">
      <div class="flex flex-wrap items-baseline gap-2">
        <span class="text-lg font-semibold text-slate-900 dark:text-slate-100">{detail.paper.key}</span>
        <span class="badge">{detail.paper.topic}</span>
        {#each detail.paper.tags as t}<span class="badge">{t}</span>{/each}
      </div>
      <p class="truncate text-slate-600 dark:text-slate-300" title={detail.paper.title}>{detail.paper.title}</p>
    </div>
  {/if}
</div>

{#if failure}
  <p class="err">Cannot load the paper: {failure}</p>
{:else if !detail}
  <p>Loading...</p>
{:else}
  <div class="card mb-4 flex flex-wrap items-center gap-3 p-3">
    {#if detail.si_file}
      <div class="flex rounded-lg bg-slate-100 p-0.5 dark:bg-slate-800">
        <button class="{tabBtn} {!si ? 'bg-white shadow-sm dark:bg-slate-600 dark:text-slate-50' : 'text-slate-500 dark:text-slate-400'}" onclick={() => switchText(false)}>Main</button>
        <button class="{tabBtn} {si ? 'bg-white shadow-sm dark:bg-slate-600 dark:text-slate-50' : 'text-slate-500 dark:text-slate-400'}" onclick={() => switchText(true)}>Supplement</button>
      </div>
    {/if}
    <div class="flex items-center gap-1">
      <button class="btn" disabled={page <= 1} onclick={() => setPage(page - 1)} aria-label="Previous page">‹</button>
      <span class="px-2 tabular-nums">{si ? 'SI' : 'PDF'} p. {page}{total ? ` / ${total}` : ''}</span>
      <button class="btn" disabled={total != null && page >= total} onclick={() => setPage(page + 1)} aria-label="Next page">›</button>
    </div>
    <form class="flex items-center gap-1" onsubmit={(e) => { e.preventDefault(); setPage(Number(goto)); goto = ''; }}>
      <input type="number" min="1" class="w-20" placeholder="page" bind:value={goto} />
      <button class="btn">Go</button>
    </form>
    <div class="ml-auto flex items-center gap-2">
      {#if pdfcraftMsg}<small class="text-emerald-700 dark:text-emerald-300">{pdfcraftMsg}</small>{/if}
      <button class="btn btn-primary" onclick={openPdfcraft}>Open in PdfCraft</button>
    </div>
  </div>
  {#if pdfcraftErr}<p class="err mb-4">{pdfcraftErr}</p>{/if}

  <div class="grid grid-cols-1 items-start gap-4 xl:grid-cols-2">
    <section class="card p-4">
      <div class="mb-3 flex rounded-lg bg-slate-100 p-0.5 dark:bg-slate-800 w-fit">
        <button class="{tabBtn} {tab === 'card' ? 'bg-white shadow-sm dark:bg-slate-600 dark:text-slate-50' : 'text-slate-500 dark:text-slate-400'}" onclick={() => (tab = 'card')}>Card</button>
        <button class="{tabBtn} {tab === 'text' ? 'bg-white shadow-sm dark:bg-slate-600 dark:text-slate-50' : 'text-slate-500 dark:text-slate-400'}" onclick={() => (tab = 'text')}>Text</button>
      </div>
      {#if tab === 'card'}
        <small class="font-mono">card.md</small>
        <div class="md max-h-[80vh] overflow-auto">{@html md.parse(detail.card)}</div>
      {:else}
        <small class="font-mono">{(si ? detail.si_file : detail.lite_file) ?? 'no text file'}</small>
        {#if textFailure}
          <p class="err">{textFailure}</p>
        {:else if text}
          <pre class="text max-h-[75vh]">{text.text.trim()}</pre>
        {:else}
          <p class="warn mt-2">No text for this page (no marker: furniture or back matter only).</p>
        {/if}
      {/if}
    </section>
    <section class="card p-4">
      <PdfPage {folder} {page} {si} ontotal={(n) => (total = n)} onvisible={(n) => (page = n)} />
    </section>
  </div>
{/if}
