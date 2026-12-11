<script lang="ts">
  import { untrack } from 'svelte';
  import type { OneUse } from '../oneUse.js';
  import type { Check, IngestControls, Views } from '../screen/index.js';
  import { errorText } from '../shared/errors.js';
  import type { ApiError, IngestStarted, PdfRemoved, UploadAnswer, UploadError } from '../generated/api.js';
  // Add papers: scan for loose PDFs and supplements, upload PDFs, start an Ingest run on the
  // ticked rows, and follow its progress (status file polled while the run is live).
  // views: the registry of the agent's screen commands (src/screen; desktop only).
  // reveal: bumped to open the panel; click: the user's click behind it (oneUse.ts)
  interface Props {
    papers?: { folder: string; key: string }[];
    reveal?: number;
    click?: OneUse | null;
    ondone?: () => unknown;
    views?: Views | null;
  }
  let { papers = [], reveal = 0, click = null, ondone, views = null }: Props = $props();

  /** A loose PDF or supplement the scan found (src/ingest.rs). */
  interface ScanRow {
    pdf: string;
    name: string;
    folder: string;
    pages?: number | null;
    mib: number;
    usd?: number | null;
    note: string;
  }

  /** `GET /api/ingest/scan`. */
  interface Scan {
    rate: number;
    papers: ScanRow[];
    supplements: ScanRow[];
    backfill: string[];
    budget: number;
    expired?: string[] | null;
    expire_warnings?: string[] | null;
    error?: string;
  }

  /** One PDF of an Ingest run. */
  interface RunEntry {
    pdf: string;
    state: string;
    kind: string;
    folder?: string | null;
    target?: string | null;
    step?: string | null;
    error?: string | null;
  }

  /** `GET /api/ingest/status`. */
  interface Status {
    run?: {
      entries?: RunEntry[] | null;
      started: string;
      log: string;
      final?: { ok: boolean; output: string } | null;
    } | null;
    file?: string;
    live: boolean;
    /** The Data root lock (a Batch or an Ingest run, here or on another desktop), null when free. */
    lock?: { machine: string; kind: string; started: string; pid: number } | null;
    log?: string | null;
  }

  let open = $state(false);
  let scan = $state<Scan | null>(null); // { rate, papers, supplements, backfill, budget }
  let scanFailure = $state('');
  let scanning = $state(false);
  let picked = $state<Partial<Record<string, boolean>>>({}); // pdf path -> true
  let target = $state(''); // '' = new paper, else a paper folder (upload as its supplement)
  let uploadMsg = $state('');
  let uploadErrors = $state<UploadError[]>([]);
  let uploading = $state(false);
  let dragging = $state(false);
  let startErr = $state('');
  let starting = $state(false);
  let status = $state<Status | null>(null); // { run, file, live, log }
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- bookkeeping only, never read by the markup
  let doneSeen = new Set<string>();
  let showLog = $state(false);
  let removing = $state(''); // the pdf being sent to the Recycle Bin
  let removeErr = $state('');

  let lastScan: Promise<string> | undefined; // the latest scan, which may still be on its way
  // expire: false for a scan the user did not ask for (it then removes no old upload).
  function rescan(expire = true) {
    lastScan = scanNow(expire);
    return lastScan;
  }

  // Returns why this scan failed, or ''.
  async function scanNow(expire: boolean) {
    scanning = true;
    scanFailure = '';
    let failed = '';
    try {
      const r = await fetch('/api/ingest/scan' + (expire ? '' : '?expire=false'));
      const d = (await r.json()) as Scan;
      if (!r.ok) throw new Error(d.error || 'HTTP ' + String(r.status));
      scan = d;
      const all = new Set([...d.papers, ...d.supplements].map((x) => x.pdf));
      picked = Object.fromEntries(Object.entries(picked).filter(([k, v]) => v && all.has(k)));
    } catch (e) {
      failed = scanFailure = errorText(e);
    } finally {
      scanning = false;
    }
    return failed;
  }

  async function refreshStatus() {
    try {
      const r = await fetch('/api/ingest/status');
      if (!r.ok) return;
      const d = (await r.json()) as Status;
      status = d;
      const done = (d.run?.entries ?? []).filter((e) => e.state === 'done').map((e) => e.pdf);
      if (done.some((p) => !doneSeen.has(p))) {
        done.forEach((p) => doneSeen.add(p));
        ondone?.();
      }
    } catch {
      // no status to show: the last one stays
    }
  }

  // Poll every 3 s while a run is live; once on load to show the last run.
  $effect(() => {
    void refreshStatus().then(() => {
      for (const e of status?.run?.entries ?? []) if (e.state === 'done') doneSeen.add(e.pdf);
      if (status?.live) open = true;
    });
  });
  $effect(() => {
    if (!status?.live) return;
    const t = setInterval(() => {
      void refreshStatus();
    }, 3000);
    return () => {
      clearInterval(t);
    };
  });
  $effect(() => {
    // Only the scan the user's Add papers click asks for removes old uploads.
    if (open && !scan && !scanning) void rescan(click?.take() ?? false);
  });
  // The Library's refresh: an open panel scans again and reads the run's status. The ticked rows
  // that are still there stay ticked.
  const controls: IngestControls = {
    async refresh(check: Check) {
      if (!open) return;
      await lastScan; // a scan already on its way may predate what changed
      check();
      const [failed] = await Promise.all([rescan(false), refreshStatus()]);
      if (failed) throw new Error('cannot scan for loose PDFs: ' + failed);
    },
    // After an Ingest run the user confirmed: the run's status only (a live run is then polled).
    status: () => refreshStatus(),
  };
  $effect(() => views?.register('ingest', controls));

  let panel: HTMLDivElement | undefined;
  $effect(() => {
    if (!reveal) return;
    if (untrack(() => scan)) click?.take();
    open = true;
    panel?.scrollIntoView({ block: 'start' });
  });

  async function upload(files: FileList | null | undefined) {
    const pdfs = [...(files as FileList)];
    if (!pdfs.length) return;
    uploading = true;
    uploadMsg = '';
    uploadErrors = [];
    const form = new FormData();
    if (target) form.append('supplement_of', target);
    for (const f of pdfs) form.append('file', f, f.name);
    try {
      const r = await fetch('/api/ingest/upload', { method: 'POST', body: form });
      const d = (await r.json()) as UploadAnswer & Partial<ApiError>;
      if (!r.ok) throw new Error(d.error || 'HTTP ' + String(r.status));
      uploadErrors = d.errors;
      uploadMsg = d.saved.length ? `Added ${String(d.saved.length)} PDF(s)` : '';
      for (const p of d.saved) picked[p] = true;
      await rescan();
    } catch (e) {
      uploadErrors = [{ name: '', error: errorText(e) }];
    } finally {
      uploading = false;
    }
  }

  // The bin of a row: the PDF goes to the OS Recycle Bin (restorable from Explorer).
  async function remove(r: ScanRow) {
    if (!confirm(`Move ${r.name} to the Recycle Bin? It is not converted yet, so this is its only copy here.`)) return;
    removing = r.pdf;
    removeErr = '';
    try {
      const res = await fetch('/api/ingest/remove', {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ pdf: r.pdf }),
      });
      const d = (await res.json()) as Partial<PdfRemoved & ApiError>;
      if (!res.ok) throw new Error(d.error || 'HTTP ' + String(res.status));
      // eslint-disable-next-line @typescript-eslint/no-dynamic-delete -- the row's key in the tick map
      delete picked[r.pdf];
      await rescan();
    } catch (e) {
      removeErr = `${r.name}: ${errorText(e)}`;
    } finally {
      removing = '';
    }
  }

  let rows = $derived(scan ? [...scan.papers, ...scan.supplements] : []);
  let chosen = $derived(rows.filter((r) => picked[r.pdf]));
  let chosenPages = $derived(chosen.reduce((n, r) => n + (r.pages ?? 0), 0));
  let chosenUsd = $derived(chosen.reduce((n, r) => n + (r.usd ?? 0), 0));
  let unknown = $derived(chosen.filter((r) => r.pages == null).length);

  async function convert() {
    starting = true;
    startErr = '';
    try {
      const r = await fetch('/api/ingest/start', {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ pdfs: chosen.map((r) => r.pdf) }),
      });
      const d = (await r.json()) as Partial<IngestStarted & ApiError>;
      if (!r.ok) throw new Error(d.error || 'HTTP ' + String(r.status));
      if (d.warnings?.length) startErr = d.warnings.join('; ');
      picked = {};
      doneSeen = new Set();
      await refreshStatus();
    } catch (e) {
      startErr = errorText(e);
    } finally {
      starting = false;
    }
  }

  const groups: [string, string][] = [
    ['processing', 'Processing'],
    ['queued', 'To come'],
    ['done', 'Done'],
    ['duplicate', 'Duplicate'],
    ['failed', 'Failed'],
    ['interrupted', 'Interrupted'],
  ];
  const tone: Record<string, string> = {
    processing: 'bg-indigo-100 text-indigo-800 dark:bg-indigo-900/50 dark:text-indigo-200',
    queued: 'bg-slate-100 text-slate-700 dark:bg-slate-800 dark:text-slate-300',
    done: 'bg-emerald-100 text-emerald-800 dark:bg-emerald-900/50 dark:text-emerald-200',
    duplicate: 'bg-amber-100 text-amber-900 dark:bg-amber-900/50 dark:text-amber-200',
    failed: 'bg-rose-100 text-rose-800 dark:bg-rose-900/50 dark:text-rose-200',
    interrupted: 'bg-rose-100 text-rose-800 dark:bg-rose-900/50 dark:text-rose-200',
  };
  let entries = $derived(status?.run?.entries ?? []);
  // PDFs of the live run: not removable (the server refuses them too).
  let busy = $derived(new Set(status?.live ? entries.filter((e) => e.state === 'queued' || e.state === 'processing').map((e) => e.pdf) : []));
  let counts = $derived<Record<string, number>>(Object.fromEntries(groups.map(([k]) => [k, entries.filter((e) => e.state === k).length])));
  const short = (p: string) => p.split('/').pop();
</script>

{#snippet table(title: string, list: ScanRow[])}
  {#if list.length}
    <h3 class="mt-3 mb-1 text-sm font-semibold text-slate-700 dark:text-slate-200">{title}</h3>
    <table class="w-full text-sm">
      <thead class="text-left text-slate-500 dark:text-slate-400">
        <tr><th class="w-8"></th><th>PDF</th><th>Folder</th><th class="text-right">Pages</th><th class="text-right">MiB</th><th class="text-right">USD</th><th>Note</th><th class="w-8"></th></tr>
      </thead>
      <tbody>
        {#each list as r (r.pdf)}
          <tr class="border-t border-slate-100 dark:border-slate-800">
            <td><input type="checkbox" bind:checked={picked[r.pdf]} aria-label="Convert {r.name}" /></td>
            <td class="max-w-[28rem] truncate font-mono" title={r.pdf}>{r.name}</td>
            <td class="max-w-[20rem] truncate" title={r.folder}>{r.folder === 'papers' ? '—' : r.folder}</td>
            <td class="text-right tabular-nums">{r.pages ?? '?'}</td>
            <td class="text-right tabular-nums">{r.mib}</td>
            <td class="text-right tabular-nums">{r.usd ?? '?'}</td>
            <td class="text-amber-700 dark:text-amber-300">{r.note}</td>
            <td>
              <button class="rounded p-1 text-slate-500 hover:bg-rose-50 hover:text-rose-700 disabled:opacity-40 disabled:hover:bg-transparent dark:text-slate-400 dark:hover:bg-rose-950/60 dark:hover:text-rose-300"
                disabled={busy.has(r.pdf) || removing !== ''}
                title={busy.has(r.pdf) ? 'In the live Ingest run' : 'Move to the Recycle Bin'}
                aria-label="Remove {r.name}"
                onclick={() => remove(r)}>
                <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="currentColor" class="size-4" aria-hidden="true"><path fill-rule="evenodd" d="M8.75 1A2.75 2.75 0 0 0 6 3.75v.443c-.795.077-1.584.176-2.365.298a.75.75 0 1 0 .23 1.482l.149-.022.841 10.518A2.75 2.75 0 0 0 7.596 19h4.807a2.75 2.75 0 0 0 2.742-2.53l.841-10.52.149.023a.75.75 0 0 0 .23-1.482A41.03 41.03 0 0 0 14 4.193V3.75A2.75 2.75 0 0 0 11.25 1h-2.5ZM10 4c.84 0 1.673.025 2.5.075V3.75c0-.69-.56-1.25-1.25-1.25h-2.5c-.69 0-1.25.56-1.25 1.25v.325C8.327 4.025 9.16 4 10 4ZM8.58 7.72a.75.75 0 0 0-1.5.06l.3 7.5a.75.75 0 1 0 1.5-.06l-.3-7.5Zm4.34.06a.75.75 0 1 0-1.5-.06l-.3 7.5a.75.75 0 1 0 1.5.06l.3-7.5Z" clip-rule="evenodd" /></svg>
              </button>
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}
{/snippet}

<div class={open || status?.live ? "mb-4" : ""} bind:this={panel}>
  {#if status?.live && !open}
    <span class="badge">Ingest run: {counts.done + counts.duplicate + counts.failed} / {entries.length} handled</span>
  {/if}

  {#if open}
    <div class="card p-4">
      <div class="mb-3 flex items-center gap-3">
        <h2 class="m-0">Add papers</h2>
        {#if status?.live}
          <span class="badge">Ingest run: {counts.done + counts.duplicate + counts.failed} / {entries.length} handled</span>
        {/if}
        <button class="btn ml-auto" onclick={() => (open = false)}>Close</button>
      </div>
      {#if status?.lock}
        <p class="warn">
          The Data root is locked by {status.lock.machine}: a {status.lock.kind} run started {status.lock.started}.
          A new run is refused while that run is live; a lock left by a dead run of this machine is taken over (<code>literarthur tasks unlock --force</code> for another machine's lock whose run is gone).
        </p>
      {/if}
      <div class="flex flex-wrap items-center gap-3">
        <button class="btn" onclick={() => rescan()} disabled={scanning}>{scanning ? 'Scanning...' : 'Scan papers/'}</button>
        <label class="flex items-center gap-2 text-sm">
          Upload as
          <select bind:value={target} class="max-w-[22rem]">
            <option value="">new paper(s)</option>
            {#each papers as p (p.folder)}<option value={p.folder}>supplement of {p.key}</option>{/each}
          </select>
        </label>
        <label class="btn cursor-pointer">
          {uploading ? 'Uploading...' : 'Choose PDFs...'}
          <input type="file" accept="application/pdf,.pdf" multiple class="hidden" disabled={uploading}
            onchange={(e) => { void upload(e.currentTarget.files); e.currentTarget.value = ''; }} />
        </label>
        {#if uploadMsg}<small class="text-emerald-700 dark:text-emerald-300">{uploadMsg}</small>{/if}
      </div>
      <div
        role="region"
        aria-label="Drop PDFs here"
        class="mt-3 rounded-lg border-2 border-dashed p-4 text-center text-sm {dragging ? 'border-indigo-500 bg-indigo-50 dark:bg-indigo-950/40' : 'border-slate-300 text-slate-500 dark:border-slate-700 dark:text-slate-400'}"
        ondragover={(e) => { e.preventDefault(); dragging = true; }}
        ondragleave={() => (dragging = false)}
        ondrop={(e) => { e.preventDefault(); dragging = false; void upload((e.dataTransfer as DataTransfer).files); }}>
        Drop PDFs here ({target ? 'supplement of the chosen paper' : 'new papers'})
      </div>
      {#each uploadErrors as u, i (i)}<p class="err mt-1">{u.name ? u.name + ': ' : ''}{u.error}</p>{/each}

      {#if scanFailure}
        <p class="err mt-3">Cannot scan: {scanFailure}</p>
      {:else if scan}
        {#if !rows.length}
          <p class="mt-3">No loose PDFs or supplements found in papers/.</p>
        {/if}
        {#if scan.expired?.length}
          <p class="warn mt-3">Moved to the Recycle Bin (uploaded over 30 days ago, never converted): {scan.expired.map(short).join(', ')}</p>
        {/if}
        {#each scan.expire_warnings ?? [] as w, i (i)}<p class="err mt-2">{w}</p>{/each}
        {@render table('Loose papers', scan.papers)}
        {@render table('Supplements (converted into their paper folder)', scan.supplements)}
        {#if scan.backfill.length}
          <p class="warn mt-2">Needs backfill (no card.md, run /ingest-papers from the CLI): {scan.backfill.join(', ')}</p>
        {/if}
        {#if rows.length}
          <div class="mt-3 flex flex-wrap items-center gap-3 border-t border-slate-200 pt-3 dark:border-slate-700">
            <span class="text-sm">
              {chosen.length} selected: {chosenPages} pages, about USD {chosenUsd.toFixed(2)} of OCR at USD {scan.rate} / 1000 pages{unknown ? ` (${String(unknown)} with unknown page count)` : ''},
              plus at most USD {scan.budget} of agent per PDF (USD {(scan.budget * chosen.length).toFixed(2)} in all).
            </span>
            <button class="btn btn-primary ml-auto" disabled={!chosen.length || starting || status?.live} onclick={convert}
              title={status?.live ? 'An Ingest run is live' : ''}>{starting ? 'Starting...' : 'Convert'}</button>
          </div>
        {/if}
      {/if}
      {#if removeErr}<p class="err mt-2">Cannot remove {removeErr}</p>{/if}
      {#if startErr}<p class="err mt-2">{startErr}</p>{/if}

      {#if status?.run}
        <div class="mt-4 border-t border-slate-200 pt-3 dark:border-slate-700">
          <div class="flex flex-wrap items-center gap-2">
            <h3 class="text-sm font-semibold text-slate-700 dark:text-slate-200">
              {status.live ? 'Ingest run in progress' : 'Last Ingest run'} <small class="font-normal">started {status.run.started}</small>
            </h3>
            {#each groups as [k, label], i (i)}
              {#if counts[k]}<span class="rounded-full px-2 text-xs {tone[k]}">{label} {counts[k]}</span>{/if}
            {/each}
            <button class="btn ml-auto" onclick={() => (showLog = !showLog)}>{showLog ? 'Hide log' : 'Show log'}</button>
          </div>
          {#each groups as [k, label], i (i)}
            {#if counts[k]}
              <h4 class="mt-2 text-xs font-semibold tracking-wide text-slate-500 uppercase dark:text-slate-400">{label}</h4>
              <ul class="list-none p-0">
                {#each entries.filter((e) => e.state === k) as e (e.pdf)}
                  <li class="flex flex-wrap items-baseline gap-2 py-0.5 text-sm">
                    <span class="rounded px-1.5 text-xs {tone[k]}">{e.kind === 'si' ? 'SI' : 'paper'}</span>
                    <span class="font-mono" title={e.pdf}>{short(e.pdf)}</span>
                    {#if e.folder && e.folder !== e.target}<span class="text-slate-500">→ {e.folder}</span>{/if}
                    {#if e.target}<span class="text-slate-500">(supplement of {e.target})</span>{/if}
                    {#if k === 'processing' && e.step}<span class="text-indigo-700 dark:text-indigo-300">{e.step}</span>{/if}
                    {#if e.error}<span class="text-rose-700 dark:text-rose-300">{e.error}</span>{/if}
                  </li>
                {/each}
              </ul>
            {/if}
          {/each}
          {#if status.run.final}
            <p class="{status.run.final.ok ? 'text-emerald-700 dark:text-emerald-300' : 'err'} mt-2 text-sm">
              {status.run.final.ok ? 'Index, bib, db and check: OK. Changes are left uncommitted for you to review.' : 'Final steps did not pass:'}
            </p>
            {#if !status.run.final.ok}<pre class="text max-h-60">{status.run.final.output}</pre>{/if}
          {/if}
          {#if showLog}
            <small class="font-mono">{status.run.log}</small>
            <pre class="text max-h-80">{status.log || '(empty)'}</pre>
          {/if}
        </div>
      {/if}
    </div>
  {/if}
</div>
