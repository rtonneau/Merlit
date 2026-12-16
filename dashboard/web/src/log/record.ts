// What the page tells the server's Log (`POST /api/log`): the buttons it pressed and the boxes it opened, which send
// nothing, and the errors the server cannot see (a script error, an unhandled rejection, a server that cannot be reached).
// A failed GET or a refused action is already in the Log, so the page does not repeat it.
// The rules are plain functions over a small element-like object, and the queue takes the way to send as an argument, so
// both run in node without a DOM.
import { errorText } from '../shared/errors.js';

/** One entry of `POST /api/log`. */
export interface PageEntry {
  kind: 'detail' | 'error';
  label: string;
  message?: string;
}

/** The part of an element the label of a button is read from. Its value is not in it, and is never read. */
export interface ButtonLike {
  getAttribute: (name: string) => string | null;
  textContent: string | null;
}

/** What stands for a button that has no aria-label, text or title. */
export const UNLABELLED = 'unlabelled button';

/** Longest label, in characters: the text of a big button (a row) is cut. */
const LABEL_MAX = 120;
/** Most distinct entries held while the server cannot be reached; the oldest go first. */
export const HELD_MAX = 100;
/** Most times one held error is sent again: a long outage ends as a count, not as a flood. */
export const REPEATS_MAX = 20;
/** Most entries one request takes (`PAGE_ENTRIES_MAX` of dashboard/src/log.rs). */
export const BATCH_MAX = 50;
/** Longest message, in characters (the server keeps 500). */
const MESSAGE_MAX = 500;

const squeeze = (s: string | null | undefined, max: number): string => {
  const t = (s ?? '').replace(/\s+/g, ' ').trim();
  return t.length > max ? t.slice(0, max - 1) + '…' : t;
};

/**
 * `Clicked: <label>`, the label being the aria-label, else the text, else the title of the button. Never the value of an
 * input, a select or a text area: a button without a label is named as such, not by what is typed beside it.
 */
export function pressText(button: ButtonLike): string {
  const label = squeeze(button.getAttribute('aria-label'), LABEL_MAX) || squeeze(button.textContent, LABEL_MAX) || squeeze(button.getAttribute('title'), LABEL_MAX);
  return 'Clicked: ' + (label || UNLABELLED);
}

export interface Recorder {
  /** A button pressed, a box opened: reported at the next send. */
  detail(label: string): void;
  /** An error the server cannot see. An identical one held already is counted, not held twice. */
  error(label: string, message: string): void;
  /** The server answered: send what is held. */
  retry(): void;
  /** Send what is held now, once, whatever the last send did (the page is going away). */
  flush(keepalive?: boolean): Promise<void>;
}

export interface RecorderOptions {
  /** Sends the entries; true when the server answered for good (also a refusal), false when it must be tried again. */
  send: (entries: PageEntry[], keepalive: boolean) => Promise<boolean>;
  /** Runs `fn` soon: sends go out in batches, about one request a second. */
  later?: (fn: () => void) => void;
}

interface Held {
  entry: PageEntry;
  times: number;
}

/**
 * The entries the page has to tell, held until the server takes them. A send that fails keeps them, in order, and stops
 * sending until `retry`; it makes no entry of its own, so the Log never feeds itself. Held in memory: a reload loses them.
 */
export function createRecorder({ send, later = (fn) => void setTimeout(fn, 1000) }: RecorderOptions): Recorder {
  let held: Held[] = [];
  let planned = false;
  let sending = false;
  let down = false;

  function plan() {
    if (planned || down) return;
    planned = true;
    later(() => {
      planned = false;
      void flush();
    });
  }

  function add(entry: PageEntry) {
    const same = entry.kind === 'error' ? held.find((h) => h.entry.kind === 'error' && h.entry.label === entry.label && h.entry.message === entry.message) : undefined;
    if (same) same.times = Math.min(same.times + 1, REPEATS_MAX);
    else held.push({ entry, times: 1 });
    held = held.slice(-HELD_MAX);
    plan();
  }

  async function flush(keepalive = false) {
    if (sending || held.length === 0) return;
    sending = true;
    // The first BATCH_MAX entries, an error held `times` over counting as that many.
    const batch: PageEntry[] = [];
    const taken: Held[] = [];
    while (held.length > 0 && batch.length < BATCH_MAX) {
      const h = held[0];
      const n = Math.min(h.times, BATCH_MAX - batch.length);
      for (let i = 0; i < n; i++) batch.push(h.entry);
      taken.push({ entry: h.entry, times: n });
      if (n === h.times) held.shift();
      else h.times -= n;
    }
    let delivered = false;
    try {
      delivered = await send(batch, keepalive);
    } catch {
      // as a send that failed: the entries stay
    }
    sending = false;
    if (!delivered) {
      down = true;
      held = [...taken, ...held].slice(-HELD_MAX);
    } else if (held.length > 0) {
      plan();
    }
  }

  return {
    detail: (label) => { add({ kind: 'detail', label: squeeze(label, LABEL_MAX) || UNLABELLED }); },
    error: (label, message) => { add({ kind: 'error', label: squeeze(label, LABEL_MAX) || 'Error', message: squeeze(message, MESSAGE_MAX) }); },
    retry() {
      down = false;
      if (held.length > 0) plan();
    },
    flush,
  };
}

/** The way to send for the page: false for a server that cannot be reached or that failed, true for any other answer. */
export async function postEntries(entries: PageEntry[], keepalive: boolean): Promise<boolean> {
  try {
    const r = await fetch('/api/log', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ entries }), keepalive });
    return r.status < 500;
  } catch {
    return false;
  }
}

/** The page's own recorder. */
export const record = createRecorder({ send: postEntries });

const PRESSABLE = 'button, [role="button"], input[type="button"], input[type="submit"], input[type="reset"]';

/**
 * Listens on the page: one capture-phase `click` on the document (a key press on a button fires it too), the script
 * errors and unhandled rejections, and the page going away, which sends what is held.
 */
export function installRecorder(rec: Recorder, win: Window = window): void {
  win.document.addEventListener(
    'click',
    (e) => {
      const button = e.isTrusted && e.target instanceof Element ? e.target.closest(PRESSABLE) : null;
      if (button) rec.detail(pressText(button));
    },
    true,
  );
  win.addEventListener('error', (e) => {
    // Chrome's own, harmless note that a layout was settled in two steps.
    if (e.message.startsWith('ResizeObserver loop')) return;
    rec.error('Script error', e.message + (e.filename ? ` (${e.filename}:${String(e.lineno)})` : ''));
  });
  win.addEventListener('unhandledrejection', (e) => {
    rec.error('Unhandled rejection', errorText(e.reason));
  });
  win.document.addEventListener('visibilitychange', () => {
    if (win.document.visibilityState === 'hidden') void rec.flush(true);
  });
}
