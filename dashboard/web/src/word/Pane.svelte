<script lang="ts">
  import { untrack } from 'svelte';
  import { errorText } from '../shared/errors.js';
  import { chosenFrom, DEFAULT_STYLE, insertCitation, itemOf, joined, notices, readCitation, type Chosen, type Place, type Settings, type WordDocument } from './document.js';
  import { updateDocument, type Answer, type HandEdit, type Options, type Updated } from './update.js';
  import { addWork, format, health, openWork, Refused, search, styles, type Hit, type Hits, type Styles } from './service.js';
  import CitationForm from './CitationForm.svelte';
  import Convert from './Convert.svelte';
  import StylePicker from './StylePicker.svelte';

  let { opening }: { opening: Promise<WordDocument> } = $props();

  const LAST = 'merlit.word.style';

  let doc = $state.raw<WordDocument | null>(null);
  /** Why nothing can be inserted here. */
  let closed = $state('');
  let left = $state.raw<string[]>([]);
  let count = $state<number | null>(null);
  let settings = $state.raw<Settings | null>(null);

  let list = $state.raw<Styles | null>(null);
  let stylesError = $state('');
  /** The style the user chose last, for a document that names none. */
  let last = $state(remembered());
  const fallback = $derived(list?.styles.some((s) => s.id === last) ? last : DEFAULT_STYLE);
  const style = $derived(settings?.style ?? fallback);
  const styleMissing = $derived(list !== null && !list.styles.some((s) => s.id === style));

  let query = $state('');
  let found = $state.raw<Hits | null>(null);
  let searchError = $state('');

  let chosen = $state<Chosen[]>([]);
  /** The citation of the document that the form changes; null: the form makes a new one. */
  let editing = $state.raw<(Place & { byHand: boolean; before: string }) | null>(null);
  const formed = $derived(JSON.stringify(chosen.map(itemOf)));
  const dirty = $derived(editing !== null && editing.before !== formed);

  /** What is being done: one thing at a time. */
  let busy = $state<'insert' | 'save' | 'update' | 'bibliography' | 'other' | null>(null);
  const blocked = $derived(!doc || busy !== null || styleMissing);
  let failed = $state('');
  let done = $state('');
  let notes = $state.raw<string[]>([]);
  let asked = $state.raw<HandEdit[]>([]);
  let unknown = $state.raw<Updated['unknown']>([]);
  /** What the service said to each work that the user wanted to add, by its key. */
  let refused = $state<Partial<Record<string, { why: string; likely: boolean }>>>({});

  function remembered(): string {
    try {
      return localStorage.getItem(LAST) ?? '';
    } catch {
      return '';
    }
  }
  function remember(id: string): void {
    last = id;
    try {
      localStorage.setItem(LAST, id);
    } catch {
      // only the next document starts without it
    }
  }

  async function readStyles(): Promise<void> {
    try {
      list = await styles();
      stylesError = '';
    } catch (e) {
      stylesError = `The styles cannot be read: ${errorText(e)}`;
    }
  }

  /** Count the citations and say what is left alone. */
  async function look(open: WordDocument): Promise<void> {
    try {
      const now = await open.read();
      count = now.citations.filter((c) => c.text !== '').length;
      left = notices(now);
      settings = now.settings;
    } catch (e) {
      failed ||= `Merlit could not read the citations of this document: ${errorText(e)}`;
    }
  }

  async function start(): Promise<void> {
    const reading = readStyles();
    try {
      doc = await opening;
    } catch (e) {
      closed = errorText(e);
      return;
    }
    await Promise.all([reading, look(doc)]);
    doc.watch(() => { followSoon(300); });
    followSoon(0);
  }
  void untrack(start);

  // ---- The citation at the cursor ----

  let moving: ReturnType<typeof setTimeout> | undefined;
  let followed = 0;
  /** May the form show another citation? Not when it holds what the user chose or typed. */
  const free = (): boolean => busy === null && (chosen.length === 0 || (editing !== null && !dirty));

  function followSoon(ms: number): void {
    clearTimeout(moving);
    moving = setTimeout(() => void follow(), ms);
  }

  function clear(): void {
    chosen = [];
    editing = null;
  }

  /** Show the citation at the cursor in the form. */
  async function follow(): Promise<void> {
    if (!doc || !free()) return;
    const mine = ++followed;
    try {
      const at = await doc.atCursor();
      const held = at && at.seen[at.index];
      const read = held && readCitation(held.data);
      let works: Chosen[] = [];
      if (read?.state === 'read') {
        const { items } = read.citation;
        // how the service shows them; without it as the document has them
        const now = await format(style, [{ items }]).catch(() => null);
        works = chosenFrom(read.citation, items.map((_, i) => now?.works.find((w) => w.key === now.citations[0]?.keys[i])?.shown));
      }
      if (mine !== followed || !free()) return;
      if (!at || !held || works.length === 0) {
        if (editing) clear();
        return;
      }
      chosen = works;
      editing = { ...at, byHand: read?.state === 'read' && read.citation.text !== held.text, before: JSON.stringify(works.map(itemOf)) };
    } catch {
      // the form stays as it is; the next move of the cursor tries again
    }
  }

  // ---- Finding works ----

  let timer: ReturnType<typeof setTimeout> | undefined;
  let searches = 0;
  function typed(): void {
    clearTimeout(timer);
    timer = setTimeout(() => void find(query.trim()), 200);
  }
  async function find(q: string): Promise<void> {
    const mine = ++searches;
    try {
      const hits = q ? await search(q) : null;
      if (mine === searches) [found, searchError] = [hits, ''];
    } catch (e) {
      if (mine === searches) [found, searchError] = [null, errorText(e)];
    }
  }

  const isChosen = (hit: Hit): boolean => chosen.some((c) => c.hit.key === hit.key);
  function choose(hit: Hit): void {
    chosen.push({ hit, page: '', prefix: '', suffix: '', hideAuthor: false });
    failed = done = '';
  }

  // ---- Changing the document ----

  async function act(what: NonNullable<typeof busy>, failure: string, run: (open: WordDocument) => Promise<string>): Promise<void> {
    if (!doc || busy) return;
    busy = what;
    failed = done = '';
    notes = [];
    try {
      done = await run(doc);
    } catch (e) {
      failed = `${failure}: ${errorText(e)}`;
    }
    await look(doc);
    busy = null;
    // Word does not always tell of a cursor that moves right after a change of the document
    followSoon(1000);
  }

  async function update(open: WordDocument, options: Options = {}): Promise<boolean> {
    const updated = await updateDocument(open, format, { fallback, ...options });
    ({ notes, asked, unknown } = updated);
    return updated.changed;
  }

  const LATER = 'Click Update to bring the numbers and the bibliography up to date.';

  const ADDED = 'Added to the citation at the cursor.';

  const insert = (): Promise<void> =>
    act('insert', 'The citation was not inserted', async (open) => {
      const automatic = settings?.automatic !== false;
      const works = $state.snapshot(chosen);
      // right beside a citation the works go into it: never two in a row
      const at = await open.beside();
      const into = at && joined(at, works);
      if (into) {
        if (into.added) await update(open, { edit: { ...at, items: into.items, only: !automatic } });
        clear();
        if (!into.added) return works.length === 1 ? 'This work is already in the citation at the cursor.' : 'These works are already in the citation at the cursor.';
        return automatic ? ADDED : `${ADDED} ${LATER}`;
      }
      if (!automatic && settings?.style == null) await open.configure({ style });
      await insertCitation(open, format, works, style);
      clear();
      if (!automatic) return `Citation inserted. ${LATER}`;
      try {
        await update(open);
      } catch (e) {
        failed = `The document was not updated: ${errorText(e)}`;
      }
      return 'Citation inserted.';
    });

  const save = (): Promise<void> =>
    act('save', 'The citation was not changed', async (open) => {
      if (!editing) return '';
      const only = settings?.automatic === false;
      const { seen, index } = editing;
      const before = { asked, unknown };
      await update(open, { edit: { seen, index, items: $state.snapshot(chosen).map(itemOf), only } });
      // nothing was asked about the rest of the document
      if (only) ({ asked, unknown } = before);
      clear();
      return only ? `Citation changed. ${LATER}` : 'Citation changed.';
    });

  /** What the button at the bottom does, for a work found and what is chosen already. */
  function quick(hit: Hit): void {
    if (!isChosen(hit)) choose(hit);
    void (editing ? save() : insert());
  }

  const NOT_UPDATED = 'The document was not updated';
  const updateAll = (): Promise<void> => act('update', NOT_UPDATED, async (open) => ((await update(open)) ? 'Document updated.' : 'The document is up to date.'));
  const answer = (edits: HandEdit[], how: Answer): Promise<void> =>
    act('update', NOT_UPDATED, async (open) => {
      await update(open, { answers: Object.fromEntries(edits.map((e) => [e.id, how])) });
      return 'Document updated.';
    });
  const addBibliography = (): Promise<void> =>
    act('bibliography', 'The bibliography was not inserted', async (open) => {
      await update(open, { add: true });
      return 'Bibliography inserted.';
    });
  const switchTo = (id: string): Promise<void> =>
    act('other', 'The style was not changed', async (open) => {
      await update(open, { style: id });
      remember(id);
      return 'The document is in the new style.';
    });
  const setAutomatic = (automatic: boolean): Promise<void> =>
    act('other', 'This was not saved in the document', async (open) => {
      await open.configure({ automatic });
      return '';
    });
  const addUnknown = (work: Updated['unknown'][number]): Promise<void> =>
    act('other', 'The work was not added', async () => {
      try {
        await addWork(work.key, work, refused[work.key]?.likely === true);
      } catch (e) {
        refused[work.key] = { why: errorText(e), likely: e instanceof Refused && e.likely };
        return '';
      }
      unknown = unknown.filter((w) => w.key !== work.key);
      return `${name(work.shown)} is now in the references of your library.`;
    });

  const convertingAct = (failure: string, run: (open: WordDocument) => Promise<string>): Promise<void> => act('other', failure, run);

  let showing = $state(false);
  async function openInMerlit(hit: Hit): Promise<void> {
    if (showing) return;
    showing = true;
    failed = done = '';
    try {
      await openWork(hit.key);
      done = `${name(hit)} opens in Merlit.`;
    } catch (e) {
      failed = `Merlit did not open: ${errorText(e)}`;
    }
    showing = false;
  }

  const name = (hit: Hit): string => hit.title ?? hit.key;
  const line = (hit: Hit): string => [hit.authors?.replaceAll(' and ', '; '), hit.year, hit.container].filter(Boolean).join(' · ');
  function total({ hits, total }: Hits): string {
    if (total === 0) return 'No work found';
    return hits.length < total ? `The first ${String(hits.length)} of ${String(total)} works found` : `${String(total)} found`;
  }
</script>

<main class="flex flex-col gap-3 p-4" aria-busy={busy !== null}>
  <h1 class="flex items-center gap-2"><img src="/merlit-icon.svg" alt="" class="h-6 w-6" />Merlit</h1>

  {#if closed}<p role="alert" class="warn">{closed}</p>{/if}
  {#each left as notice (notice)}<p class="warn" data-notice>{notice}</p>{/each}

  <label class="flex flex-col items-stretch gap-1">
    Find a work
    <input type="search" bind:value={query} oninput={typed} placeholder="Author, title, year or key" />
  </label>
  {#if searchError}<p role="alert" class="err">{searchError}</p>{/if}
  {#if found}
    {#each found.problems as problem (problem)}<p class="warn">{problem}</p>{/each}
    <p role="status"><small>{total(found)}</small></p>
    {#if found.hits.length > 0}
      <ul class="card max-h-64 list-none divide-y divide-slate-200 overflow-auto pl-0 dark:divide-slate-700" aria-label="Works found">
        {#each found.hits as hit (hit.key)}
          <li class="flex items-start">
            <button
              type="button"
              class="min-w-0 grow px-3 py-2 text-left hover:bg-slate-50 disabled:cursor-not-allowed disabled:opacity-50 dark:hover:bg-slate-800"
              disabled={busy !== null || isChosen(hit)}
              data-key={hit.key}
              onclick={() => { choose(hit); }}
            >
              <span class="block font-medium">{name(hit)}</span>
              <small>{line(hit)}{hit.source === 'listed' ? ' · without a paper' : ''}</small>
            </button>
            <div class="m-2 flex shrink-0 flex-col gap-1">
              <button type="button" class="btn justify-center" disabled={busy !== null || showing} aria-label={`Open ${name(hit)} in Merlit`} title="Open in Merlit" data-open={hit.key} onclick={() => void openInMerlit(hit)}>Open</button>
              <button type="button" class="btn justify-center" disabled={blocked || (editing !== null && isChosen(hit))} aria-label={`Insert ${name(hit)} at the cursor`} title="Insert at the cursor" data-quick={hit.key} onclick={() => { quick(hit); }}>Insert</button>
            </div>
          </li>
        {/each}
      </ul>
    {/if}
  {/if}

  {#if chosen.length > 0 || editing}
    <section aria-labelledby="chosen" class="flex flex-col gap-2" data-editing={editing !== null}>
      <div class="flex items-center justify-between gap-2">
        <h2 id="chosen">{editing ? 'Change this citation' : 'New citation'}</h2>
        <button type="button" class="btn" disabled={busy !== null} onclick={clear} data-cancel>Cancel</button>
      </div>
      {#if editing?.byHand}<p class="warn" data-by-hand>Its text was changed by hand. Saving replaces that text.</p>{/if}
      <CitationForm bind:chosen busy={busy !== null} onopen={(hit: Hit) => void openInMerlit(hit)} />
      {#if chosen.length === 0}<p class="warn">A citation needs a work. To take the citation out, delete it in the text.</p>{/if}
    </section>
  {/if}

  {#if editing}
    <button type="button" class="btn btn-primary justify-center" disabled={blocked || chosen.length === 0 || !(dirty || editing.byHand)} onclick={() => void save()} data-save>
      {busy === 'save' ? 'Saving...' : 'Save changes'}
    </button>
  {:else}
    <button type="button" class="btn btn-primary justify-center" disabled={blocked || chosen.length === 0} onclick={() => void insert()} data-insert>
      {busy === 'insert' ? 'Inserting...' : 'Insert at the cursor'}
    </button>
  {/if}
  <div class="flex flex-wrap gap-2">
    <button type="button" class="btn" disabled={blocked} onclick={() => void updateAll()} data-update>
      {busy === 'update' ? 'Updating...' : 'Update'}
    </button>
    <button type="button" class="btn" disabled={blocked} onclick={() => void addBibliography()} data-bibliography title="Below the paragraph of the cursor. Merlit keeps it up to date and replaces what you type in it.">
      {busy === 'bibliography' ? 'Inserting...' : 'Insert bibliography'}
    </button>
  </div>
  <label>
    <input type="checkbox" checked={settings?.automatic !== false} disabled={!doc || busy !== null} onchange={(e) => void setAutomatic(e.currentTarget.checked)} data-automatic />
    Update after each insert and change
  </label>
  <p role="status" data-done>{done}</p>
  {#if failed}<p role="alert" class="err" data-failed>{failed}</p>{/if}
  {#each notes as note (note)}<p class="warn" data-note>{note}</p>{/each}

  {#if asked.length > 0}
    <section aria-labelledby="asked" class="flex flex-col gap-2" data-asked>
      <h2 id="asked">Text changed by hand</h2>
      {#each asked as edit (edit.id)}
        <div class="card flex flex-col gap-2 p-3" data-hand={edit.text}>
          <p class="break-words">In the document{edit.count > 1 ? ` (${String(edit.count)} times)` : ''}: {edit.text}<br />Merlit would write: {edit.next}</p>
          <div class="flex flex-wrap gap-2">
            <button type="button" class="btn" disabled={blocked} onclick={() => void answer([edit], 'keep')} data-keep>Keep this text</button>
            <button type="button" class="btn" disabled={blocked} onclick={() => void answer([edit], 'replace')} data-replace>Replace it</button>
          </div>
        </div>
      {/each}
      {#if asked.length > 1}
        <div class="flex flex-wrap gap-2">
          <button type="button" class="btn" disabled={blocked} onclick={() => void answer(asked, 'keep')} data-keep-all>Keep all</button>
          <button type="button" class="btn" disabled={blocked} onclick={() => void answer(asked, 'replace')} data-replace-all>Replace all</button>
        </div>
      {/if}
    </section>
  {/if}

  {#if unknown.length > 0}
    <section aria-labelledby="unknown" class="flex flex-col gap-2" data-unknown>
      <h2 id="unknown">Not in your library</h2>
      <p><small>The document has the details of these works. Add them to cite them elsewhere.</small></p>
      {#each unknown as work (work.key)}
        {@const no = refused[work.key]}
        <div class="card flex flex-col items-start gap-2 p-3">
          <span class="min-w-0 break-words"><span class="block font-medium">{name(work.shown)}</span><small>{line(work.shown)}</small></span>
          {#if no}<p role="alert" class="warn" data-refused>{no.why}</p>{/if}
          <button type="button" class="btn" disabled={busy !== null} onclick={() => void addUnknown(work)} data-add={work.key}>{no?.likely ? 'Add it anyway' : 'Add to the references'}</button>
        </div>
      {/each}
    </section>
  {/if}

  {#if stylesError}<p role="alert" class="err">{stylesError}</p>{/if}
  {#if list}<StylePicker {list} current={style} disabled={!doc || busy !== null} onchoose={switchTo} onadded={readStyles} />{/if}

  <Convert disabled={!doc || busy !== null} act={convertingAct} />

  <footer>
    <small>
      {#if count !== null}<span class="block" data-count={count}>{count === 1 ? '1 citation' : `${String(count)} citations`} in this document</span>{/if}
      {#await health() then { root, problem }}
        {#if problem === null}Library: <span class="break-all">{root}</span>{:else}<span role="alert">{problem}</span>{/if}
      {:catch e}
        <span role="alert">Merlit does not answer: {errorText(e)}</span>
      {/await}
    </small>
  </footer>
</main>
