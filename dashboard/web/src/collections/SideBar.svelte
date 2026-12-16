<script lang="ts">
  import { tick } from 'svelte';
  import type { CollectionList, CollectionView } from '../generated/api.js';
  import { errorText } from '../shared/errors.js';
  import { record } from '../log/index.js';
  import {
    FIXED, PAPERS_TYPE, changePapers, closesOnBlur, deleteQuestion, dropMove, editCollection, isCollection, isFixed, moveInto, moveStep, moveTargets,
    rememberSideBar, sideBarShown, treeOf, type Entry, type Move, type Zone,
  } from './collections.js';

  // The column at the left of every view: the fixed entries not hidden in Settings, then the tree of
  // Collections, each with its number of papers. One button collapses and shows it. The Collections are edited here: a
  // new one, a rename and a delete from the row's actions, a move by drag or by Move up, Move down
  // and Move into. The server decides what is allowed and gives the reason of a refusal.
  interface Props {
    /** The last list that could be read; null before the first. */
    list: CollectionList | null;
    /** Why the list could not be read now, or ''. */
    failure: string;
    /** The entry the Library shows; null in another view. */
    open: Entry | null;
    /** The fixed entries Settings hides (`side_bar_hidden`). */
    hidden: string[];
    /** The height of the nav bar, under which the column stays when the page scrolls. */
    top: number;
    onopen: (entry: Entry) => void;
    /** An edit was saved or refused: read the Collections again. */
    onchange: () => Promise<void>;
  }
  let { list, failure, open, hidden, top, onopen, onchange }: Props = $props();

  let shown = $state(sideBarShown());
  let tree = $derived(treeOf(list?.collections ?? []));

  function toggle() {
    shown = !shown;
    rememberSideBar(shown);
  }

  // The edit in progress: a name typed for a new Collection (in `parent`, null at the top level) or
  // for a rename; the Collection whose actions are open; the one dragged and where a drop would go.
  let editing = $state<{ new: true; parent: string | null } | { new: false; id: string } | null>(null);
  let menuFor = $state<string | null>(null);
  let dragging = $state<string | null>(null);
  let over = $state<{ id: string; zone: Zone } | null>(null);
  let overPapers = $state<string | null>(null); // the Collection that rows of the Library are dragged over
  let editFailure = $state('');

  /** Run an edit; true when the server accepted it. */
  async function edit(task: () => Promise<void>): Promise<boolean> {
    editFailure = '';
    let accepted = true;
    try {
      await task();
    } catch (e) {
      editFailure = errorText(e);
      accepted = false;
    }
    await onchange();
    return accepted;
  }

  // The name box: it stays open until the server accepted the name, Cancel or Escape, or a blur of an empty
  // (for a rename: unchanged) box.
  let saving = false;
  let typed = $state(''); // kept here: a collapsed side bar takes the box off the page
  function openBox(box: NonNullable<typeof editing>, name = '') {
    editFailure = '';
    typed = name;
    editing = box;
    record.detail('Name box opened');
  }
  // Cancel and Escape cancel; an empty box left, or a name the server took, closes it.
  function closeBox(how: 'closed' | 'cancelled' = 'closed') {
    if (editing) record.detail('Name box ' + how);
    editing = null;
    editFailure = '';
  }

  function focusActions(id: string) {
    document.querySelector<HTMLElement>(`[data-actions="${CSS.escape(id)}"]`)?.focus();
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    const was = editing;
    if (!was || saving) return;
    const name = typed;
    saving = true;
    const accepted = await edit(() => (was.new ? editCollection('POST', '/api/collections', { name, parent: was.parent }) : editCollection('PUT', `/api/collections/${encodeURIComponent(was.id)}`, { name })));
    saving = false;
    if (accepted && editing === was) closeBox();
  }

  // Close the actions; the keyboard stays on the row.
  function closeMenu() {
    if (menuFor !== null) focusActions(menuFor);
    menuFor = null;
  }

  async function moveTo(id: string, move: Move | null) {
    closeMenu();
    if (!move) return;
    await edit(() => editCollection('PUT', `/api/collections/${encodeURIComponent(id)}`, { move }));
    await tick();
    // a row that changes place in the page loses the focus
    if (document.activeElement === document.body) focusActions(id);
  }

  function remove(id: string) {
    closeMenu();
    if (list && confirm(deleteQuestion(list.collections, id))) void edit(() => editCollection('DELETE', `/api/collections/${encodeURIComponent(id)}`));
  }

  // Rows dragged from the Library: only a hand-picked Collection takes them, so a Smart collection
  // does not accept the drop (no preventDefault) and the fixed entries have no handler.
  const carriesPapers = (event: DragEvent) => !!event.dataTransfer?.types.includes(PAPERS_TYPE);

  function dropPapers(event: DragEvent, c: CollectionView) {
    overPapers = null;
    if (c.kind !== 'picked') return;
    event.preventDefault();
    let folders: unknown;
    try {
      folders = JSON.parse(event.dataTransfer?.getData(PAPERS_TYPE) ?? '');
    } catch {
      return;
    }
    if (Array.isArray(folders) && folders.length) void edit(() => changePapers('add', c.id, folders as string[]));
  }

  function zoneAt(event: DragEvent): Zone {
    const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
    const at = (event.clientY - box.top) / box.height;
    return at < 0.25 ? 'before' : at > 0.75 ? 'after' : 'into';
  }

  function dragOver(event: DragEvent, id: string) {
    if (!dragging) return;
    event.preventDefault();
    over = { id, zone: zoneAt(event) };
  }

  function drop(event: DragEvent, id: string) {
    if (!dragging || !list) return;
    event.preventDefault();
    const move = dropMove(list.collections, dragging, id, zoneAt(event));
    const dragged = dragging;
    dragging = over = null;
    void moveTo(dragged, move);
  }
</script>

<svelte:window onkeydown={(e: KeyboardEvent) => { if (e.key === 'Escape') closeMenu(); }} />

{#snippet nameForm(label: string, value: string, button: string)}
  <form class="my-1 flex flex-col gap-1.5 rounded-lg border border-slate-300 p-1.5 dark:border-slate-600" onsubmit={submit}>
    <input
      type="text"
      name="name"
      class="w-full"
      aria-label={label}
      placeholder="Name of the collection"
      bind:value={typed}
      required
      {@attach (box: HTMLInputElement) => { box.focus(); box.select(); }}
      onblur={(e) => {
        const form = e.currentTarget.form;
        if (closesOnBlur(typed, value, !!form && form.contains(e.relatedTarget as Node | null))) closeBox();
      }}
      onkeydown={(e) => { if (e.key === 'Escape') closeBox('cancelled'); }} />
    {#if editFailure}<p class="err text-xs break-words" role="alert">{editFailure}</p>{/if}
    <div class="flex justify-end gap-1">
      <button type="button" class="btn" onclick={() => { closeBox('cancelled'); }}>Cancel</button>
      <button class="btn btn-primary">{button}</button>
    </div>
  </form>
{/snippet}

{#snippet row(name: string, count: number | undefined, marked: boolean, entry: Entry, c?: CollectionView)}
  <button
    class="flex w-full items-center gap-2 rounded-lg px-2.5 py-1 text-left text-sm disabled:cursor-default disabled:opacity-50 {marked
      ? 'bg-slate-900 text-white dark:bg-slate-100 dark:text-slate-900'
      : 'text-slate-600 hover:bg-slate-100 dark:text-slate-300 dark:hover:bg-slate-800'}"
    title={name + (c?.kind === 'smart' ? ' (smart collection)' : '') + (c?.tag_missing ? ': its tag no longer exists' : '')}
    aria-current={marked ? 'page' : undefined}
    disabled={count === undefined && !('entry' in entry && entry.entry === 'all')}
    onclick={() => { onopen(entry); }}>
    <span class="min-w-0 flex-1 truncate">{name}</span>
    {#if c?.kind === 'smart'}<span class="rounded border border-current px-1 text-[0.65rem] leading-4 uppercase opacity-70">smart</span>{/if}
    {#if c?.tag_missing}<span class="rounded border border-amber-500 px-1 text-[0.65rem] leading-4 text-amber-600 dark:text-amber-400">tag gone</span>{/if}
    <span class="text-xs tabular-nums opacity-70">{count ?? '?'}</span>
  </button>
{/snippet}

<div class="shrink-0 border-r border-slate-200 dark:border-slate-800 {shown ? 'w-60' : 'w-12'}">
  <!-- pb-12: the last entry scrolls clear of the App window's status bar. -->
  <nav class="sticky overflow-y-auto p-2 pb-12" style:top="{top}px" style:max-height="calc(100vh - {top}px)" aria-label="Collections">
    <button
      class="grid size-8 place-items-center rounded-lg text-slate-500 hover:bg-slate-100 dark:text-slate-400 dark:hover:bg-slate-800"
      title={shown ? 'Hide the side bar' : 'Show the side bar'}
      aria-label={shown ? 'Hide the side bar' : 'Show the side bar'}
      aria-expanded={shown}
      onclick={toggle}>
      <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" class="size-5" aria-hidden="true"><rect x="2.5" y="3.5" width="15" height="13" rx="2" /><path d="M7.5 3.5v13" /></svg>
    </button>
    {#if shown}
      <ul class="mt-1 list-none p-0">
        {#each FIXED.filter((f) => !hidden.includes(f.entry)) as f (f.entry)}
          <li>{@render row(f.name, list?.[f.entry].length, isFixed(open, f.entry), { entry: f.entry })}</li>
        {/each}
      </ul>
      {#if failure}<p class="err mt-2 text-xs break-words" role="alert">Cannot load the collections: {failure}</p>{/if}
      {#if editFailure && !editing}<p class="err mt-2 text-xs break-words" role="alert">{editFailure}</p>{/if}
      <div class="mt-2 flex items-center justify-between border-t border-slate-200 pt-2 pl-2.5 dark:border-slate-800">
        <span class="text-xs font-medium tracking-wide text-slate-500 uppercase dark:text-slate-400">Collections</span>
        <button
          class="grid size-6 place-items-center rounded-md text-slate-500 hover:bg-slate-100 disabled:opacity-50 dark:text-slate-400 dark:hover:bg-slate-800"
          title="New collection"
          aria-label="New collection"
          disabled={!list}
          onclick={() => { if (!(editing?.new && editing.parent === null)) openBox({ new: true, parent: null }); }}>+</button>
      </div>
      {#if tree.length}
        <ul class="list-none p-0">
          {#each tree as { collection: c, depth } (c.id)}
            {@const marks = over?.id === c.id && dragging !== null ? over.zone : null}
            <li
              class="group relative rounded-lg border-y-2 border-transparent {marks === 'before' ? 'border-t-sky-500' : ''} {marks === 'after' ? 'border-b-sky-500' : ''} {marks === 'into' || overPapers === c.id ? 'bg-sky-100 dark:bg-sky-900/40' : ''}"
              aria-level={depth + 1}
              style:padding-left="{depth}rem"
              draggable={editing === null}
              ondragstart={(e) => {
                dragging = c.id;
                menuFor = null;
                e.dataTransfer?.setData('application/x-merlit-collection', c.id);
                if (e.dataTransfer) e.dataTransfer.effectAllowed = 'move';
              }}
              ondragover={(e) => {
                if (!carriesPapers(e)) dragOver(e, c.id);
                else if (c.kind === 'picked') { e.preventDefault(); overPapers = c.id; }
              }}
              ondragleave={() => { if (over?.id === c.id) over = null; if (overPapers === c.id) overPapers = null; }}
              ondrop={(e) => { if (carriesPapers(e)) dropPapers(e, c); else drop(e, c.id); }}
              ondragend={() => { dragging = over = null; }}
              onfocusout={(e) => { if (menuFor === c.id && !e.currentTarget.contains(e.relatedTarget as Node | null)) menuFor = null; }}>
              {#if editing && !editing.new && editing.id === c.id}
                {@render nameForm('Name of the collection', c.name, 'Save')}
              {:else}
                <div class="flex items-center">
                  <div class="min-w-0 flex-1">{@render row(c.name, c.papers.length, isCollection(open, c.id), { collection: c.id }, c)}</div>
                  <button
                    data-actions={c.id}
                    class="ml-0.5 grid size-6 shrink-0 place-items-center rounded-md text-slate-500 opacity-0 group-focus-within:opacity-100 group-hover:opacity-100 hover:bg-slate-100 dark:text-slate-400 dark:hover:bg-slate-800"
                    title="Actions"
                    aria-label="Actions for {c.name}"
                    aria-expanded={menuFor === c.id}
                    onclick={() => (menuFor = menuFor === c.id ? null : c.id)}>⋯</button>
                </div>
              {/if}
              {#if menuFor === c.id}
                {@const targets = moveTargets(list?.collections ?? [], c.id)}
                <div
                  class="card mt-1 mb-1 flex flex-col gap-0.5 p-1 text-sm"
                  role="group"
                  aria-label="Actions for {c.name}">
                  <button class="btn" onclick={() => { menuFor = null; openBox({ new: false, id: c.id }, c.name); }}>Rename</button>
                  {#if c.kind === 'picked'}
                    <button class="btn" onclick={() => { menuFor = null; openBox({ new: true, parent: c.id }); }}>New collection inside</button>
                  {/if}
                  <button class="btn" onclick={() => { void moveTo(c.id, list && moveStep(list.collections, c.id, -1)); }}>Move up</button>
                  <button class="btn" onclick={() => { void moveTo(c.id, list && moveStep(list.collections, c.id, 1)); }}>Move down</button>
                  <!-- The button sends it: an arrow key on a closed select changes its value at once. -->
                  <form
                    class="flex gap-0.5"
                    onsubmit={(e) => {
                      e.preventDefault();
                      const target = targets.at(Number(new FormData(e.currentTarget).get('target')));
                      if (list && target) void moveTo(c.id, moveInto(list.collections, c.id, target.parent));
                    }}>
                    <select name="target" class="min-w-0 flex-1" aria-label="Move into" required>
                      <option value="" selected disabled>Move into…</option>
                      {#each targets as target, i (target.parent ?? '')}
                        <option value={i}>{target.name}</option>
                      {/each}
                    </select>
                    <button class="btn">Move</button>
                  </form>
                  <button class="btn" onclick={() => { remove(c.id); }}>Delete…</button>
                </div>
              {/if}
              {#if editing?.new && editing.parent === c.id}
                <div style:padding-left="1rem">{@render nameForm('Name of the new collection', '', 'Add')}</div>
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
      {#if editing?.new && editing.parent === null}{@render nameForm('Name of the new collection', '', 'Add')}{/if}
    {/if}
  </nav>
</div>
