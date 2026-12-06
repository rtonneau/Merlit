// The rules of the Confirm request panel (ConfirmDialog.svelte; ADR 0008, server side
// src/confirm.rs): when a click on its accept button counts, and the texts it shows.
//
// An accept counts only when it is hard to make by accident:
// - the button takes clicks only `ARM_MS` after the panel appeared, and again after the window
//   came back into focus or view (a click aimed at the page under it then does nothing);
// - the press must start on the armed button: a click already in progress when the panel appeared
//   ends somewhere else, or with no press on the button;
// - it must be a pointer's click made by the user (`isTrusted`, `detail` > 0): Enter, Space and a
//   script's `click()` do not accept;
// - the panel stops taking it `MARGIN_MS` before the request expires, so that no answer arrives late;
// - one accept per request; only an answer that never reached the server allows another.
// Escape does nothing. A rejection runs nothing, so it needs only the armed button.

import type { BatchStarted, Confirm, IngestStarted, Published } from '../generated/api.js';

/** How long after the panel appears (or the window comes back) its buttons take a click. */
export const ARM_MS = 1500;
/** How long before the request expires the panel stops taking an accept. */
export const MARGIN_MS = 2000;

/**
 * The request of the Confirm panel, as the server brings it (src/confirm.rs, the generated `Confirm`):
 * `preview` and `result` are the generated unions, one member per action.
 */
export type ConfirmRequest = Pick<Confirm, 'id' | 'action' | 'state' | 'expiresAt'> &
  Partial<Pick<Confirm, 'summary' | 'tab' | 'reason' | 'preview' | 'result'>>;

/** The result of a request that is done, by action (the generated `Confirm['result']` without null). */
type Done = NonNullable<Confirm['result']>;

/** What the guard needs of a pointer or click event. */
export interface GuardEvent {
  isTrusted?: boolean;
  button?: number;
  detail?: number;
}

const userPointer = (e: GuardEvent | null | undefined): boolean => e?.isTrusted === true && (e.button ?? 0) === 0;

export interface AcceptGuard {
  wait(): number;
  late(): boolean;
  armed(): boolean;
  open(): boolean;
  press(e: GuardEvent | null | undefined): void;
  click(e: GuardEvent | null | undefined): boolean;
  cancel(): void;
  rearm(): void;
  failed(): void;
}

export interface AcceptGuardOptions {
  now?: () => number;
  armMs?: number;
  expiresAt?: number;
  marginMs?: number;
}

/**
 * The accept guard of one request. `press(e)` on the button's pointerdown, `click(e)` on its click
 * (true: send the accept), `rearm()` when the window comes back, `failed()` when the accept never
 * reached the server.
 */
export function acceptGuard({
  now = Date.now,
  armMs = ARM_MS,
  expiresAt = Infinity,
  marginMs = MARGIN_MS,
}: AcceptGuardOptions = {}): AcceptGuard {
  let since = now();
  let pressed = false;
  let used = false;
  const guard: AcceptGuard = {
    /** Ms until the buttons take a click (0: they do). */
    wait: () => Math.max(0, since + armMs - now()),
    late: () => now() >= expiresAt - marginMs,
    armed: () => guard.wait() === 0,
    /** Can an accept still be made at all? */
    open: () => !used && !guard.late(),
    press(e) {
      pressed = guard.armed() && guard.open() && userPointer(e);
    },
    click(e) {
      const ok = pressed && guard.armed() && guard.open() && userPointer(e) && (e?.detail ?? 0) > 0;
      pressed = false;
      if (ok) used = true;
      return ok;
    },
    /** A press that leaves the button does not count. */
    cancel() {
      pressed = false;
    },
    rearm() {
      since = now();
      pressed = false;
    },
    failed() {
      used = false;
      guard.rearm();
    },
  };
  return guard;
}

/** Does the rename of an author merge it into an existing one? */
const merging = (request: ConfirmRequest): boolean =>
  request.preview !== undefined && 'merge' in request.preview && request.preview.merge !== null;

/** The panel's title for a request. */
export function title(request: ConfirmRequest): string {
  switch (request.action) {
    case 'publish':
      return 'Publish';
    case 'ingest':
      return 'Start an Ingest run';
    case 'batch':
      return 'Start a Batch';
    case 'ruling':
      return 'Save a Ruling';
    case 'done':
      return 'Mark the issue done';
    case 'tag_rename':
      return 'Rename a tag';
    case 'tag_remove':
      return 'Remove a tag';
    case 'author_rename':
      return merging(request) ? 'Merge two authors' : 'Rename an author';
    default:
      return 'Confirm';
  }
}

/** The label of the accept button: what it does. */
export function acceptLabel(request: ConfirmRequest): string {
  switch (request.action) {
    case 'publish':
      return 'Publish';
    case 'ingest':
      return 'Start the Ingest run';
    case 'batch':
      return 'Start the Batch';
    case 'ruling':
      return 'Save this Ruling';
    case 'done':
      return 'Mark done';
    case 'tag_rename':
      return 'Rename the tag';
    case 'tag_remove':
      return 'Remove the tag';
    case 'author_rename':
      return merging(request) ? 'Merge the authors' : 'Rename the author';
    default:
      return 'Accept';
  }
}

const plural = (n: number, one: string): string => `${String(n)} ${one}${n === 1 ? '' : 's'}`;

/** What a request that is done did, in one line, from its result. */
export function doneText(request: ConfirmRequest): string {
  const r: Done | undefined = request.result ?? undefined;
  switch (request.action) {
    case 'publish': {
      const p = r as Published | undefined;
      return `Published ${p?.subject ? `${String(p.commit)}: ${p.subject}` : 'the local commits'} (${plural(p?.pushed ?? 0, 'commit')} pushed).`;
    }
    case 'ingest':
      return `The Ingest run started; its status is in ${String((r as IngestStarted | undefined)?.status)}.`;
    case 'batch': {
      const b = r as BatchStarted | undefined;
      return `The Batch started with ${plural(b?.tasks.length ?? 0, 'task')}; its log is ${String(b?.log)}.`;
    }
    case 'ruling':
      return 'The Ruling is saved; the issue is decided. Nothing is committed.';
    case 'done':
      return 'The issue is done. Nothing is committed.';
    default:
      return `Done: ${plural((r as { changed?: unknown[] } | undefined)?.changed?.length ?? 0, 'card')} rewritten. Nothing is committed.`;
  }
}

const ENDED: Record<string, string> = {
  rejected: 'Rejected',
  expired: 'Expired',
  stale: 'Not run: it changed',
  cancelled: 'Cancelled',
  failed: 'Failed',
};

/** How a request ended, for the panel: `{ ok, text }`, or null while it waits or runs. */
export function outcome(request: ConfirmRequest | null | undefined): { ok: boolean; text: string } | null {
  if (!request || request.state === 'pending' || request.state === 'running') return null;
  if (request.state === 'done') return { ok: true, text: doneText(request) };
  const head = ENDED[request.state] ?? request.state;
  return { ok: false, text: request.reason ? `${head}: ${request.reason}` : `${head}.` };
}

/** `m:ss` until `at`, from `now`. */
export function countdown(at: number, now: number): string {
  const s = Math.max(0, Math.ceil((at - now) / 1000));
  return `${String(Math.floor(s / 60))}:${String(s % 60).padStart(2, '0')}`;
}

/**
 * The characters src/confirm.rs `hidden` refuses in what an agent sends, as inclusive code point
 * ranges (a test keeps the two lists alike), plus every noncharacter U+xFFFE / U+xFFFF.
 */
export const HIDDEN: readonly (readonly [number, number])[] = [
  [0x00ad, 0x00ad], [0x034f, 0x034f], [0x061c, 0x061c], [0x070f, 0x070f], [0x115f, 0x115f], [0x1160, 0x1160],
  [0x17b4, 0x17b4], [0x17b5, 0x17b5], [0x2800, 0x2800], [0x3164, 0x3164], [0xfeff, 0xfeff],
  [0xffa0, 0xffa0], [0x110bd, 0x110bd], [0x110cd, 0x110cd],
  [0x0600, 0x0605], [0x06dd, 0x06dd], [0x0890, 0x0891], [0x08e2, 0x08e2], [0x180b, 0x180f], [0x200b, 0x200f],
  [0x2028, 0x202e], [0x2060, 0x206f], [0xfe00, 0xfe0f], [0xfdd0, 0xfdef], [0xfff0, 0xfffb], [0xe000, 0xf8ff],
  [0x13430, 0x1343f], [0x1bca0, 0x1bca3], [0x1d173, 0x1d17a], [0xe0000, 0xe0fff],
  [0xf0000, 0x10ffff],
];

/** Is the code point invisible, or does it hide, join or reorder the text around it? */
export function hidden(code: number): boolean {
  return (code & 0xfffe) === 0xfffe || HIDDEN.some(([from, to]) => code >= from && code <= to);
}

const control = (code: number): boolean => code < 0x20 || (code >= 0x7f && code <= 0x9f);

type Text = string | number | null | undefined;

const asText = (text: Text): string => (text === null || text === undefined ? '' : String(text));

/**
 * `text` as the panel shows it: every control character (but line breaks and tabs with
 * `multiline`) and every hidden one replaced by its code, `⟦U+202E⟧`, so that text from an agent or
 * a file can neither hide nor reorder what is around it.
 */
export function visible(text: Text, { multiline = false }: { multiline?: boolean } = {}): string {
  let out = '';
  for (const ch of asText(text)) {
    const code = ch.codePointAt(0) ?? 0;
    if (multiline && (ch === '\n' || ch === '\t')) out += ch;
    else if (control(code) || hidden(code)) out += `⟦U+${code.toString(16).toUpperCase().padStart(4, '0')}⟧`;
    else out += ch;
  }
  return out;
}

/** The statuses the panel colours; any other shows plain. */
const STATUS_CLASSES = new Set(['open', 'decided', 'done', 'queued', 'running', 'failed', 'accepted', 'rejected', 'warning', 'error']);

/** The CSS class for a status read from a file: one of a fixed set, else none. */
export function statusClass(status: string | null | undefined): string {
  return status && STATUS_CLASSES.has(status) ? status : '';
}

/** Lines, characters and blank lines of a Ruling draft, as the panel counts them. */
export function draftStats(text: Text): { lines: number; chars: number; blank: number } {
  const all = asText(text);
  const lines = all.split('\n');
  return { lines: lines.length, chars: Array.from(all).length, blank: lines.filter((l) => !l.trim()).length };
}

/** A size in bytes, as the panel shows it. */
export function size(bytes: number): string {
  return bytes >= 1024 * 1024 ? `${(bytes / 1024 / 1024).toFixed(1)} MiB` : `${String(Math.ceil(bytes / 1024))} KiB`;
}
