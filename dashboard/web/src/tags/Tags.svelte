<script lang="ts">
  // The tag list (tags.toml): describe, add, rename and remove tags. A rename or a removal also
  // rewrites the `tags:` line of every card that uses the tag; nothing is committed.
  // Read-only (Mobile Dashboard): the list and the descriptions only, no editor; a tag opens the
  // Library filtered by it (`onfilter`), a card per tag below md.
  import { loadTagInfo } from '../tagInfo.svelte.js';
  import { readOnly } from '../mode.js';
  import { errorText } from '../shared/errors.js';
  import type { LibraryFilter } from '../shared/types.js';
  import type { Check, PapersList, ViewControls, Views } from '../screen/index.js';

  // views: the registry of the agent's screen commands (src/screen; desktop only).
  interface Props {
    onchange?: () => unknown;
    onfilter?: (filter: LibraryFilter) => void;
    views?: Views | null;
  }
  let { onchange = () => {}, onfilter = () => {}, views = null }: Props = $props();

  /** A tag of tags.toml, with the cards that use it (src/tags.rs). */
  interface Tag {
    name: string;
    description: string;
    count: number;
    cards: { key: string; folder: string }[];
  }

  /** What a write returns: the new list and the cards it rewrote. */
  interface TagsWrite {
    tags: Tag[];
    changed: string[];
  }

  let tags = $state<Tag[]>([]); // [{ name, description, count, cards: [{ key, folder }] }]
  let tagsOf = $state<Partial<Record<string, string[]>>>({}); // folder -> the card's tags (for "left without a tag")
  let loading = $state(true);
  let failure = $state('');
  let busy = $state(false);
  let error = $state('');
  let notice = $state('');

  let drafts = $state<Partial<Record<string, string>>>({}); // name -> description being typed
  let addName = $state('');
  let addDescription = $state('');
  let renaming = $state<string | null>(null); // the tag being renamed
  let renameTo = $state('');
  let removing = $state<string | null>(null); // the tag a Remove is awaiting confirmation for

  async function api<T>(url: string, opts?: RequestInit): Promise<T> {
    const r = await fetch(url, opts);
    let data: unknown = null;
    try {
      data = await r.json();
    } catch {
      // not JSON: the HTTP status says what went wrong
    }
    const body = data as { error?: string } | null;
    if (!r.ok) throw new Error((body && body.error) || 'HTTP ' + String(r.status));
    return data as T;
  }

  const send = <T,>(method: string, url: string, body: object | null) =>
    api<T>(url, { method, headers: { 'content-type': 'application/json' }, body: body ? JSON.stringify(body) : undefined });

  function fill(list: Tag[]) {
    tags = list;
    drafts = Object.fromEntries(list.map((t) => [t.name, t.description]));
  }

  async function load() {
    try {
      fill((await api<{ tags: Tag[] }>('/api/tags')).tags);
      const d = await api<PapersList>('/api/papers');
      tagsOf = Object.fromEntries(d.papers.map((p) => [p.folder, p.tags]));
      failure = '';
    } catch (e) {
      failure = errorText(e);
    } finally {
      loading = false;
    }
  }

  let firstLoad: Promise<void> | undefined;
  $effect(() => {
    firstLoad = load();
  });

  // One write: show what it did, refresh the tooltips and the nav counts.
  async function write(method: string, url: string, body: object | null, done: string) {
    busy = true;
    error = '';
    notice = '';
    try {
      const w = await send<TagsWrite>(method, url, body);
      fill(w.tags);
      const d = await api<PapersList>('/api/papers');
      tagsOf = Object.fromEntries(d.papers.map((p) => [p.folder, p.tags]));
      const n = w.changed.length;
      notice = done + (n ? ` ${String(n)} card${n === 1 ? '' : 's'} rewritten.` : '');
      void loadTagInfo();
      onchange();
      return true;
    } catch (e) {
      error = errorText(e);
      return false;
    } finally {
      busy = false;
    }
  }

  const url = (name: string) => '/api/tags/' + encodeURIComponent(name);

  async function add() {
    if (await write('POST', '/api/tags', { name: addName.trim(), description: addDescription.trim() }, `Added ${addName.trim()}.`)) {
      addName = '';
      addDescription = '';
    }
  }

  const dirty = (t: Tag) => (drafts[t.name] ?? '').trim() !== t.description;

  // The Save button shows for a tag whose description box is filled from the list.
  const saveDescription = (t: Tag) => write('PUT', url(t.name), { description: (drafts[t.name] as string).trim() }, `Saved the description of ${t.name}.`);

  function startRename(t: Tag) {
    removing = null;
    renaming = t.name;
    renameTo = t.name;
  }

  async function rename(t: Tag) {
    const to = renameTo.trim();
    if (!to || to === t.name) {
      renaming = null;
      return;
    }
    if (await write('PUT', url(t.name), { name: to }, `Renamed ${t.name} to ${to}.`)) renaming = null;
  }

  function startRemove(t: Tag) {
    renaming = null;
    removing = t.name;
  }

  async function remove(t: Tag) {
    if (await write('DELETE', url(t.name), null, `Removed ${t.name}.`)) removing = null;
  }

  const renameTyped = () => renaming !== null && renameTo.trim() !== renaming;

  const controls: ViewControls & { state(): Record<string, never> } = {
    ready: () => firstLoad as Promise<void>,
    state: () => ({}),
    unsaved: () =>
      busy || addName.trim() || addDescription.trim() || renameTyped() || tags.some(dirty)
        ? 'the Tags view has unsaved input'
        : null,
    // Loads the list again; descriptions being typed stay.
    async refresh(check: Check) {
      const [list, papers] = await Promise.all([api<{ tags: Tag[] }>('/api/tags'), api<PapersList>('/api/papers')]);
      check();
      // Anything typed stays. Spaces alone are not an edit: they give way to a description that changed.
      const now = new Map(list.tags.map((t) => [t.name, t.description]));
      const spacesOnly = (t: Tag) =>
        (drafts[t.name] ?? '').trim() === t.description && now.has(t.name) && now.get(t.name) !== t.description;
      const typed = tags
        .filter((t) => (drafts[t.name] ?? '') !== t.description && !spacesOnly(t))
        .map((t): [string, string | undefined] => [t.name, drafts[t.name]]);
      const kept = new Set(list.tags.map((t) => t.name));
      // renameTyped() holds only while a tag is being renamed.
      if (typed.some(([name]) => !kept.has(name)) || (renameTyped() && !kept.has(renaming as string))) {
        const why = 'the Tags view has unsaved input for a tag that is no longer in the list';
        throw Object.assign(new Error('it would discard unsaved input: ' + why), { refused: true });
      }
      fill(list.tags);
      for (const [name, text] of typed) drafts[name] = text;
      tagsOf = Object.fromEntries(papers.papers.map((p) => [p.folder, p.tags]));
      failure = '';
      loading = false;
    },
  };
  $effect(() => views?.register('tags', controls));

  let target = $derived(tags.find((t) => t.name === removing));
  // The cards that would have no tag at all once the tag is gone: the server refuses the removal.
  let emptied = $derived(target ? target.cards.filter((c) => (tagsOf[c.folder] ?? []).every((x) => x === target.name)) : []);
  // check.py rejects an empty tag list, so the last tag stays.
  let lastTag = $derived(tags.length === 1);
  let blocked = $derived(emptied.length > 0 || lastTag);
</script>

{#if failure}
  <p class="err">Cannot load the tags: {failure}</p>
{:else if loading}
  <p>Loading...</p>
{:else if readOnly}
  <p class="mb-4 max-w-4xl text-slate-600 dark:text-slate-300">
    The tag list, <code>tags.toml</code>: a card may only use these tags. Tap a tag to see its papers in the Library.
  </p>

  <!-- Phone width: one card per tag (the table from md up). -->
  <ul class="m-0 flex list-none flex-col gap-2 p-0 md:hidden">
    {#each tags as t (t.name)}
      <li class="card flex flex-col gap-1 p-3">
        <div class="flex items-baseline gap-2">
          <button
            type="button"
            class="badge cursor-pointer hover:ring-indigo-400 dark:hover:ring-indigo-400"
            title="Show the {t.name} papers"
            onclick={() => { onfilter({ tag: t.name }); }}>{t.name}</button>
          <small class="ml-auto tabular-nums">{t.count} card{t.count === 1 ? '' : 's'}</small>
        </div>
        {#if t.description}<p class="text-sm text-slate-700 dark:text-slate-300">{t.description}</p>{/if}
      </li>
    {:else}
      <li><small>No tag in tags.toml.</small></li>
    {/each}
  </ul>
  <div class="card hidden overflow-hidden md:block">
    <table>
      <thead>
        <tr>
          <th class="w-64">Tag</th>
          <th>Description</th>
          <th class="w-24">Cards</th>
        </tr>
      </thead>
      <tbody>
        {#each tags as t (t.name)}
          <tr>
            <td>
              <button
                type="button"
                class="badge cursor-pointer hover:ring-indigo-400 dark:hover:ring-indigo-400"
                title="Show the {t.name} papers"
                onclick={() => { onfilter({ tag: t.name }); }}>{t.name}</button>
            </td>
            <td class="whitespace-pre-wrap">{t.description}</td>
            <td class="tabular-nums" title={t.cards.map((c) => c.key).join(', ')}>{t.count}</td>
          </tr>
        {:else}
          <tr><td colspan="3">No tag in tags.toml.</td></tr>
        {/each}
      </tbody>
    </table>
  </div>
{:else}
  <p class="mb-4 max-w-4xl text-slate-600 dark:text-slate-300">
    The tag list, <code>tags.toml</code>: a card may only use these tags. A description shows as a tooltip on the tag badges. Renaming or
    removing a tag rewrites the <code>tags:</code> line of the cards that use it, then rebuilds INDEX.md and library.bib. Nothing is
    committed.
  </p>

  {#if error}<p class="err mb-3 whitespace-pre-wrap">{error}</p>{/if}
  {#if notice}<p class="ok mb-3">{notice}</p>{/if}

  <form
    class="card mb-4 flex flex-wrap items-center gap-3 p-4"
    onsubmit={(e) => {
      e.preventDefault();
      void add();
    }}>
    <span class="font-medium text-slate-800 dark:text-slate-100">Add a tag</span>
    <input type="text" class="w-56 font-mono" bind:value={addName} placeholder="kebab-case-name" aria-label="New tag name" />
    <input type="text" class="min-w-64 flex-1" bind:value={addDescription} placeholder="description (optional)" aria-label="New tag description" />
    <button class="btn btn-primary" type="submit" disabled={busy || !addName.trim()}>Add</button>
  </form>

  <div class="card overflow-hidden">
    <table>
      <thead>
        <tr>
          <th class="w-64">Tag</th>
          <th>Description</th>
          <th class="w-24">Cards</th>
          <th class="w-56"></th>
        </tr>
      </thead>
      <tbody>
        {#each tags as t (t.name)}
          <tr>
            <td>
              {#if renaming === t.name}
                <form
                  class="flex gap-1"
                  onsubmit={(e) => {
                    e.preventDefault();
                    void rename(t);
                  }}>
                  <input type="text" class="w-40 font-mono" bind:value={renameTo} aria-label="New name of {t.name}" />
                  <button class="btn btn-primary" type="submit" disabled={busy}>Rename</button>
                  <button class="btn" type="button" onclick={() => (renaming = null)}>Cancel</button>
                </form>
              {:else}
                <span class="badge" title={t.description || undefined}>{t.name}</span>
              {/if}
            </td>
            <td>
              <form
                class="flex gap-2"
                onsubmit={(e) => {
                  e.preventDefault();
                  void saveDescription(t);
                }}>
                <input type="text" class="w-full" bind:value={drafts[t.name]} placeholder="no description" aria-label="Description of {t.name}" />
                {#if dirty(t)}
                  <button class="btn btn-primary shrink-0" type="submit" disabled={busy}>Save</button>
                  <button class="btn shrink-0" type="button" onclick={() => (drafts[t.name] = t.description)}>Reset</button>
                {/if}
              </form>
            </td>
            <td class="tabular-nums" title={t.cards.map((c) => c.key).join(', ')}>{t.count}</td>
            <td>
              <div class="flex justify-end gap-2">
                <button class="btn" disabled={busy} onclick={() => { startRename(t); }}>Rename</button>
                <button class="btn" disabled={busy} onclick={() => { startRemove(t); }}>Remove</button>
              </div>
            </td>
          </tr>
          {#if removing === t.name}
            <tr>
              <td colspan="4" class="bg-amber-50 dark:bg-amber-950/30">
                <p class="font-medium text-slate-900 dark:text-slate-100">
                  Remove <span class="badge">{t.name}</span> from the tag list{t.count ? ` and from ${String(t.count)} card${t.count === 1 ? '' : 's'}` : ''}?
                </p>
                {#if t.cards.length}
                  <p class="mt-1 text-slate-600 dark:text-slate-300">These cards change (only their <code>tags:</code> line):</p>
                  <ul class="mt-1 max-h-48 overflow-auto">
                    {#each t.cards as c (c.folder)}<li><code>{c.key}</code> <small>{c.folder}</small></li>{/each}
                  </ul>
                {:else}
                  <p class="mt-1 text-slate-600 dark:text-slate-300">No card uses it.</p>
                {/if}
                {#if lastTag}
                  <p class="err mt-2">This is the last tag of the list; <code>check.py</code> rejects an empty tag list. Add another tag first.</p>
                {/if}
                {#if emptied.length}
                  <p class="err mt-2">
                    Cannot remove it: {emptied.map((c) => c.key).join(', ')}
                    {emptied.length === 1 ? 'has' : 'have'} no other tag, and <code>check.py</code> requires every card to have one. Give
                    {emptied.length === 1 ? 'it' : 'them'} another tag first.
                  </p>
                {/if}
                <div class="my-2 flex gap-2">
                  <button class="btn btn-primary" disabled={busy || blocked} onclick={() => { void remove(t); }}>Remove the tag</button>
                  <button class="btn" onclick={() => (removing = null)}>Cancel</button>
                </div>
              </td>
            </tr>
          {/if}
        {:else}
          <tr><td colspan="4">No tag in tags.toml.</td></tr>
        {/each}
      </tbody>
    </table>
  </div>
{/if}
