<script lang="ts">
  // The Figures tab: the paper's Figure list (figures.yaml) with how far each Figure has come, and
  // the buttons Open in digiplot, Import, Overlay and Mark verified. The PDF pane of the paper view
  // shows the page of the Figure when its Overlay is shown, so the two can be compared.
  import { errorText } from '../shared/errors.js';
  import type { ApiError, FigureDone, FigurePart, FigureStatus, FigureView, FiguresView } from '../generated/api.js';

  interface Props {
    folder: string;
    /** Move the paper view's PDF pane to a page of the main text or the supplement. */
    onshow: (page: number, si: boolean) => void;
  }
  let { folder, onshow }: Props = $props();

  const LABEL: Record<FigureStatus, string> = { tagged: 'tagged', ready: 'ready to import', digitised: 'digitised', verified: 'verified' };
  const BADGE: Record<FigureStatus, string> = { tagged: '', ready: 'queued', digitised: 'decided', verified: 'done' };

  let view = $state<FiguresView | null>(null);
  let failure = $state('');
  let busy = $state(''); // the key of the button being served
  let message = $state('');
  let err = $state('');
  let shown = $state(''); // the key of the part whose Overlay is shown
  let rev = $state(0); // bumped on each load, so an Overlay replaced by a re-import is fetched again

  const base = $derived(`/api/papers/${encodeURIComponent(folder)}`);
  const key = (f: FigureView, p: FigurePart) => `${f.id}#${p.panel ?? ''}`;
  const label = (f: FigureView, p: FigurePart) => (p.panel ? `${f.name} ${p.panel}` : f.name);

  async function post<T>(path: string, body?: unknown): Promise<T> {
    const r = await fetch(`${base}/${path}`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(body ?? {}),
    });
    const d = (await r.json()) as T & Partial<ApiError>;
    if (!r.ok) throw new Error(d.error || 'HTTP ' + String(r.status));
    return d;
  }

  async function load() {
    try {
      const r = await fetch(`${base}/figures`);
      const d = (await r.json()) as FiguresView & Partial<ApiError>;
      if (!r.ok) throw new Error(d.error || 'HTTP ' + String(r.status));
      view = d;
      failure = '';
      rev++;
    } catch (e) {
      failure = errorText(e);
    }
  }

  $effect(() => {
    void load();
  });

  /** One button: `path` of the figures routes, then the list is read again. */
  async function act(path: 'open' | 'import' | 'verify', f: FigureView, p?: FigurePart) {
    busy = `${path}:${p ? key(f, p) : f.id}`;
    message = '';
    err = '';
    try {
      const body = path === 'open' ? { id: f.id } : { id: f.id, panel: p?.panel ?? null };
      message = (await post<FigureDone>(`figures/${path}`, body)).message;
      await load();
    } catch (e) {
      err = errorText(e);
    } finally {
      busy = '';
    }
  }

  function toggleOverlay(f: FigureView, p: FigurePart) {
    shown = shown === key(f, p) ? '' : key(f, p);
    if (shown) onshow(f.page, f.source === 'si');
  }
</script>

<div data-pane="figures" class="grid gap-3 text-sm">
  {#if failure}
    <p class="err">Cannot load the figures: {failure}</p>
  {:else if !view}
    <p>Loading...</p>
  {:else}
    {#if view.screened}
      <small class="font-mono">figures.yaml, screened {view.screened}</small>
    {:else}
      <p class="warn" data-testid="not-screened">Not screened: no agent has looked at this paper's figures yet.</p>
    {/if}
    {#if err}<p class="err">{err}</p>{/if}
    {#if message}<pre class="whitespace-pre-wrap rounded-md bg-emerald-50 px-3 py-2 text-emerald-800 dark:bg-emerald-950/60 dark:text-emerald-300">{message}</pre>{/if}
    <div class="grid max-h-[80vh] gap-3 overflow-auto">
      {#each view.figures as f (f.id)}
        <div class="rounded-lg border border-slate-200 p-3 dark:border-slate-700">
          <div class="flex flex-wrap items-center gap-2">
            <strong>{f.name}</strong>
            <span class="badge">{f.kind}</span>
            <span class="badge" title="The record type its y axis could feed">{f.hint}</span>
            <small class="text-slate-500 dark:text-slate-400">{f.source === 'si' ? 'SI ' : 'PDF '}p. {f.page} · {f.id}</small>
            <button class="btn ml-auto" disabled={busy !== ''} title="Prepare the Working project and open it in digiplot, on this Figure" onclick={() => act('open', f)}>
              {busy === `open:${f.id}` ? 'Opening...' : 'Open in digiplot'}
            </button>
          </div>
          <img
            class="my-2 max-h-64 rounded border border-slate-200 dark:border-slate-700"
            src="{base}/assets/{encodeURIComponent(f.id)}"
            alt="{f.name}: the OCR image {f.id}"
            loading="lazy" />
          {#each f.parts as p (p.panel ?? '')}
            {@const d = p.digitisation}
            <div class="border-t border-slate-100 py-2 dark:border-slate-800" data-part={key(f, p)}>
              <div class="flex flex-wrap items-center gap-2">
                {#if p.panel}<span class="font-medium">panel {p.panel}</span>{/if}
                <span class="badge {BADGE[p.status]}" data-status={p.status}>{LABEL[p.status]}</span>
                {#if d}
                  <small class="text-slate-500 dark:text-slate-400">{d.method} by {d.by} on {d.date} · {d.x} → {d.y} · {d.records.length} record(s){d.verified ? ` · verified ${d.verified}` : ''}</small>
                {/if}
                <span class="ml-auto flex gap-2">
                  {#if p.ready && p.status !== 'verified'}
                    <button class="btn btn-primary" disabled={busy !== ''} title="Store the saved Figure of the Working project as this Figure's Digitisation (method manual)" onclick={() => act('import', f, p)}>
                      {busy === `import:${key(f, p)}` ? 'Importing...' : d ? 'Import again' : 'Import'}
                    </button>
                  {/if}
                  {#if d}
                    <button class="btn" aria-expanded={shown === key(f, p)} onclick={() => { toggleOverlay(f, p); }}>
                      {shown === key(f, p) ? 'Hide overlay' : 'Overlay'}
                    </button>
                  {/if}
                </span>
              </div>
              {#if d && shown === key(f, p)}
                <div class="mt-2 grid gap-2">
                  <img
                    class="max-h-96 rounded border border-slate-200 dark:border-slate-700"
                    src="{base}/digitised/{encodeURIComponent(d.overlay)}?v={rev}"
                    alt="Overlay of {label(f, p)}: the Calibration and the points over the figure" />
                  <p class="text-slate-600 dark:text-slate-300">
                    Compare it with {f.source === 'si' ? 'SI' : 'PDF'} p. {f.page}, shown beside this tab.
                    {#if d.note}<br />Note: {d.note}{/if}
                  </p>
                  {#if !d.verified}
                    <button class="btn btn-primary w-fit" disabled={busy !== ''} title="The Overlay agrees with the page: set verified on this Digitisation and its records" onclick={() => act('verify', f, p)}>
                      {busy === `verify:${key(f, p)}` ? 'Marking...' : 'Mark verified'}
                    </button>
                  {/if}
                </div>
              {/if}
            </div>
          {/each}
        </div>
      {:else}
        {#if view.screened}<p>No digitisable figure was found in this paper.</p>{/if}
      {/each}
    </div>
  {/if}
</div>
