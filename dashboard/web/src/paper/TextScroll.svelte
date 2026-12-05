<script lang="ts">
  import { tick, untrack } from 'svelte';
  import 'katex/dist/katex.min.css';
  import { textMarked, splitPages } from '../markdown.js';
  import { errorText } from '../shared/errors.js';
  // A paper's .lite.md (or .si.lite.md) as one continuous rendered scroll, one block per page
  // marker. Same API as PdfPage: `page` is the page to scroll to, `onvisible(n)` reports the
  // page the reader has scrolled to.
  interface Props {
    folder: string;
    page?: number;
    si?: boolean;
    onvisible?: (page: number) => void;
  }
  let { folder, page = 1, si = false, onvisible = () => {} }: Props = $props();

  /** `GET /api/papers/<folder>/text`. */
  interface TextResponse {
    file: string;
    text: string;
    error?: string;
  }

  let wrap: HTMLDivElement | undefined;
  let file = $state('');
  let blocks = $state<{ page: number; html: string }[]>([]);
  let failure = $state('');
  let loading = $state(true);
  let current = $state(0); // the page shown (last scrolled to or reported)
  let lockTop = -1; // scrollTop of the last programmatic scroll: its scroll event is not the reader's

  // The block of page n, or of the nearest earlier page (a page with no marker has no block).
  function blockFor(n: number): HTMLElement | null {
    let best: HTMLElement | null = null;
    for (const b of wrap?.querySelectorAll<HTMLElement>('[data-page]') ?? []) {
      if (Number(b.dataset.page) <= n || !best) best = b;
      else break;
    }
    return best;
  }

  function scrollTo(n: number) {
    const box = blockFor(n);
    if (!box) return;
    // blockFor found the box inside `wrap`, so it is there.
    const pane = wrap as HTMLDivElement;
    current = Number(box.dataset.page);
    pane.scrollTop = box.offsetTop - pane.offsetTop;
    lockTop = pane.scrollTop;
  }

  // The page whose block crosses a line a third of the way down the pane.
  function onscroll() {
    // A scroll event still on its way when the pane is removed finds no `wrap`.
    if (!wrap || !blocks.length || wrap.scrollTop === lockTop) return;
    lockTop = -1;
    const line = wrap.scrollTop + wrap.clientHeight / 3;
    let n = blocks[0].page;
    for (const box of wrap.querySelectorAll<HTMLElement>('[data-page]')) {
      if (box.offsetTop - wrap.offsetTop > line) break;
      n = Number(box.dataset.page);
    }
    if (n !== current) {
      current = n;
      onvisible(n);
    }
  }

  let token = 0;
  $effect(() => {
    const f = folder;
    const s = si;
    const mine = ++token;
    loading = true;
    failure = '';
    blocks = [];
    fetch(`/api/papers/${encodeURIComponent(f)}/text?si=${String(s)}`)
      .then(async (r) => {
        const d = (await r.json()) as TextResponse;
        if (!r.ok) throw new Error(r.status === 404 ? `no ${s ? 'supplement ' : ''}text file` : d.error || 'HTTP ' + String(r.status));
        return d;
      })
      .then(async (d) => {
        if (mine !== token) return;
        const md = textMarked(f);
        file = d.file;
        // marked parses synchronously unless asked for `async`.
        blocks = splitPages(d.text).map((p) => ({ page: p.page, html: md.parse(p.body) as string }));
        loading = false;
        await tick();
        if (mine === token) scrollTo(untrack(() => page));
      })
      .catch((e: unknown) => {
        if (mine !== token) return;
        failure = errorText(e);
        loading = false;
      });
  });

  // Jump when the parent asks for a page the reader is not already on.
  $effect(() => {
    const n = page;
    if (blocks.length && untrack(() => n !== current)) scrollTo(n);
  });
</script>

<div class="flex items-center gap-2">
  <small class="font-mono">{file || '…'}</small>
  {#if blocks.length}<small class="ml-auto tabular-nums">{si ? 'SI' : 'PDF'} p. {current}</small>{/if}
</div>
{#if failure}
  <p class="err mt-2">Cannot show the text: {failure}</p>
{:else if loading}
  <p class="mt-2">Loading text...</p>
{/if}
<div class="wrap md" class:hidden={!blocks.length} bind:this={wrap} {onscroll}>
  {#each blocks as b (b.page)}
    <div class="tp" data-page={b.page}>
      <div class="pagediv">{si ? 'SI' : 'PDF'} p. {b.page}</div>
      <!-- eslint-disable-next-line svelte/no-at-html-tags -- marked output: textMarked() escapes raw HTML, KaTeX renders the math -->
      {@html b.html}
    </div>
  {/each}
</div>

<style>
  .wrap { overflow: auto; height: 80vh; margin-top: 0.4rem; padding: 0 0.75rem 40vh; border: 1px solid var(--color-slate-200); border-radius: 0.5rem; position: relative; }
  :global(.dark) .wrap { border-color: var(--color-slate-700); }
  .pagediv { margin: 0.75rem 0 0.25rem; padding-top: 0.25rem; border-top: 1px dashed var(--color-slate-300); font-size: 0.72rem; color: var(--color-slate-500); font-variant-numeric: tabular-nums; }
  .tp:first-child .pagediv { border-top: none; }
  :global(.dark) .pagediv { border-top-color: var(--color-slate-600); color: var(--color-slate-400); }
  .wrap :global(img) { max-width: 100%; height: auto; margin: 0.5rem auto; display: block; background: white; }
  .wrap :global(.math-block) { overflow-x: auto; margin: 0.5rem 0; }
  .hidden { display: none; }
</style>
