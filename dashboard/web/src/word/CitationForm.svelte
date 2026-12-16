<script lang="ts">
  // The works of one citation, new or of the document, with what the user types for each.
  import { missingText, type Chosen } from './document.js';
  import type { Hit } from './service.js';

  let { chosen = $bindable(), busy, onopen }: { chosen: Chosen[]; busy: boolean; onopen: (hit: Hit) => void } = $props();

  const name = (hit: Hit): string => hit.title ?? hit.key;
  const line = (hit: Hit): string => [hit.authors?.replaceAll(' and ', '; '), hit.year, hit.container].filter(Boolean).join(' · ');
  const move = (from: number, to: number): void => {
    chosen.splice(to, 0, ...chosen.splice(from, 1));
  };
</script>

{#each chosen as work, i (work)}
  <fieldset class="card flex min-w-0 flex-col gap-2 p-3" disabled={busy} data-chosen={work.hit.key}>
    <legend class="sr-only">{name(work.hit)}</legend>
    <div class="flex items-start justify-between gap-2">
      <span class="min-w-0">
        <span class="block font-medium">{name(work.hit)}</span>
        <small>{line(work.hit)}</small>
      </span>
      <span class="flex shrink-0 gap-1">
        {#if chosen.length > 1}
          <button type="button" class="btn" disabled={i === 0} aria-label={`Move ${name(work.hit)} up`} title="Move up" data-up onclick={() => { move(i, i - 1); }}>↑</button>
          <button type="button" class="btn" disabled={i === chosen.length - 1} aria-label={`Move ${name(work.hit)} down`} title="Move down" data-down onclick={() => { move(i, i + 1); }}>↓</button>
        {/if}
        <button type="button" class="btn" aria-label={`Remove ${name(work.hit)}`} data-remove onclick={() => { chosen.splice(i, 1); }}>Remove</button>
      </span>
    </div>
    {#if missingText(work.hit)}<p class="warn" data-missing>{missingText(work.hit)}</p>{/if}
    <div class="grid grid-cols-3 gap-2">
      {#each [['prefix', 'Before'], ['page', 'Page'], ['suffix', 'After']] as const as [field, label] (field)}
        <label class="flex min-w-0 flex-col items-stretch gap-1">{label}<input type="text" class="min-w-0" data-field={field} bind:value={work[field]} /></label>
      {/each}
    </div>
    {#if work.hit.source !== 'document'}
      <button type="button" class="btn self-start" aria-label={`Open ${name(work.hit)} in Merlit`} data-open={work.hit.key} onclick={() => { onopen(work.hit); }}>Open in Merlit</button>
    {/if}
    <label><input type="checkbox" data-hide bind:checked={work.hideAuthor} />Leave the author out</label>
  </fieldset>
{/each}
