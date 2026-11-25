<script>
  // This desktop's machine settings, env/<MACHINE>/settings.toml (ADR 0002).
  let view = $state(null); // { machine, file, settings, problems, default_pdfcraft }
  let form = $state({ pdf_store: '', pdfcraft_exe: '', default_ocr_cap: 0 });
  let failure = $state('');
  let saving = $state(false);
  let saveError = $state('');
  let saved = $state(false);

  function fill(v) {
    view = v;
    form = {
      pdf_store: v.settings.pdf_store ?? '',
      pdfcraft_exe: v.settings.pdfcraft_exe ?? '',
      default_ocr_cap: v.settings.default_ocr_cap ?? 0,
    };
  }

  $effect(() => {
    fetch('/api/settings')
      .then(async (r) => {
        const d = await r.json();
        if (!r.ok) throw new Error(d.error || 'HTTP ' + r.status);
        fill(d);
      })
      .catch((e) => (failure = String(e.message || e)));
  });

  async function save() {
    saving = true;
    saveError = '';
    saved = false;
    try {
      const r = await fetch('/api/settings', {
        method: 'PUT',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({
          pdf_store: form.pdf_store,
          pdfcraft_exe: form.pdfcraft_exe,
          default_ocr_cap: Math.max(0, Math.floor(Number(form.default_ocr_cap) || 0)),
          // The PUT replaces the whole file: keep the theme (its picker is not in this form).
          ...(view?.settings?.theme ? { theme: view.settings.theme } : {}),
        }),
      });
      const d = await r.json();
      if (!r.ok) {
        if (d.problems) view = { ...view, problems: d.problems };
        throw new Error(d.error || 'HTTP ' + r.status);
      }
      fill(d);
      saved = true;
    } catch (e) {
      saveError = String(e.message || e);
    } finally {
      saving = false;
    }
  }
</script>

{#if failure}
  <p class="err">Cannot load the settings: {failure}</p>
{:else if !view}
  <p>Loading...</p>
{:else}
  <div class="card max-w-3xl p-6">
    <p class="mb-5 text-slate-600">
      Settings of this desktop, <strong>{view.machine}</strong>, saved in <code>{view.file}</code>
      (one tracked file per machine; saving does not commit it). Every tool reads them.
    </p>
    <div class="flex flex-col gap-5">
      <div class="flex flex-col gap-1.5">
        <span class="font-medium text-slate-800">PDF store</span>
        <input type="text" class="w-full font-mono" bind:value={form.pdf_store} placeholder="folder that holds papers/&lt;folder&gt;/not_to_use/*.pdf" />
        {#if view.problems.pdf_store}<p class="err">{view.problems.pdf_store}</p>{/if}
      </div>
      <div class="flex flex-col gap-1.5">
        <span class="font-medium text-slate-800">PdfCraft executable</span>
        <div class="flex gap-2">
          <input type="text" class="w-full font-mono" bind:value={form.pdfcraft_exe} placeholder={view.default_pdfcraft} />
          {#if !form.pdfcraft_exe}
            <button class="btn shrink-0" onclick={() => (form.pdfcraft_exe = view.default_pdfcraft)}>Use default</button>
          {/if}
        </div>
        {#if view.problems.pdfcraft_exe}<p class="err">{view.problems.pdfcraft_exe}</p>{/if}
      </div>
      <div class="flex flex-col gap-1.5">
        <span class="font-medium text-slate-800">Default OCR page cap</span>
        <input type="number" min="0" step="1" class="w-28" bind:value={form.default_ocr_cap} />
        <small>Pre-fills the Tasks view. 0 spends no Mistral credits.</small>
      </div>
      <div class="flex items-center gap-3">
        <button class="btn btn-primary" disabled={saving} onclick={save}>{saving ? 'Saving...' : 'Save'}</button>
        {#if saved}<span class="ok">Saved.</span>{/if}
      </div>
      {#if saveError}<p class="err">Not saved: {saveError}</p>{/if}
    </div>
  </div>
{/if}
