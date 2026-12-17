<script lang="ts">
  // The preview of the conversion of an EndNote document, and its buttons.
  import type { WordDocument } from './document.js';
  import { convert, previewOf, type Previewed } from './conversion.js';
  import { makeCopy, previewConversion } from './service.js';

  interface Props {
    disabled: boolean;
    /** Do something with the document, one thing at a time, and show what it gives or why it failed. */
    act: (failure: string, run: (open: WordDocument) => Promise<string>) => Promise<void>;
  }
  let { disabled, act }: Props = $props();

  let seen = $state.raw<Previewed | null>(null);
  let working = $state<'preview' | 'convert' | null>(null);
  const preview = $derived(seen?.preview);

  async function look(): Promise<void> {
    working = 'preview';
    seen = null;
    await act('The document cannot be converted', async (open) => {
      seen = await previewOf(open, previewConversion);
      return '';
    });
    working = null;
  }

  async function confirm(): Promise<void> {
    const shown = seen;
    if (!shown) return;
    working = 'convert';
    await act('The document was not converted', (open) => convert(open, shown, makeCopy));
    // done, or no longer what would be converted
    seen = null;
    working = null;
  }

  const citations = (n: number): string => `${String(n)} ${n === 1 ? 'citation' : 'citations'}`;
</script>

<section aria-labelledby="convert" class="flex flex-col gap-2" data-converting={working}>
  <h2 id="convert">EndNote citations</h2>
  {#if !preview}
    <p><small>Merlit can convert the EndNote citations of this document in a copy. You see first what it will do.</small></p>
    <button type="button" class="btn self-start" {disabled} onclick={() => void look()} data-preview-conversion>
      {working === 'preview' ? 'Reading...' : 'Preview the conversion'}
    </button>
  {:else}
    <div class="flex flex-col gap-2" data-preview>
      <p role="status" data-converted={preview.converted}>
        {citations(preview.converted)} will be converted in a new document. This one stays as it is. What you change in it from now on does not come into the copy.
      </p>
      {#each preview.problems as problem (problem)}<p class="warn">{problem}</p>{/each}

      {#if preview.to_add.length > 0}
        <h3>Added to the references of your library ({preview.to_add.length})</h3>
        <ul class="card max-h-64 list-none divide-y divide-slate-200 overflow-auto pl-0 dark:divide-slate-700" aria-label="Works to add">
          {#each preview.to_add as work (work.key)}
            <li class="px-3 py-2 break-words" data-new={work.key}>
              <span class="block font-medium">{work.key} <small>({work.kind})</small></span>
              <dl class="text-sm">
                {#each work.fields as [name, value] (name)}<div><dt class="inline font-medium">{name}:</dt> <dd class="ml-0 inline">{value}</dd></div>{/each}
              </dl>
              {#if work.missing.length > 0}<p class="warn">Missing: {work.missing.join(', ')}. You can add it in Merlit later.</p>{/if}
            </li>
          {/each}
        </ul>
      {/if}

      {#if preview.matched.length > 0}
        <h3>Already in your library ({preview.matched.length})</h3>
        <ul class="card max-h-64 list-none divide-y divide-slate-200 overflow-auto pl-0 dark:divide-slate-700" aria-label="Works matched">
          {#each preview.matched as work (work.key)}
            <li class="px-3 py-2 break-words" data-matched={work.key}>
              {work.title} <small class="block">{work.key} · same {work.same_doi ? 'DOI' : 'title and year'}{work.paper ? '' : ' · without a paper'}</small>
            </li>
          {/each}
        </ul>
      {/if}

      {#if preview.left.length > 0}
        <h3>Not converted ({preview.left.length})</h3>
        <p><small>These stay as EndNote wrote them, also in the copy.</small></p>
        <ul class="card max-h-64 list-none divide-y divide-slate-200 overflow-auto pl-0 dark:divide-slate-700" aria-label="Citations not converted">
          {#each preview.left as { text, place, why }, i (i)}
            <li class="px-3 py-2 break-words" data-left>{text || '(no text)'} <small class="block">In {place}: {why}</small></li>
          {/each}
        </ul>
      {/if}
      {#if preview.list_kept !== null}
        <p class="warn" data-list-kept>EndNote's list of works stays, and Merlit's bibliography stands before it: {preview.list_kept}. Delete the one you do not need.</p>
      {/if}

      {#if preview.asks.length > 0}
        <h3>You will be asked about ({preview.asks.length})</h3>
        <p><small>Merlit would write these in another way. In the copy, Update asks whether to keep or replace each text.</small></p>
        <ul class="card max-h-64 list-none divide-y divide-slate-200 overflow-auto pl-0 dark:divide-slate-700" aria-label="Texts to keep or replace">
          {#each preview.asks as text, i (i)}<li class="px-3 py-2 break-words" data-asks>{text}</li>{/each}
        </ul>
      {/if}

      <div class="flex flex-wrap gap-2">
        <button type="button" class="btn btn-primary" disabled={disabled || preview.converted === 0} onclick={() => void confirm()} data-convert>
          {working === 'convert' ? 'Converting...' : 'Convert in a new document'}
        </button>
        <button type="button" class="btn" {disabled} onclick={() => { seen = null; }} data-cancel-conversion>Cancel</button>
      </div>
    </div>
  {/if}
</section>
