<script lang="ts">
  // The panel of one Confirm request (ADR 0008): what the agent asks to run, and the user's
  // Reject / accept buttons. The rules of the accept are in src/confirm; the server runs nothing
  // without it (src/confirm.rs). Everything the agent wrote is shown as plain text, never as HTML.
  // The panel takes no focus and leaves the views below it, and what is typed in them, alone; only
  // a Ruling's text can be edited, here, and the accept sends it as the user left it.
  //
  // `request`: the request as the `confirm` event brought it (mounted once per request id).
  // `gone`: the server no longer has it waiting (src/link `onConfirmEnded`).
  // `accept(request, text)`, `reject(request)`, `read(id)`: the link module's. `onclose()`: dismiss.
  import { untrack } from 'svelte';
  import { ARM_MS, MARGIN_MS, acceptGuard, acceptLabel, countdown, draftStats, outcome, size, statusClass, title, visible, type ConfirmRequest } from '../confirm/index.js';
  import type { AuthorRenamePreview, BatchPreview, CollectionGone, CollectionRemovePreview, DonePreview, IngestPreview, RulingPreview, TagRemovePreview, TagRenamePreview } from '../generated/api.js';
  import { errorMessage } from './errors.js';

  interface Props {
    request: ConfirmRequest;
    gone?: boolean;
    accept: (request: ConfirmRequest, text?: string) => Promise<ConfirmRequest>;
    reject: (request: ConfirmRequest) => Promise<ConfirmRequest>;
    read: (id: string) => Promise<ConfirmRequest>;
    onclose: () => void;
  }
  let { request, gone = false, accept, reject, read, onclose }: Props = $props();

  const shown = untrack(() => request);
  const guard = acceptGuard({ expiresAt: shown.expiresAt });
  const ruling = shown.action === 'ruling';
  // The server's preview for this action: the generated type of each action's preview.
  let text = $state(ruling ? (shown.preview as RulingPreview | undefined)?.draft ?? '' : '');
  // asking | sending (this tab's answer is on its way) | running (accepted; its end is awaited)
  // | ended
  let phase = $state('asking');
  let ended = $state<ConfirmRequest | null>(null); // the request as it ended
  let problem = $state(''); // why the last answer did not go through
  let now = $state(Date.now());
  let armed = $state(false);

  let late = $derived(now >= shown.expiresAt - MARGIN_MS);
  let result = $derived(outcome(ended));
  let canAccept = $derived(phase === 'asking' && armed && !late && (!ruling || text.trim() !== ''));

  $effect(() => {
    const tick = setInterval(() => {
      now = Date.now();
      armed = guard.armed();
    }, 200);
    // Coming back to the window starts the wait again: a click meant for the page does nothing.
    const back = () => {
      guard.rearm();
      armed = false;
    };
    const visible = () => {
      if (document.visibilityState === 'visible') back();
    };
    window.addEventListener('focus', back);
    document.addEventListener('visibilitychange', visible);
    return () => {
      clearInterval(tick);
      window.removeEventListener('focus', back);
      document.removeEventListener('visibilitychange', visible);
    };
  });

  /** Why closing the page now would lose input: a Ruling's text the user changed and did not send. */
  export function unsaved(): string | null {
    const draft = (shown.preview as RulingPreview | undefined)?.draft ?? '';
    return ruling && phase === 'asking' && text !== draft ? "the ruling of the agent's request has unsaved changes" : null;
  }

  /** Waiting again for the user's answer, with why the last one did not go through. */
  function askAgain(why: string) {
    problem = why;
    guard.failed();
    armed = false;
    phase = 'asking';
  }

  /** Show where the request is, as the server has it: ended, running, or still waiting. */
  async function settle(why = '') {
    let view: ConfirmRequest | null = null;
    try {
      view = await read(shown.id);
    } catch (e) {
      why = why || errorMessage(e);
    }
    if (view && view.state !== 'pending' && view.state !== 'running') {
      ended = view;
      phase = 'ended';
    } else if (view?.state === 'running') {
      phase = 'running'; // its end is told by `gone`
    } else if (gone) {
      ended = { ...shown, state: 'cancelled', reason: `it no longer waits (${why || 'unknown'})` };
      phase = 'ended';
    } else {
      askAgain(why);
    }
  }

  // Ended by the server (expired, paused, the tab's channel, answered elsewhere, or run to its
  // end): unless this tab's own answer is on its way, which brings the outcome itself.
  $effect(() => {
    const at = untrack(() => phase);
    if (gone && (at === 'asking' || at === 'running')) void settle();
  });

  async function answering(send: () => Promise<ConfirmRequest>) {
    phase = 'sending';
    problem = '';
    try {
      ended = await send();
      phase = 'ended';
    } catch (e) {
      const why = errorMessage(e);
      // A text the server refuses: it still waits, for a text it takes.
      if ((e as { status?: number }).status === 422) askAgain(why);
      // It no longer waits, or the answer was lost: ask the server where it is.
      else await settle(why);
    }
  }

  /** Send an answer; `answering` shows how it went, so nothing here waits for it. */
  function answer(send: () => Promise<ConfirmRequest>) {
    void answering(send);
  }

  function onAccept(e: MouseEvent) {
    if (!canAccept || !guard.click(e)) return;
    answer(() => accept(shown, ruling ? text : undefined));
  }

  function onReject() {
    if (phase !== 'asking' || !armed) return;
    answer(() => reject(shown));
  }

  const kind = (pdf: { kind: string; target: string | null }) => (pdf.kind === 'si' ? `supplement of ${v(pdf.target)}` : 'new paper');
  const holds = (c: CollectionGone) => (c.papers === null ? 'smart collection' : `${String(c.papers)} paper(s) of its own`);
  const mergeFields: Partial<Record<string, string>> = { full_name: 'Full name', orcid: 'ORCID', affiliation: 'Affiliation', email: 'E-mail' };
  // Text from the agent or a file, as shown: hidden and control characters as their codes.
  function v(t: string | number | null | undefined) {
    return visible(t);
  }
  function lines(t: string | number | null | undefined) {
    return visible(t, { multiline: true });
  }

  // The draft box grows with the text, so that all of it shows (the panel's body scrolls).
  let box = $state<HTMLTextAreaElement | null>(null);
  let stats = $derived(draftStats(text));
  $effect(() => {
    // eslint-disable-next-line @typescript-eslint/no-meaningless-void-operator -- reads `text`, so that the effect runs again when it changes
    void text;
    if (!box) return;
    box.style.height = 'auto';
    // eslint-disable-next-line @typescript-eslint/restrict-template-expressions -- a number of px; test/confirm.test.ts checks this line as written
    box.style.height = `${box.scrollHeight + 2}px`;
  });
</script>

<div
  role="dialog"
  aria-modal="false"
  aria-labelledby="confirm-title"
  class="fixed bottom-4 right-4 z-30 flex max-h-[80vh] w-[32rem] max-w-[calc(100vw-2rem)] flex-col rounded-xl border-2 border-violet-500 bg-white text-sm shadow-2xl dark:bg-slate-900"
  data-confirm={shown.id}>
  <div class="border-b border-slate-200 px-4 py-3 dark:border-slate-700">
    <p class="text-xs font-semibold uppercase tracking-wide text-violet-700 dark:text-violet-300">The agent asks you to confirm</p>
    <h2 id="confirm-title" class="mt-0.5 text-base font-semibold text-slate-900 dark:text-slate-100">{title(shown)}</h2>
    <p class="mt-0.5 break-words text-slate-700 dark:text-slate-300"><bdi>{v(shown.summary)}</bdi></p>
  </div>

  <div class="min-h-0 flex-1 overflow-y-auto px-4 py-3" data-confirm-body>
    {#if shown.action === 'ingest'}
      {@const p = shown.preview as IngestPreview}
      <ul class="list-none space-y-1 pl-0">
        {#each p.pdfs as pdf, i (i)}
          <li class="flex gap-2"><code class="break-all">{v(pdf.pdf)}</code><span class="text-slate-500">{kind(pdf)}, {size(pdf.bytes)}</span></li>
        {/each}
      </ul>
      <p class="mt-2">Agent budget: at most USD {p.budget} per PDF (USD {p.budgetTotal} in all). Each PDF is converted with Mistral OCR.</p>
    {:else if shown.action === 'batch'}
      {@const p = shown.preview as BatchPreview}
      <p>
        Start queues the selected tasks in the Data root; the batch launcher then runs <span class="font-medium">every queued task</span>,
        in a Staging copy of the Data root (batch <code>{v(p.date)}</code>), in this order:
      </p>
      <table class="mt-2 w-full text-left">
        <thead class="text-slate-500"><tr><th>Task</th><th>Paper</th><th>Now</th><th>Why it runs</th><th class="text-right">OCR pages</th></tr></thead>
        <tbody>
          {#each p.tasks as t, i (i)}
            <tr class={t.runs ? '' : 'text-slate-400'} data-batch-task={t.name}>
              <td><code>{v(t.name)}</code></td>
              <td>{v(t.paper)}</td>
              <td><span class="badge {statusClass(t.status)}">{v(t.status)}</span></td>
              <td>{t.selected ? 'selected' : 'queued already'}{t.runs ? '' : `; skipped: ${v(t.skip)}`}</td>
              <td class="text-right">{t.ocr_pages}</td>
            </tr>
          {/each}
        </tbody>
      </table>
      <p class="mt-2">
        {p.tasks.length} task(s), {p.tasks.filter((t) => !t.selected).length} of them queued already.
        OCR page cap: <span class="font-medium">{p.ocr_cap}</span>; {p.ocr_pages} of {p.ocr_pages_total} OCR pages fit it.
        A skipped task stays queued; an invalid task file (one the base check rejects) spends no OCR page.
      </p>
    {:else if shown.action === 'ruling' || shown.action === 'done'}
      {@const issue = (shown.preview as RulingPreview | DonePreview).issue}
      <p><span class="badge {statusClass(issue.status)}">{v(issue.status)}</span> <span class="font-medium"><bdi>{v(issue.title)}</bdi></span></p>
      <p class="mt-0.5 text-slate-500">issue <code>{v(issue.id)}</code>, paper <code>{v(issue.paper)}</code></p>
      <pre class="text mt-2 max-h-none">{lines(issue.body)}</pre>
      {#if ruling}
        <label class="mt-3 block font-medium" for="confirm-ruling">Ruling: the agent's draft, which you can edit</label>
        <textarea
          id="confirm-ruling"
          bind:this={box}
          class="mt-1 w-full resize-none overflow-hidden rounded-md border border-slate-300 p-2 dark:border-slate-600 dark:bg-slate-800"
          rows="3"
          bind:value={text}
          disabled={phase !== 'asking'}></textarea>
        <p class="text-xs text-slate-500" data-draft-stats>
          {stats.lines} line(s), {stats.chars} character(s){stats.blank ? `, ${String(stats.blank)} of the lines blank` : ''}; all of it is shown above.
          Saved as your ruling, with this text as you leave it. The issue becomes decided; nothing is committed.
        </p>
      {:else}
        <h3 class="mt-2 font-medium">Decision</h3>
        <pre class="text max-h-none">{lines(issue.decision)}</pre>
        <p class="text-xs text-slate-500">Only the status line changes, to done; nothing is committed.</p>
      {/if}
    {:else if shown.action === 'tag_rename' || shown.action === 'tag_remove' || shown.action === 'author_rename'}
      {@const p = shown.preview as AuthorRenamePreview | TagRenamePreview | TagRemovePreview}
      <dl class="names">
        {#if 'author' in p}
          <dt>Author</dt><dd><code>{v(p.author)}</code></dd>
          <dt>{p.merge ? 'Merged into' : 'New name'}</dt><dd><code>{v(p.name)}</code></dd>
        {:else}
          <dt>Tag</dt><dd><code>{v(p.tag)}</code></dd>
          {#if 'name' in p}<dt>New name</dt><dd><code>{v(p.name)}</code></dd>{/if}
        {/if}
      </dl>
      {#if 'merge' in p && p.merge}
        <table class="mt-2 w-full text-left text-xs">
          <thead class="text-slate-500"><tr><th></th><th>{v(p.merge.from)}</th><th>{v(p.merge.into)}</th><th>Kept</th></tr></thead>
          <tbody>
            {#each p.merge.fields as m, i (i)}
              <tr><td class="text-slate-500">{mergeFields[m.field] ?? v(m.field)}</td><td>{v(m.from)}</td><td>{v(m.into)}</td><td class="font-medium">{v(m.result)}</td></tr>
            {/each}
          </tbody>
        </table>
      {/if}
      <p class="mt-2">{p.cards.length} card(s) change{shown.action === 'tag_remove' ? ' (the tag is taken off them)' : ''}:</p>
      {#if p.cards.length}
        <ul class="mt-1 max-h-48 list-none overflow-y-auto rounded-md border border-slate-200 pl-0 text-xs dark:border-slate-700">
          {#each p.cards as c, i (i)}<li class="px-2 py-0.5"><code>{v(c.key || c.folder)}</code> <span class="text-slate-500">{v(c.folder)}</span></li>{/each}
        </ul>
      {/if}
      <p class="mt-2 text-xs text-slate-500">INDEX.md and library.bib are rebuilt; nothing is committed.</p>
    {:else if shown.action === 'collection_remove'}
      {@const p = shown.preview as CollectionRemovePreview}
      <p>{p.collections.length} collection(s) to delete:</p>
      <ul class="mt-1 list-none space-y-1 pl-0" data-collections-gone>
        {#each p.collections as c, i (i)}
          <li class="break-words"><bdi class="font-medium">{v(c.name)}</bdi> <span class="text-slate-500">{holds(c)}{#if c.parent !== null}, in <bdi>{v(c.parent)}</bdi>{/if}</span></li>
        {/each}
      </ul>
      <p class="mt-2">No paper is deleted: every paper stays in the Library. Nothing is committed.</p>
    {/if}
  </div>

  <div class="border-t border-slate-200 px-4 py-3 dark:border-slate-700">
    {#if phase === 'ended' && result}
      <p class="{result.ok ? 'ok' : 'err'} whitespace-pre-wrap break-words" role="status">{lines(result.text)}</p>
      <div class="mt-2 flex justify-end"><button type="button" class="btn" data-close onclick={onclose}>Close</button></div>
    {:else if phase === 'running'}
      <p class="warn" role="status">Accepted: it runs. Its outcome shows here when it ends.</p>
    {:else}
      {#if problem}<p class="err mb-2 break-words" role="alert">{v(problem)}</p>{/if}
      <div class="flex items-center gap-2">
        <button
          type="button"
          class="btn btn-primary"
          data-accept
          disabled={!canAccept}
          onpointerdown={(e) => {
            guard.press(e);
          }}
          onpointercancel={() => {
            guard.cancel();
          }}
          onclick={onAccept}>{acceptLabel(shown)}</button>
        <button type="button" class="btn" data-reject disabled={phase !== 'asking' || !armed} onclick={onReject}>Reject</button>
        <span class="ml-auto text-xs text-slate-500">
          {#if phase === 'sending'}
            Sending…
          {:else if late}
            It expires now.
          {:else}
            Expires in {countdown(shown.expiresAt, now)}
          {/if}
        </span>
      </div>
      <p class="mt-1 text-xs text-slate-500">
        {#if !armed && phase === 'asking'}The buttons take a click {ARM_MS / 1000} s after this panel appears or the window comes back. {/if}Accept with a mouse click; Enter does not accept.
      </p>
    {/if}
  </div>
</div>

<style>
  /* Text from an agent or a file never reorders what is around it. */
  code, span, td, th, dd, bdi, li { unicode-bidi: isolate; }
  pre { unicode-bidi: plaintext; }
  dl.names { display: grid; grid-template-columns: max-content minmax(0, 1fr); gap: 0.25rem 0.75rem; margin: 0; }
  dl.names dt { color: var(--color-slate-500); }
  dl.names dd { margin: 0; overflow-wrap: anywhere; }
</style>
