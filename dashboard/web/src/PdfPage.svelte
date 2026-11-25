<script>
  // One page of a paper's PDF, rendered with the vendored pdf.js (/pdfjs/).
  let { folder, page, si = false, ontotal = () => {} } = $props();

  let canvas;
  let status = $state('Loading PDF...');
  let failure = $state('');

  const PDFJS = '/pdfjs/pdf.min.mjs';
  let lib; // pdf.js module, loaded once
  let doc; // { key, task, pdf }; pdf.js 6 frees a document through its loading task
  let token = 0; // newest render wins

  async function load(folderName, isSi) {
    const key = folderName + (isSi ? '#si' : '');
    if (doc && doc.key === key) return doc.pdf;
    if (doc) doc.task.destroy();
    doc = null;
    if (!lib) {
      lib = await import(/* @vite-ignore */ PDFJS);
      lib.GlobalWorkerOptions.workerSrc = '/pdfjs/pdf.worker.min.mjs';
    }
    const res = await fetch('/api/pdf/' + encodeURIComponent(folderName) + (isSi ? '?si=true' : ''));
    if (!res.ok) {
      let msg = 'HTTP ' + res.status;
      try {
        msg = (await res.json()).error || msg;
      } catch {}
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

  // Free the document and its worker when the component unmounts.
  $effect(() => () => {
    token++;
    if (doc) doc.task.destroy();
    doc = null;
  });

  $effect(() => {
    const f = folder;
    const n = page;
    const s = si;
    const mine = ++token;
    failure = '';
    status = 'Loading PDF...';
    (async () => {
      try {
        const pdf = await load(f, s);
        if (mine !== token) return;
        const total = pdf.numPages;
        ontotal(total);
        const p = Math.min(Math.max(n, 1), total);
        const pg = await pdf.getPage(p);
        if (mine !== token) return;
        const viewport = pg.getViewport({ scale: 1.4 });
        canvas.width = viewport.width;
        canvas.height = viewport.height;
        await pg.render({ canvas, viewport }).promise;
        if (mine !== token) return;
        status = n > total ? `Page ${n} is past the end; showing page ${p} of ${total}` : `Page ${p} of ${total}`;
      } catch (e) {
        if (mine === token) failure = String(e.message || e);
      }
    })();
  });
</script>

{#if failure}
  <p class="err">Cannot show the PDF: {failure}</p>
{:else}
  <small>{status}</small>
{/if}
<div class="wrap"><canvas bind:this={canvas} class:hidden={!!failure}></canvas></div>

<style>
  .wrap { overflow: auto; max-height: 80vh; border: 1px solid var(--color-slate-200); border-radius: 0.5rem; margin-top: 0.4rem; }
  :global(.dark) .wrap { border-color: var(--color-slate-700); }
  /* The canvas is never filtered or inverted: pages stay as printed. */
  canvas { display: block; max-width: 100%; height: auto; }
  .hidden { display: none; }
</style>
