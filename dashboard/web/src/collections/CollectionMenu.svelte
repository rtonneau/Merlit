<script lang="ts">
  import type { CollectionList } from '../generated/api.js';
  import { errorText } from '../shared/errors.js';
  import { changePapers, holdsAll, pickedTree } from './collections.js';

  // The menu that puts papers in the hand-picked Collections. One component serves the ticked rows
  // (a button opens it), the right-click on a row (open at the pointer, no button) and the paper
  // view (`toggle`: it shows which Collections hold the paper and a click adds or removes it).
  // The server decides what is allowed; its reason shows in the menu, which then stays open.
  interface Props {
    list: CollectionList | null;
    /** The papers the menu is about. */
    folders: string[];
    /** The button that opens the menu; without it the menu is open at `at`, until `onclose`. */
    label?: string;
    at?: { x: number; y: number };
    /** The menu drops to the left of its button instead of the right. */
    alignRight?: boolean;
    /** The paper view: a Collection that holds the papers is checked, and a click removes them from it. */
    toggle?: boolean;
    /** The open hand-picked Collection: the menu also offers to remove the papers from it. */
    removeFrom?: string | null;
    disabled?: boolean;
    /** An edit was saved or refused: read the Collections again. */
    onchange: () => Promise<void>;
    /** `refocus`: closed by the keyboard or an action, not by a click elsewhere, which keeps the focus it took. */
    onclose?: (refocus: boolean) => void;
  }
  let { list, folders, label, at, alignRight = false, toggle = false, removeFrom = null, disabled = false, onchange, onclose }: Props = $props();

  const popup = $derived(label === undefined);
  let opened = $state(false);
  let open = $derived(popup || opened);
  let failure = $state('');
  let busy = false;
  let trigger = $state<HTMLButtonElement>();
  let targets = $derived(pickedTree(list?.collections ?? []));

  function close(refocus: boolean) {
    opened = false;
    failure = '';
    onclose?.(refocus);
    if (refocus) trigger?.focus();
  }

  async function run(task: () => Promise<void>, done: boolean) {
    if (busy) return;
    busy = true;
    failure = '';
    try {
      await task();
      if (done) close(true);
    } catch (e) {
      failure = errorText(e);
    } finally {
      busy = false;
    }
    await onchange();
  }

  function keys(event: KeyboardEvent) {
    event.stopPropagation(); // the paper view's keys (Escape, the arrows) are not for this menu
    const menu = event.currentTarget as HTMLElement;
    const items = [...menu.querySelectorAll<HTMLElement>('[role^="menuitem"]')];
    const now = items.indexOf(document.activeElement as HTMLElement);
    const go = (i: number) => { event.preventDefault(); items.at(i % items.length)?.focus(); };
    if (event.key === 'Escape') { event.preventDefault(); close(true); }
    else if (!items.length) return;
    else if (event.key === 'ArrowDown') go(now + 1);
    else if (event.key === 'ArrowUp') go(now < 0 ? -1 : now - 1 + items.length);
    else if (event.key === 'Home') go(0);
    else if (event.key === 'End') go(-1);
  }

  const item = 'flex w-full items-center gap-2 rounded-md px-3 py-1.5 text-left text-sm hover:bg-slate-100 focus-visible:bg-slate-100 dark:hover:bg-slate-700 dark:focus-visible:bg-slate-700';
</script>

<div
  class={popup ? 'fixed z-30' : 'relative'}
  style:left={at && `${String(Math.max(0, Math.min(at.x, window.innerWidth - 260)))}px`}
  style:top={at && `${String(Math.max(0, Math.min(at.y, window.innerHeight - 340)))}px`}
  onfocusout={(e) => { if (open && !e.currentTarget.contains(e.relatedTarget as Node | null)) close(false); }}>
  {#if label !== undefined}
    <button class="btn" {disabled} aria-haspopup="menu" aria-expanded={opened} bind:this={trigger} onclick={() => (opened = !opened)}>{label} ▾</button>
  {/if}
  {#if open}
    <div
      role="menu"
      tabindex="-1"
      aria-label={label ?? 'Papers and collections'}
      class="max-h-80 min-w-56 overflow-y-auto rounded-lg border border-slate-200 bg-white p-1 shadow-lg dark:border-slate-700 dark:bg-slate-800 {popup ? '' : 'absolute top-full z-20 mt-1'} {alignRight ? 'right-0' : 'left-0'}"
      onkeydown={keys}
      {@attach (menu: HTMLElement) => { (menu.querySelector<HTMLElement>('[role^="menuitem"]') ?? menu).focus(); }}>
      {#if folders.length > 1}<p class="px-3 py-1 text-xs text-slate-500 dark:text-slate-400">{folders.length} papers</p>{/if}
      {#if removeFrom}
        <button role="menuitem" class={item} onclick={() => { void run(() => changePapers('remove', removeFrom, folders), true); }}>Remove from this collection</button>
        <hr class="my-1 border-slate-200 dark:border-slate-700" />
      {/if}
      <p class="px-3 py-1 text-xs font-medium tracking-wide text-slate-500 uppercase dark:text-slate-400">{toggle ? 'In collections' : 'Add to collection'}</p>
      {#each targets as { collection: c, depth } (c.id)}
        {@const held = holdsAll(c, folders)}
        <button
          role={toggle ? 'menuitemcheckbox' : 'menuitem'}
          aria-checked={toggle ? held : undefined}
          class={item}
          onclick={() => { void run(() => changePapers(toggle && held ? 'remove' : 'add', c.id, folders), !toggle); }}>
          {#if toggle}<span class="w-3" aria-hidden="true">{held ? '✓' : ''}</span>{/if}
          <span class="min-w-0 truncate" style:padding-left="{depth}rem">{c.name}</span>
        </button>
      {:else}
        <p class="px-3 py-1 text-sm text-slate-500 dark:text-slate-400">No hand-picked collection yet: make one with + in the side bar.</p>
      {/each}
      {#if failure}<p class="err m-1 max-w-72 text-xs break-words" role="alert">{failure}</p>{/if}
    </div>
  {/if}
</div>
