<script lang="ts">
  import { applyTheme } from '../theme.js';
  import { errorText } from '../shared/errors.js';
  import type { SettingsView, Viewer, WordPaneView } from '../generated/api.js';
  import type { Check, SettingsControls, Views } from '../screen/index.js';
  import { FIXED } from '../collections/collections.js';
  // This desktop's machine settings, env/<MACHINE>/settings.toml (ADR 0002).
  // views: the registry of the agent's screen commands (src/screen; desktop only).
  // onsettings: the side bar's hidden entries as the server last saved or read them.
  interface Props {
    views?: Views | null;
    onsettings?: (hidden: string[]) => void;
  }
  let { views = null, onsettings }: Props = $props();

  /** What `PUT /api/settings` answers: the view, or an error body (`{error}`, with the view's problems on a refusal). */
  type SaveAnswer = Partial<SettingsView>;

  /** An API key's state (`merlit apikeys status`); never its value. */
  interface KeyInfo {
    label: string;
    env: string;
    set: boolean;
    source?: string | null;
  }
  type KeyMap = Partial<Record<string, KeyInfo>>;

  /** The Crossref access (`merlit crossref status --json`). */
  interface Crossref {
    mode: string;
    label: string;
    mailto?: string | null;
    mailto_source?: string | null;
    mailto_env: string;
    key_set: boolean;
    key_source?: string | null;
    key_env: string;
    warnings?: string[] | null;
  }

  /** The Crossref connection test (`merlit crossref test --json`). */
  interface CrossrefTest {
    ok: boolean;
    message: string;
    status?: number | null;
    rate_limit?: string | null;
    interval?: string | null;
    concurrency?: string | null;
  }

  /** The OpenAlex connection test (`merlit openalex test --json`). */
  interface OpenAlexTest {
    ok: boolean;
    state: string;
    message: string;
  }

  /** The form; a number input holds null while it is empty. */
  interface Form {
    pdfcraft_exe: string;
    digiplot_exe: string;
    default_ocr_cap: number | null;
    ingest_budget_usd: number | null;
    theme: string;
    viewers: Viewer[];
    side_bar_hidden: string[];
  }

  // A rejection reason as text: its message, else the reason itself.
  const reasonText = (r: unknown) => String((r as { message?: unknown } | null | undefined)?.message || r);

  let view = $state<SettingsView | null>(null); // { machine, file, settings, problems, default_pdfcraft }
  let filled = ''; // the form as last filled from the server, to tell what is typed and not saved
  let form = $state<Form>({ pdfcraft_exe: '', digiplot_exe: '', default_ocr_cap: 0, ingest_budget_usd: 3, theme: 'system', viewers: [], side_bar_hidden: [] });
  let failure = $state('');
  let saving = $state(false);
  let saveError = $state('');
  let saved = $state(false);

  function fill(v: SettingsView) {
    view = v;
    dataRootInput = v.config_data_root ?? '';
    form = {
      pdfcraft_exe: v.settings.pdfcraft_exe ?? '',
      digiplot_exe: v.settings.digiplot_exe ?? '',
      default_ocr_cap: v.settings.default_ocr_cap ?? 0,
      ingest_budget_usd: v.settings.ingest_budget_usd ?? 3,
      theme: v.settings.theme ?? 'system',
      viewers: (v.settings.viewers ?? []).map((x) => ({ ...x })),
      side_bar_hidden: [...(v.settings.side_bar_hidden ?? [])].sort(),
    };
    filled = JSON.stringify(form);
    onsettings?.([...form.side_bar_hidden]);
  }

  // The Word pane (`merlit word enable|disable|status`); Windows only. Turning it on waits for the user's answer to a
  // window of Windows, for two minutes at most.
  let word = $state<WordPaneView | null>(null);
  let wordChange = $state<'' | 'on' | 'off'>(''); // the change this page waits for
  let wordError = $state('');
  let wordDone = $state('');
  const wordBusy = $derived(!!wordChange || !!word?.busy);
  const wordMissing = $derived(
    !word?.turned_on ? [] : [
      !word.certificate && !word.ends_soon && 'its certificate is not trusted',
      !word.registered && 'Word does not know it',
      !word.sign_in && 'it does not start at sign-in',
      !word.running && 'its service does not run',
    ].filter((x) => x !== false),
  );

  async function loadWord() {
    word = await keyCall<WordPaneView>('GET', '/api/settings/word');
  }

  $effect(() => {
    loadWord().catch((e: unknown) => (wordError = errorText(e)));
  });

  // A change that another page started, or this one before a reload: look until it ends.
  $effect(() => {
    if (!word?.busy || wordChange) return;
    const timer = setInterval(() => {
      loadWord().catch((e: unknown) => (wordError = errorText(e)));
    }, 2000);
    return () => { clearInterval(timer); };
  });

  async function changeWord(on: boolean) {
    wordChange = on ? 'on' : 'off';
    wordError = '';
    wordDone = '';
    try {
      word = await keyCall<WordPaneView>('PUT', '/api/settings/word', { on });
      wordDone = on ? 'Done. Start Word again and choose Home > Add-ins > Merlit. Word may ask for this after each start.' : 'Done. Documents keep their citations.';
    } catch (e) {
      wordError = errorText(e);
      await loadWord().catch(() => undefined); // the reason above says more
    } finally {
      wordChange = '';
    }
  }

  let firstLoad: Promise<unknown> | undefined;
  $effect(() => {
    firstLoad = fetch('/api/settings')
      .then(async (r) => {
        const d = (await r.json()) as SettingsView & { error?: string };
        if (!r.ok) throw new Error(d.error || 'HTTP ' + String(r.status));
        fill(d);
      })
      .catch((e: unknown) => (failure = errorText(e)));
  });

  // API keys (ADR 0005): kept in the OS keyring by `merlit apikeys`; the server never sends a value.
  let keys = $state<KeyMap | null>(null); // { name: { label, env, set, source } }
  let keysFailure = $state('');
  let keyInput = $state<Partial<Record<string, string>>>({});
  let keyBusy = $state('');
  let keyError = $state<Partial<Record<string, string>>>({});

  async function keyCall<T>(method: string, url: string, body?: object): Promise<T> {
    const r = await fetch(url, body === undefined ? { method } : {
      method,
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(body),
    });
    const d = (await r.json()) as T & { error?: string };
    if (!r.ok) throw new Error(d.error || 'HTTP ' + String(r.status));
    return d;
  }

  $effect(() => {
    keyCall<KeyMap>('GET', '/api/keys')
      .then((d) => (keys = d))
      .catch((e: unknown) => (keysFailure = errorText(e)));
  });

  // Called from a key's field, which shows only for a key of the list.
  async function changeKey(name: string, clear: boolean) {
    if (clear && !confirm(`Remove the ${((keys as KeyMap)[name] as KeyInfo).label} from the OS keyring?`)) return;
    keyBusy = name;
    keyError = { ...keyError, [name]: '' };
    try {
      const d = clear
        ? await keyCall<KeyInfo>('DELETE', `/api/keys/${name}`)
        : await keyCall<KeyInfo>('PUT', `/api/keys/${name}`, { value: keyInput[name] ?? '' });
      keys = { ...keys, [name]: d };
      keyInput = { ...keyInput, [name]: '' };
      if (name === 'crossref') loadCrossref(); // the key decides the Crossref pool
      if (name === 'openalex') oaReport = null; // the last test no longer describes the key
    } catch (e) {
      keyError = { ...keyError, [name]: errorText(e) };
    } finally {
      keyBusy = '';
    }
  }

  // Crossref access (`merlit crossref`): the pool is Metadata Plus with the API key, else Polite with a
  // Contact e-mail (crossref_mailto in the machine settings, ADR 0006), else Public.
  const POOL_TEXT: Partial<Record<string, string>> = {
    plus: 'Metadata Plus: the paid API key is sent with each request.',
    polite: 'Polite: the Contact e-mail is sent with each request (free, no account).',
    public: 'Public: no e-mail, no key. Set a Contact e-mail for the free Polite pool.',
  };
  let crossref = $state<Crossref | null>(null); // { mode, label, mailto, mailto_source, mailto_env, key_set, key_source, key_env, warnings }
  let crossrefFailure = $state('');
  let mailtoInput = $state('');
  let mailtoBusy = $state(false);
  let mailtoError = $state('');
  let testBusy = $state(false);
  let testReport = $state<CrossrefTest | null>(null); // { ok, mode, label, pool, status, rate_limit, interval, concurrency, key_rejected, message }
  let testError = $state('');

  function showCrossref(d: Crossref) {
    crossref = d;
    // The settings are the source only when they hold an e-mail.
    mailtoInput = d.mailto_source === 'settings' ? (d.mailto as string) : '';
  }

  function loadCrossref() {
    crossrefFailure = '';
    keyCall<Crossref>('GET', '/api/crossref')
      .then(showCrossref)
      .catch((e: unknown) => (crossrefFailure = errorText(e)));
  }

  $effect(() => {
    loadCrossref();
  });

  async function saveMailto(clear: boolean) {
    if (clear && !confirm('Remove the Contact e-mail? Crossref is then asked through its Public pool.')) return;
    mailtoBusy = true;
    mailtoError = '';
    testReport = null;
    try {
      showCrossref(await keyCall<Crossref>('PUT', '/api/crossref/mailto', { value: clear ? '' : mailtoInput }));
    } catch (e) {
      mailtoError = errorText(e);
    } finally {
      mailtoBusy = false;
    }
  }

  // OpenAlex (`merlit openalex`): whether the API key is set and accepted.
  let oaReport = $state<OpenAlexTest | null>(null); // { ok, state, key_set, key_source, status, budget_usd, remaining_usd, resets_at, message }
  let oaError = $state('');

  // Test connection: one request to each service, side by side; one failing does not hide the other.
  async function testConnection() {
    testBusy = true;
    testError = '';
    testReport = null;
    oaError = '';
    oaReport = null;
    const [cr, oa] = await Promise.allSettled([
      keyCall<CrossrefTest>('POST', '/api/crossref/test'),
      keyCall<OpenAlexTest>('POST', '/api/openalex/test'),
    ]);
    if (cr.status === 'fulfilled') testReport = cr.value;
    else testError = reasonText(cr.reason);
    if (oa.status === 'fulfilled') oaReport = oa.value;
    else oaError = reasonText(oa.reason);
    testBusy = false;
  }

  async function save() {
    saving = true;
    saveError = '';
    saved = false;
    try {
      const r = await fetch('/api/settings', {
        method: 'PUT',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({
          pdfcraft_exe: form.pdfcraft_exe,
          digiplot_exe: form.digiplot_exe,
          default_ocr_cap: Math.max(0, Math.floor(Number(form.default_ocr_cap) || 0)),
          ingest_budget_usd: Number(form.ingest_budget_usd) || 3,
          theme: form.theme,
          viewers: form.viewers,
          side_bar_hidden: form.side_bar_hidden,
        }),
      });
      const d = (await r.json()) as SaveAnswer;
      if (!r.ok) {
        // Save shows once the settings have loaded.
        if (d.problems) view = { ...(view as SettingsView), problems: d.problems };
        throw new Error(d.error || 'HTTP ' + String(r.status));
      }
      // A saved answer is the full view.
      fill(d as SettingsView);
      applyTheme(d.settings?.theme);
      saved = true;
    } catch (e) {
      saveError = errorText(e);
    } finally {
      saving = false;
    }
  }

  // The Data root, named in the User config (`merlit settings set-data`); a server keeps its own root until it restarts.
  let dataRootInput = $state('');
  let dataRootBusy = $state(false);
  let dataRootError = $state('');
  let dataRootSaved = $state(false);

  async function saveDataRoot() {
    dataRootBusy = true;
    dataRootError = '';
    dataRootSaved = false;
    try {
      const d = await keyCall<SettingsView>('PUT', '/api/settings/data-root', { path: dataRootInput });
      view = d;
      dataRootInput = d.config_data_root ?? '';
      dataRootSaved = true;
    } catch (e) {
      dataRootError = errorText(e);
    } finally {
      dataRootBusy = false;
    }
  }

  function typedAndNotSaved() {
    if (!view) return false;
    const savedMailto = crossref?.mailto_source === 'settings' ? crossref.mailto : '';
    return (
      saving ||
      mailtoBusy ||
      !!keyBusy ||
      dataRootBusy ||
      wordBusy ||
      dataRootInput.trim() !== (view.config_data_root ?? '') ||
      JSON.stringify(form) !== filled ||
      Object.values(keyInput).some((v) => (v ?? '').trim()) ||
      (!!crossref && mailtoInput.trim() !== savedMailto)
    );
  }

  const controls: SettingsControls & { state(): Record<string, never> } = {
    ready: () => firstLoad as Promise<void>,
    state: () => ({}),
    // The menu saved the theme: the form and what counts as saved follow, nothing else typed is touched.
    themed(theme) {
      form.theme = theme;
      if (filled) filled = JSON.stringify({ ...(JSON.parse(filled) as Form), theme });
    },
    unsaved: () => (typedAndNotSaved() ? 'the Settings view has unsaved input' : null),
    // Loads the settings again, unless something typed here is not saved.
    async refresh(check: Check) {
      const keepInput = () => {
        check();
        if (typedAndNotSaved()) {
          const why = 'the Settings view has unsaved input';
          throw Object.assign(new Error('it would discard unsaved input: ' + why), { refused: true });
        }
      };
      keepInput();
      const [s, k, c] = await Promise.allSettled([
        keyCall<SettingsView>('GET', '/api/settings'),
        keyCall<KeyMap>('GET', '/api/keys'),
        keyCall<Crossref>('GET', '/api/crossref'),
      ]);
      if (s.status === 'rejected') throw s.reason;
      keepInput();
      fill(s.value);
      failure = '';
      if (k.status === 'fulfilled') keys = k.value;
      if (c.status === 'fulfilled') showCrossref(c.value);
      await loadWord().catch((e: unknown) => (wordError = errorText(e)));
    },
  };
  $effect(() => views?.register('settings', controls));
</script>

{#if failure}
  <p class="err">Cannot load the settings: {failure}</p>
{:else if !view}
  <p>Loading...</p>
{:else}
  <div class="card max-w-3xl p-6">
    <p class="mb-5 text-slate-600 dark:text-slate-300">
      Settings of this desktop, <strong>{view.machine}</strong>, saved in <code>{view.file}</code>
      (one file per machine in the Data root). Every tool reads them.
    </p>
    <div class="flex flex-col gap-5">
      <div class="flex flex-col gap-1.5">
        <span class="font-medium text-slate-800 dark:text-slate-100">Data root</span>
        <small>
          The folder that holds the base, named in the User config <code>{view.config_file}</code>. This server runs on
          <code>{view.data_root}</code>; a change applies when the Dashboard restarts.
        </small>
        <div class="flex gap-2">
          <input type="text" class="w-full font-mono" bind:value={dataRootInput} placeholder="folder of the base" />
          <button class="btn shrink-0" disabled={dataRootBusy || !dataRootInput.trim()} onclick={saveDataRoot}>Set</button>
        </div>
        {#if dataRootError}<p class="err">{dataRootError}</p>{/if}
        {#if dataRootSaved}<small>Saved in the User config.</small>{/if}
      </div>
      <div class="flex flex-col gap-1.5">
        <span class="font-medium text-slate-800 dark:text-slate-100">PdfCraft executable</span>
        <div class="flex gap-2">
          <input type="text" class="w-full font-mono" bind:value={form.pdfcraft_exe} placeholder={view.default_pdfcraft} />
          {#if !form.pdfcraft_exe}
            <button class="btn shrink-0" onclick={() => (form.pdfcraft_exe = (view as SettingsView).default_pdfcraft)}>Use default</button>
          {/if}
        </div>
        {#if view.problems.pdfcraft_exe}<p class="err">{view.problems.pdfcraft_exe}</p>{/if}
      </div>
      <div class="flex flex-col gap-1.5">
        <span class="font-medium text-slate-800 dark:text-slate-100">digiplot executable</span>
        <small>Started by <code>merlit figures open</code> on a paper's figures.</small>
        <input type="text" class="w-full font-mono" bind:value={form.digiplot_exe} placeholder="path to digiplot.exe" />
        {#if view.problems.digiplot_exe}<p class="err">{view.problems.digiplot_exe}</p>{/if}
      </div>
      <div class="flex flex-col gap-1.5">
        <span class="font-medium text-slate-800 dark:text-slate-100">Other PDF viewers</span>
        <small>Listed in the paper view's "Open with" menu, next to PdfCraft and the system default.</small>
        {#each form.viewers as v, i (i)}
          <div class="flex gap-2">
            <input type="text" class="w-40" bind:value={v.name} placeholder="name, e.g. Acrobat" />
            <input type="text" class="w-full font-mono" bind:value={v.exe} placeholder="C:\Program Files\Adobe\Acrobat DC\Acrobat\Acrobat.exe" />
            <button class="btn shrink-0" aria-label="Remove this viewer" onclick={() => form.viewers.splice(i, 1)}>Remove</button>
          </div>
        {/each}
        <button class="btn w-fit" onclick={() => form.viewers.push({ name: '', exe: '' })}>Add a viewer</button>
        {#if view.problems.viewers}<p class="err">{view.problems.viewers}</p>{/if}
      </div>
      <div class="flex flex-col gap-1.5">
        <span class="font-medium text-slate-800 dark:text-slate-100">Default OCR page cap</span>
        <input type="number" min="0" step="1" class="w-28" bind:value={form.default_ocr_cap} />
        <small>Pre-fills the Tasks view. 0 spends no Mistral credits.</small>
      </div>
      <div class="flex flex-col gap-1.5">
        <span class="font-medium text-slate-800 dark:text-slate-100">Ingest agent budget (USD per PDF)</span>
        <input type="number" min="0.1" max="100" step="0.5" class="w-28" bind:value={form.ingest_budget_usd} />
        <small>Most the headless ingest agent may spend on one PDF (Library, Add papers), on top of the OCR cost.</small>
        {#if view.problems.ingest_budget_usd}<p class="err">{view.problems.ingest_budget_usd}</p>{/if}
      </div>
      <div class="flex flex-col gap-1.5">
        <span class="font-medium text-slate-800 dark:text-slate-100">Theme</span>
        <select class="w-40" bind:value={form.theme}>
          <option value="system">System</option>
          <option value="light">Light</option>
          <option value="dark">Dark</option>
        </select>
        {#if view.problems.theme}<p class="err">{view.problems.theme}</p>{/if}
        <small>System follows the operating system's light or dark mode.</small>
      </div>
      <div class="flex flex-col gap-1.5">
        <span class="font-medium text-slate-800 dark:text-slate-100">Side bar</span>
        <small>Which entries the side bar shows above the collections.</small>
        {#each FIXED as f (f.entry)}
          <label class="flex items-center gap-2">
            <input
              type="checkbox"
              role="switch"
              checked={!form.side_bar_hidden.includes(f.entry)}
              onchange={(e) => {
                const shown = e.currentTarget.checked;
                form.side_bar_hidden = shown
                  ? form.side_bar_hidden.filter((x) => x !== f.entry)
                  : [...form.side_bar_hidden, f.entry].sort(); // one order, so that off and on again is no change
              }} />
            {f.name}
          </label>
        {/each}
        {#if view.problems.side_bar_hidden}<p class="err">{view.problems.side_bar_hidden}</p>{/if}
      </div>
      <div class="flex items-center gap-3">
        <button class="btn btn-primary" disabled={saving} onclick={save}>{saving ? 'Saving...' : 'Save'}</button>
        {#if saved}<span class="ok">Saved.</span>{/if}
      </div>
      {#if saveError}<p class="err">Not saved: {saveError}</p>{/if}
    </div>
  </div>

  {#if word ? word.available : wordError}
    <div class="card mt-6 max-w-3xl p-6">
      <h2 class="m-0 mb-2">Word pane</h2>
      <p class="mb-5 text-slate-600 dark:text-slate-300">
        Cite the papers of this library in Word, from a pane beside the document. A small service on this computer serves
        it, also while Merlit is closed. Agents cannot change this setting.
      </p>
      <div class="flex flex-col gap-3">
        {#if word}
          <label class="flex items-center gap-2">
            <input
              type="checkbox"
              role="switch"
              checked={word.turned_on}
              disabled={wordBusy}
              onchange={(e) => {
                const box = e.currentTarget;
                // a change that fails leaves the switch as the pane is
                void changeWord(box.checked).then(() => (box.checked = !!word?.turned_on));
              }} />
            Word pane for this Windows account
            {#if wordBusy}<span class="text-slate-500">changing</span>
            {:else if word.complete || (word.ends_soon && !wordMissing.length)}<span class="ok">on</span>
            {:else if word.turned_on}<span class="warn">on, but not complete</span>
            {:else}<span class="text-slate-500">off</span>{/if}
          </label>
          <small>
            Windows asks you to confirm the certificate "Merlit Word pane (localhost)", when it is added and when it is removed:
            answer Yes. It is made on this computer and serves only the pane.
          </small>
          {#if !wordBusy && word.turned_on && word.ends_soon}
            <div class="flex items-center gap-3">
              <span class="warn">Renew the certificate: after {word.expires} Word no longer shows the pane.</span>
              <button class="btn shrink-0" onclick={() => { void changeWord(true); }}>Renew</button>
            </div>
          {:else if !wordBusy && wordMissing.length}
            <div class="flex items-center gap-3">
              <span class="warn">Not complete: {wordMissing.join('; ')}.</span>
              <button class="btn shrink-0" onclick={() => { void changeWord(true); }}>Repair</button>
            </div>
          {/if}
          {#if !wordBusy}{#each word.notes as note, i (i)}<p class="warn m-0">{note}</p>{/each}{/if}
        {/if}
        <div role="status">
          {#if wordBusy}
            <p class="warn m-0">
              {wordChange === 'on' ? 'Turning the Word pane on.' : wordChange === 'off' ? 'Turning the Word pane off.' : 'The Word pane is being changed.'}
              Answer the window of Windows; it can be behind this one. Merlit waits two minutes for it.
            </p>
          {:else if wordDone}<p class="ok m-0">{wordDone}</p>{/if}
        </div>
        {#if wordError}<p class="err m-0" role="alert">{wordError}</p>{/if}
      </div>
    </div>
  {/if}

  {#snippet keyField(name: string, label?: string)}
    {@const k = (keys as KeyMap)[name] as KeyInfo}
    <div class="flex flex-col gap-1.5">
      <span class="font-medium text-slate-800 dark:text-slate-100">
        {label ?? k.label}
        {#if k.set}<span class="ok ml-2 font-normal">set ({k.source === 'env' ? `env var ${k.env}` : 'keyring'})</span>
        {:else}<span class="ml-2 font-normal text-slate-500">not set</span>{/if}
      </span>
      {#if k.source === 'env'}
        <small>Set by the environment variable <code>{k.env}</code>; unset it to manage the key here.</small>
      {:else}
        <div class="flex gap-2">
          <input type="password" class="w-full font-mono" autocomplete="off" bind:value={keyInput[name]}
            placeholder={k.set ? 'paste a new key to replace it' : 'paste the key'} />
          <button class="btn shrink-0" disabled={keyBusy === name || !(keyInput[name] ?? '').trim()}
            onclick={() => { void changeKey(name, false); }}>{k.set ? 'Replace' : 'Save'}</button>
          {#if k.set}
            <button class="btn shrink-0" disabled={keyBusy === name} onclick={() => { void changeKey(name, true); }}>Clear</button>
          {/if}
        </div>
      {/if}
      {#if keyError[name]}<p class="err">{keyError[name]}</p>{/if}
    </div>
  {/snippet}

  <div class="card mt-6 max-w-3xl p-6">
    <h2 class="m-0 mb-2">External services</h2>
    <p class="mb-5 text-slate-600 dark:text-slate-300">
      What the Authors view's fetch and the paper ingestion send to OpenAlex and Crossref; all of it is optional.
      API keys are kept in this desktop's OS keyring, never in a file of the repository; a value set by an
      environment variable is shown read-only.
    </p>
    {#if keysFailure}
      <p class="err">Cannot load the API keys: {keysFailure}</p>
    {:else if !keys}
      <p>Loading...</p>
    {:else}
      <div class="flex flex-col gap-6">
        {#if keys.openalex}
          <div class="flex flex-col gap-3">
            <h3 class="m-0 text-sm font-semibold text-slate-700 dark:text-slate-200">OpenAlex</h3>
            {@render keyField('openalex')}
          </div>
        {/if}
        <div class="flex flex-col gap-3">
          <h3 class="m-0 flex items-center gap-2 text-sm font-semibold text-slate-700 dark:text-slate-200">
            Crossref
            {#if crossref}<span class="badge" title="The pool Crossref is asked through">{crossref.label} pool</span>{/if}
          </h3>
          <small>
            Crossref serves the same metadata from three pools that differ only in their rate limits.
            <strong>Polite</strong> access is free and needs no account: set a contact e-mail, which Crossref receives
            with each request. <strong>Metadata Plus</strong> is a paid subscription, used when its API key is set;
            it is never required. With neither, requests use the <strong>Public</strong> pool.
          </small>
          {#if crossrefFailure}
            <p class="err">Cannot load the Crossref access: {crossrefFailure}</p>
          {:else if crossref}
            <p class="m-0 text-sm text-slate-600 dark:text-slate-300">In use: {POOL_TEXT[crossref.mode]}</p>
            {#each crossref.warnings ?? [] as w, i (i)}<p class="err">{w}</p>{/each}
            <div class="flex flex-col gap-1.5">
              <span class="font-medium text-slate-800 dark:text-slate-100">
                Contact e-mail
                {#if crossref.mailto}<span class="ok ml-2 font-normal">set ({crossref.mailto_source === 'env' ? `env var ${crossref.mailto_env}` : 'machine settings'})</span>
                {:else}<span class="ml-2 font-normal text-slate-500">not set</span>{/if}
              </span>
              {#if crossref.mailto_source === 'env'}
                <small>
                  <code>{crossref.mailto}</code>, set by the environment variable <code>{crossref.mailto_env}</code>;
                  unset it to manage the e-mail here.
                </small>
              {:else}
                <div class="flex gap-2">
                  <input type="email" class="w-full" autocomplete="email" bind:value={mailtoInput} placeholder="you@example.org" />
                  <button class="btn shrink-0"
                    disabled={mailtoBusy || !mailtoInput.trim() || mailtoInput.trim() === (crossref.mailto ?? '')}
                    onclick={() => { void saveMailto(false); }}>Save</button>
                  {#if crossref.mailto}
                    <button class="btn shrink-0" disabled={mailtoBusy} onclick={() => { void saveMailto(true); }}>Clear</button>
                  {/if}
                </div>
                <small>Saved as <code>crossref_mailto</code> in <code>{view.file}</code> (tracked; ADR 0006): it is not a secret.</small>
              {/if}
              {#if mailtoError}<p class="err">{mailtoError}</p>{/if}
            </div>
          {/if}
          {#if keys.crossref}{@render keyField('crossref', 'Metadata Plus API key (optional, paid)')}{/if}
        </div>
        <div class="flex flex-col gap-1.5">
          <div class="flex items-center gap-3">
            <button class="btn w-fit" disabled={testBusy} onclick={testConnection}>
              {testBusy ? 'Testing...' : 'Test connection'}
            </button>
            <small>
              One request to each service: Crossref's <code>x-api-pool</code> header names the pool that answered;
              OpenAlex says whether it accepts the API key.
            </small>
          </div>
          {#if testError}<p class="err m-0">Crossref: test failed: {testError}</p>{/if}
          {#if testReport}
            <p class="{testReport.ok ? 'ok' : 'err'} m-0">Crossref: {testReport.message}</p>
            {#if testReport.rate_limit || testReport.concurrency}
              <small>
                Rate limit {testReport.rate_limit ?? '?'} requests per {testReport.interval ?? '?'},
                {testReport.concurrency ?? '?'} at a time{testReport.status && testReport.status !== 200 ? ` (HTTP ${String(testReport.status)})` : ''}.
              </small>
            {/if}
          {/if}
          {#if oaError}<p class="err m-0">OpenAlex: test failed: {oaError}</p>{/if}
          {#if oaReport}
            <p class="{oaReport.ok ? 'ok' : oaReport.state === 'no_key' ? 'warn' : 'err'} m-0">OpenAlex: {oaReport.message}</p>
          {/if}
        </div>
      </div>
    {/if}
  </div>
{/if}
