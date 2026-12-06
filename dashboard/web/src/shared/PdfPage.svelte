<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { errorText } from './errors.js';
  // A paper's PDF as a continuous, scrollable stack of pages, rendered with the vendored
  // pdf.js (/pdfjs/). A page is drawn only when it nears the viewport. `page` is the page
  // to scroll to; `onvisible(n)` reports the page the reader has scrolled to.
  interface Props {
    folder: string;
    page?: number;
    si?: boolean;
    ontotal?: (count: number) => void;
    onvisible?: (page: number) => void;
  }
  let { folder, page = 1, si = false, ontotal = () => {}, onvisible = () => {} }: Props = $props();

  // The part of the vendored pdf.js (an untyped module loaded by URL) this view uses.
  interface PdfViewport {
    width: number;
    height: number;
  }
  interface PdfPageProxy {
    getViewport(options: { scale: number }): PdfViewport;
    render(options: { canvas: HTMLCanvasElement; viewport: PdfViewport }): { promise: Promise<void> };
  }
  interface PdfDocument {
    numPages: number;
    getPage(n: number): Promise<PdfPageProxy>;
  }
  interface PdfLoadingTask {
    promise: Promise<PdfDocument>;
    destroy(): Promise<void>;
  }
  interface PdfJs {
    GlobalWorkerOptions: { workerSrc: string };
    getDocument(options: { data: Uint8Array; wasmUrl: string; standardFontDataUrl: string }): PdfLoadingTask;
  }

  let wrap: HTMLDivElement | undefined;
  let status = $state('Loading PDF...');
  let failure = $state('');
  let count = $state(0); // pages of the loaded document
  let ratio = $state(1.414); // height / width of a page, from page 1 until each page renders

  const SCALE = 1.4;
  const PDFJS = '/pdfjs/pdf.min.mjs';
  let lib: PdfJs | undefined; // pdf.js module, loaded once
  let doc: { key: string; task: PdfLoadingTask; pdf: PdfDocument } | null = null; // pdf.js 6 frees a document through its loading task
  let token = 0; // newest load wins
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- bookkeeping only, never read by the markup
  let rendered = new Set<number>(); // page numbers drawn for the current document
  let observer: IntersectionObserver | undefined; // renders pages as they near the viewport
  let current = 0; // the page last reported through onvisible (not reactive on purpose)

  async function load(folderName: string, isSi: boolean): Promise<PdfDocument> {
    const key = folderName + (isSi ? '#si' : '');
    if (doc && doc.key === key) return doc.pdf;
    if (doc) void doc.task.destroy();
    doc = null;
    if (!lib) {
      lib = (await import(/* @vite-ignore */ PDFJS)) as PdfJs;
      lib.GlobalWorkerOptions.workerSrc = '/pdfjs/pdf.worker.min.mjs';
    }
    const res = await fetch('/api/pdf/' + encodeURIComponent(folderName) + (isSi ? '?si=true' : ''));
    if (!res.ok) {
      let msg = 'HTTP ' + String(res.status);
      try {
        msg = ((await res.json()) as { error?: string }).error || msg;
      } catch {
        // not JSON: the HTTP status stays the message
      }
      throw new Error(msg);
    }
    const data = new Uint8Array(await res.arrayBuffer());
    const task = lib.getDocument({
      data,
      wasmUrl: '/pdfjs/wasm/',
      standardFontDataUrl: '/pdfjs/standard_fonts/',
    });
    const pdf = await task.promise;
    doc = { key, task, pdf };
    return pdf;
  }

  async function draw(n: number, mine: number) {
    if (rendered.has(n) || !doc) return;
    rendered.add(n);
    const box = wrap?.querySelector<HTMLElement>(`[data-page="${String(n)}"]`);
    if (!box) return;
    try {
      const pg = await doc.pdf.getPage(n);
      if (mine !== token) return;
      const viewport = pg.getViewport({ scale: SCALE });
      const canvas = document.createElement('canvas');
      canvas.width = viewport.width;
      canvas.height = viewport.height;
      await pg.render({ canvas, viewport }).promise;
      if (mine !== token) return;
      box.style.aspectRatio = `${String(viewport.width)} / ${String(viewport.height)}`;
      box.replaceChildren(canvas);
    } catch (e) {
      rendered.delete(n);
      if (mine === token) box.textContent = `Cannot render page ${String(n)}: ${errorText(e)}`;
    }
  }

  function scrollTo(n: number) {
    const box = wrap?.querySelector<HTMLElement>(`[data-page="${String(n)}"]`);
    if (!box) return;
    // The box was found inside `wrap`, so it is there.
    const pane = wrap as HTMLDivElement;
    current = n;
    // Instant: a smooth scroll would report the pages it passes and pull `page` back.
    pane.scrollTop = box.offsetTop - pane.offsetTop;
  }

  // The page whose box crosses a line a third of the way down the pane.
  function onscroll() {
    if (!count) return;
    // Bound while mounted: scroll events come from it.
    const pane = wrap as HTMLDivElement;
    const line = pane.scrollTop + pane.clientHeight / 3;
    let n = 1;
    for (const box of pane.querySelectorAll<HTMLElement>('[data-page]')) {
      if (box.offsetTop - pane.offsetTop > line) break;
      n = Number(box.dataset.page);
    }
    if (n !== current) {
      current = n;
      status = `Page ${String(n)} of ${String(count)}`;
      onvisible(n);
    }
  }

  // Free the document and its worker when the component unmounts.
  $effect(() => () => {
    token++;
    observer?.disconnect();
    if (doc) void doc.task.destroy();
    doc = null;
  });

  // Load the document (folder or si changed), then lay out one placeholder per page.
  $effect(() => {
    const f = folder;
    const s = si;
    const mine = ++token;
    failure = '';
    status = 'Loading PDF...';
    count = 0;
    rendered = new Set();
    observer?.disconnect();
    void (async () => {
      try {
        const pdf = await load(f, s);
        if (mine !== token) return;
        const first = (await pdf.getPage(1)).getViewport({ scale: SCALE });
        if (mine !== token) return;
        ratio = first.height / first.width;
        count = pdf.numPages;
        ontotal(count);
        await tick();
        if (mine !== token) return;
        observer = new IntersectionObserver(
          (entries) => {
            for (const e of entries) if (e.isIntersecting) void draw(Number((e.target as HTMLElement).dataset.page), mine);
          },
          { root: wrap, rootMargin: '600px 0px' }
        );
        // Laid out by the tick above (this load is still the newest, so the view is mounted).
        for (const box of (wrap as HTMLDivElement).querySelectorAll('[data-page]')) observer.observe(box);
        const want = untrack(() => page);
        const target = Math.min(Math.max(want, 1), count);
        scrollTo(target);
        status = want > count ? `Page ${String(want)} is past the end; showing page ${String(target)} of ${String(count)}` : `Page ${String(target)} of ${String(count)}`;
        onvisible(target);
      } catch (e) {
        if (mine === token) failure = errorText(e);
      }
    })();
  });

  // Jump when the parent asks for a page the reader is not already on.
  $effect(() => {
    const n = page;
    if (count && n !== current) scrollTo(Math.min(Math.max(n, 1), count));
  });

</script>

{#if failure}
  <p class="err">Cannot show the PDF: {failure}</p>
{:else}
  <small>{status}</small>
{/if}
<div class="wrap" class:hidden={!!failure} bind:this={wrap} {onscroll}>
  {#each { length: count }, i (i)}
    <div class="pg" data-page={i + 1} style="aspect-ratio: 1 / {ratio}"></div>
  {/each}
</div>

<style>
  .wrap { overflow: auto; height: 80vh; border: 1px solid var(--color-slate-200); border-radius: 0.5rem; margin-top: 0.4rem; position: relative; }
  :global(.dark) .wrap { border-color: var(--color-slate-700); }
  .pg { width: 100%; background: white; }
  .pg + .pg { border-top: 6px solid var(--color-slate-200); }
  :global(.dark) .pg + .pg { border-top-color: var(--color-slate-700); }
  /* The canvas is never filtered or inverted: pages stay as printed. */
  .pg :global(canvas) { display: block; width: 100%; height: auto; }
  .hidden { display: none; }
</style>
