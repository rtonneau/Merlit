<script lang="ts">
  // The style of the document, and the button that adds a CSL file of the user.
  import { errorText } from '../shared/errors.js';
  import { addStyle, type Styles } from './service.js';

  interface Props {
    list: Styles;
    /** The style of the document. From the document: it may be any text. */
    current: string;
    disabled: boolean;
    /** Change the document to this style. */
    onchoose: (id: string) => Promise<void>;
    /** A file was added: read the list again. */
    onadded: () => Promise<void>;
  }
  let { list, current, disabled, onchoose, onadded }: Props = $props();

  const missing = $derived(!list.styles.some((s) => s.id === current));
  const own = $derived(list.styles.filter((s) => !s.bundled));
  const why = $derived(list.unusable.find((u) => u.file === current)?.why);
  let adding = $state(false);
  let added = $state('');
  let failed = $state('');

  async function choose(box: HTMLSelectElement): Promise<void> {
    await onchoose(box.value);
    // the old one again when it did not work
    box.value = missing ? '' : current;
  }

  async function add(box: HTMLInputElement): Promise<void> {
    const file = box.files?.[0];
    if (!file) return;
    adding = true;
    added = failed = '';
    try {
      const { name } = await addStyle(file);
      await onadded();
      added = `Added ${name}. You can choose it above.`;
    } catch (e) {
      failed = `The style was not added: ${errorText(e)}`;
    }
    box.value = '';
    adding = false;
  }
</script>

{#if missing}
  <p role="alert" class="warn" data-missing-style>
    This document uses the style <span class="break-all">"{current.slice(0, 100)}"</span>, {why ? `which Merlit cannot use: ${why}` : 'which is not in this library'}. Choose another one, or add its CSL file. Nothing is changed until then.
  </p>
{/if}
<label class="flex flex-col items-stretch gap-1">
  Style of this document
  <select class="min-w-0" value={missing ? '' : current} disabled={disabled || adding} onchange={(e) => void choose(e.currentTarget)} data-style>
    {#if missing}<option value="" disabled>Choose a style</option>{/if}
    {#each list.styles.filter((s) => s.bundled) as style (style.id)}<option value={style.id} title={style.credit}>{style.name}</option>{/each}
    {#if own.length > 0}
      <optgroup label="Your styles">
        {#each own as style (style.id)}<option value={style.id} title={style.credit}>{style.name} ({style.id})</option>{/each}
      </optgroup>
    {/if}
  </select>
</label>
<label class="flex flex-col items-stretch gap-1">
  Add a style (CSL file)
  <input type="file" accept=".csl" class="min-w-0 text-sm" disabled={disabled || adding} onchange={(e) => void add(e.currentTarget)} data-add-style />
</label>
{#if added}<p role="status" data-added-style>{added}</p>{/if}
{#if failed}<p role="alert" class="err" data-failed-style>{failed}</p>{/if}
