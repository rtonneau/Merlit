<script lang="ts">
  import { untrack } from 'svelte';
  import type { CollectionList, Filters } from '../generated/api.js';
  import { errorText } from '../shared/errors.js';
  import { editCollection, pickedTree } from './collections.js';

  // Saves filters as a new Smart collection: a name and a place, the top level or a hand-picked
  // Collection (a Smart one holds no other Collection).
  interface Props {
    list: CollectionList | null;
    filters: Filters;
    /** The place chosen at first: a hand-picked Collection's id, or null for the top level. */
    parent: string | null;
    /** Saved: read the Collections again. */
    onsaved: () => Promise<void>;
    oncancel: () => void;
  }
  let { list, filters, parent, onsaved, oncancel }: Props = $props();

  let name = $state('');
  // '' is the top level. Read once: the Collections are loaded again every 10 s, which must not undo the user's choice.
  let place = $state(untrack(() => parent ?? ''));
  let failure = $state('');
  let busy = $state(false);
  let places = $derived(pickedTree(list?.collections ?? []));

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    failure = '';
    try {
      await editCollection('POST', '/api/collections', { name, parent: place || null, filters });
      await onsaved();
    } catch (e) {
      failure = errorText(e);
      busy = false;
    }
  }
</script>

<form class="card mb-4 flex flex-wrap items-center gap-3 p-3" aria-label="Save as smart collection" onsubmit={submit}>
  <input class="min-w-[12rem]" aria-label="Name of the smart collection" placeholder="Name" required bind:value={name} {@attach (box: HTMLInputElement) => { box.focus(); }} />
  <select aria-label="Place of the smart collection" bind:value={place}>
    <option value="">Top level</option>
    {#each places as { collection: c, depth } (c.id)}<option value={c.id}>{'  '.repeat(depth) + c.name}</option>{/each}
  </select>
  <button class="btn" disabled={busy}>Save</button>
  <button class="btn" type="button" onclick={oncancel}>Cancel</button>
  {#if failure}<span class="err" role="alert">{failure}</span>{/if}
</form>
