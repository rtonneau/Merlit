// The desktop tab's side of the Dashboard link (ADR 0008; the server side is src/link.rs).
//
// The tab keeps a channel open (Server-Sent Events). The server gives it an id (`hello`) and
// sends the link's state (`state`): paused, whether an agent called recently, the activity list.
// The tab reports when it has focus, and keeps that time to send it again when it reconnects:
// after a restart the server learns from it which tab was focused last. With more tabs than the
// server holds channels for, the least recently focused one gets `release`: it closes its
// channel. It takes one again when focused. Until then it asks for the status now and then,
// which keeps what it shows current, and takes a channel once one is free (other tabs closed,
// or the server restarted). It asks for none while all are taken, so it pushes no tab out.
//
// The channel also brings the agent's screen commands (`command`: `{id, name, args, expiresAt}`).
// `onCommand` runs them (src/screen), one at a time, and the tab answers with
// `POST /api/link/tabs/<tab id>/result`: `{command, ok: true, result}`, or
// `{command, ok: false, refused, error}`.
//
// The state, on a channel or from a status request, also lists the agent's latest changes to the
// base (`changes`, oldest first: `{at, what, views, paper, papers?, viewers}`; `changesDroppedAt`:
// the newest no longer listed). `onWrites(writes, missed)` gets those this tab has not taken yet,
// each once, in order with the commands: it shows them and loads again what is on screen.
//
// Confirm requests (src/confirm.rs): the channel brings `confirm` with the whole request
// (`{id, action, summary, tab, state, expiresAt, preview, ...}`) to the one tab that shows it;
// `onConfirm(request)` gets it. The state's `confirm` is the request that waits or runs
// (`{id, action, summary, tab, state, expiresAt}`, without the preview), or null; the first state
// that no longer carries the shown request calls `onConfirmEnded(id)` (it expired, the link was
// paused, the channel was lost, or it was answered). Only the user's click answers one:
// `accept(request, text)` and `reject(request)` post the id of the tab it was shown in. Nothing
// here answers a request by itself, and no command can.
//
// The Mobile Dashboard (`readOnly`) opens no channel.

import type { ConfirmRequest } from '../confirm/index.js';
import { readOnly as buildReadOnly } from '../mode.js';

/** How long after a lost channel the tab opens a new one. */
export const RETRY_MS = 2000;
/** How often a released tab asks whether a channel is free (and what the state is). */
export const POLL_MS = 5000;
/** How long before a command expires the tab gives up on it, so that its answer arrives. */
export const REPLY_MARGIN_MS = 2000;
/** The longest the commands wait for the screen to load again after an agent's change. */
export const WRITES_WAIT_MS = 10000;

/** One thing the agent did (src/link.rs `Activity`). */
export interface LinkActivity {
  time: string;
  action: string;
  outcome: string;
  detail: string;
}

/** A change the agent made to the base (src/link.rs `Change`). */
export interface LinkChange {
  at: number;
  what: string;
  views: string[];
  paper?: string | null;
  papers?: string[];
  viewers: boolean;
}

/** The Confirm request that waits or runs, as the state carries it (no preview). */
export type ConfirmSummary = Pick<ConfirmRequest, 'id' | 'action' | 'summary' | 'tab' | 'state' | 'expiresAt'>;

/** What the server sends as the link's status (`GET /api/link/status`, a `state` event). */
export interface LinkStatus {
  paused: boolean;
  agentConnected: boolean;
  agentRecentMs: number;
  tabs?: { id: string; focusedAt: number }[];
  freeChannels?: number;
  target?: string | null;
  activity: LinkActivity[];
  changes?: LinkChange[];
  changesDroppedAt?: number;
  confirm?: ConfirmSummary | null;
}

/** The state the tab shows (`INITIAL` before the first `state` event). */
export interface LinkState {
  online: boolean;
  released: boolean;
  unreachable: boolean;
  paused: boolean;
  agentConnected: boolean;
  activity: LinkActivity[];
  confirm: ConfirmSummary | null;
}

/** A screen command the agent sent. */
export interface LinkCommand {
  id: number;
  name: string;
  args: Record<string, unknown>;
  expiresAt: number;
}

/** An error that says whether the command would not run (`refused`) or tried and failed; `status` is the HTTP one. */
export type LinkError = Error & { refused?: boolean; status?: number };

/** The minimal EventSource the link uses (and the tests stub). */
export interface LinkChannel {
  addEventListener(type: string, listener: (e: MessageEvent<string>) => void): void;
  close(): void;
}

/** The minimal fetch response the link reads. */
export interface LinkResponse {
  ok: boolean;
  status: number;
  json(): Promise<unknown>;
}

export interface LinkTimers {
  setTimeout(fn: () => void, ms: number): unknown;
  clearTimeout(timer: unknown): void;
}

export interface LinkWindow {
  addEventListener(type: string, listener: () => void): void;
  removeEventListener(type: string, listener: () => void): void;
}

export interface LinkDocument extends LinkWindow {
  hasFocus(): boolean;
  visibilityState: string;
}

export interface StartLinkOptions {
  onChange?: (state: LinkState) => void;
  onCommand?: ((command: { id: number; name: string; args: Record<string, unknown> }, check: () => void) => Promise<unknown>) | null;
  onWrites?: ((writes: LinkChange[], missed: boolean) => unknown) | null;
  onConfirm?: ((request: ConfirmRequest) => void) | null;
  onConfirmEnded?: (id: string) => void;
  readOnly?: boolean;
  EventSource?: new (url: string) => LinkChannel;
  fetch?: (url: string, options?: RequestInit) => Promise<LinkResponse>;
  window?: LinkWindow;
  document?: LinkDocument;
  timers?: LinkTimers;
  now?: () => number;
  retryMs?: number;
  pollMs?: number;
}

/** What `startLink` returns. */
export interface Link {
  pause(): Promise<void>;
  resume(): Promise<void>;
  accept(request: ConfirmRequest, text?: string): Promise<ConfirmRequest>;
  reject(request: ConfirmRequest): Promise<ConfirmRequest>;
  read(requestId: string): Promise<ConfirmRequest>;
  stop(): void;
}

/** The state before the first `state` event. `online`: this tab holds a channel. */
export const INITIAL: Readonly<LinkState> = Object.freeze({
  online: false,
  released: false,
  unreachable: false, // a released tab's last status request failed
  paused: false,
  agentConnected: false,
  activity: [],
  confirm: null, // the Confirm request that waits or runs, as the state carries it
});

/** A command received and not yet answered. */
interface Job {
  command: LinkCommand;
  tab: string | null;
  deadline: number;
  over: boolean;
  lost: boolean;
  cancelled: boolean;
}

/** What the tab answers to a command. */
type Reply = { ok: true; result: unknown } | { ok: false; refused: boolean; error: string };

const none = (): void => {};

/** The answer of the server to a request of the tab, or an error with its reason and status. */
async function answerOf(r: LinkResponse): Promise<ConfirmRequest> {
  const body = await failureBody(r);
  if (!r.ok) throw Object.assign(new Error(body.error ?? 'HTTP ' + String(r.status)), { status: r.status });
  return body as unknown as ConfirmRequest;
}

/** The JSON body of a response, or an empty one when it is not JSON. */
async function failureBody(r: LinkResponse): Promise<{ error?: string }> {
  const body = await r.json().catch(() => ({}));
  return (typeof body === 'object' && body !== null ? body : {});
}

/**
 * Open the link and keep it open. `onChange(state)` gets every new state (see `INITIAL`).
 * `onCommand({id, name, args}, check)` runs a screen command and resolves to its result; it
 * calls `check()` right before it changes the screen, which throws once the command must not go
 * on (paused, too late, channel lost). An error with `refused: true` means it would not run it.
 * `onWrites(writes, missed)` takes the agent's changes (see above; `missed`: some are no longer
 * listed). What it returns is waited for before the next command.
 * `onConfirm(request)` takes a Confirm request this tab is to show, `onConfirmEnded(id)` learns
 * that the server no longer has it waiting or running.
 * Returns `{ pause, resume, accept, reject, read, stop }`; each rejects with the server's reason
 * (an error with its HTTP `status`, none when the server was not reached).
 * The other options exist for the tests.
 */
export function startLink({
  onChange = none,
  onCommand = null,
  onWrites = null,
  onConfirm = null,
  onConfirmEnded = none,
  readOnly = buildReadOnly,
  EventSource = globalThis.EventSource,
  fetch = globalThis.fetch,
  window = globalThis.window,
  document = globalThis.document,
  timers = globalThis,
  now = Date.now,
  retryMs = RETRY_MS,
  pollMs = POLL_MS,
}: StartLinkOptions = {}): Link {
  if (readOnly) {
    const nothing = (): Promise<never> => Promise.reject(new Error('the Mobile Dashboard has no Dashboard link'));
    return { pause: async () => {}, resume: async () => {}, accept: nothing, reject: nothing, read: nothing, stop: none };
  }

  let state: LinkState = { ...INITIAL };
  let source: LinkChannel | null = null; // the channel
  let id: string | null = null; // this tab's id on that channel
  let focusedAt = document.hasFocus() ? now() : 0;
  let retry: unknown = null;
  let expiry: unknown = null; // when the agent stops counting as connected
  let poll: unknown = null; // a released tab's next status request
  let states = 0; // `state` events taken so far
  let commands = 0; // pause and resume answers applied
  let channels = 0; // channels opened
  let stopped = false;
  const jobs = new Set<Job>(); // commands received and not yet answered
  let queue: Promise<unknown> = Promise.resolve(); // ends when what was last put in it has: commands and changes
  // The `at` of the latest change taken. What changed before the tab started is in what it loads.
  let taken = now();
  let showing: string | null = null; // the id of the Confirm request this tab shows, while the state carries it

  function publish(patch: Partial<LinkState>): void {
    state = { ...state, ...patch };
    onChange(state);
  }

  /** Take over a status of the server. */
  function apply(status: LinkStatus): void {
    if (stopped) return;
    // A pause ends the commands the tab holds, for good: a later resume does not bring them back.
    if (status.paused) for (const job of jobs) job.cancelled = true;
    timers.clearTimeout(expiry);
    if (status.agentRecentMs > 0) {
      expiry = timers.setTimeout(() => {
        publish({ agentConnected: false });
      }, status.agentRecentMs);
    }
    publish({
      paused: status.paused,
      agentConnected: status.agentConnected,
      activity: status.activity,
      confirm: status.confirm ?? null,
    });
    // A state comes after the `confirm` event it follows on the channel: one without the shown
    // request means the server ended it.
    if (showing !== null && status.confirm?.id !== showing) {
      const ended = showing;
      showing = null;
      onConfirmEnded(ended);
    }
    take(status);
  }

  /** Hand on the agent's changes this tab has not taken yet. */
  function take({ changes = [], changesDroppedAt = 0 }: LinkStatus): void {
    const writes = changes.filter((c) => c.at > taken);
    const missed = changesDroppedAt > taken;
    if (!writes.length && !missed) return;
    taken = Math.max(taken, changesDroppedAt, ...writes.map((c) => c.at));
    // In order with the commands, so that one sent after a change sees what it changed.
    if (onWrites) queue = queue.then(() => within(WRITES_WAIT_MS, () => onWrites(writes, missed)));
  }

  /** Resolves when `work` has ended, or failed, or after `ms`: it holds up nothing for good. */
  function within(ms: number, work: () => unknown): Promise<void> {
    return new Promise<void>((resolve) => {
      const timer = timers.setTimeout(resolve, ms);
      const done = () => {
        timers.clearTimeout(timer);
        resolve();
      };
      new Promise((ended) => {
        ended(work());
      }).then(done, done);
    });
  }

  function close(): void {
    source?.close();
    source = null;
    id = null;
  }

  function offline(): void {
    // The server has given up on the commands of a channel that broke.
    for (const job of jobs) job.lost = true;
    close();
    timers.clearTimeout(expiry);
    publish({ online: false, released: false, unreachable: false, agentConnected: false });
  }

  function later(): void {
    timers.clearTimeout(retry);
    retry = timers.setTimeout(connect, retryMs);
  }

  function watch(): void {
    timers.clearTimeout(poll);
    poll = timers.setTimeout(() => {
      void look();
    }, pollMs);
  }

  /** A released tab asks for the status, and takes a channel if one is free. */
  async function look(): Promise<void> {
    const opened = channels;
    const commanded = commands;
    let status: LinkStatus | null = null;
    try {
      const r = await fetch('/api/link/status');
      if (r.ok) status = (await r.json()) as LinkStatus;
    } catch {
      // The server is down: ask again later.
    }
    if (stopped || channels !== opened) return; // focus took a channel meanwhile
    if ((status?.freeChannels ?? 0) > 0) {
      connect();
      return;
    }
    // An answer asked before a pause or resume was applied may predate it.
    if (commands === commanded) {
      if (status) {
        publish({ unreachable: false });
        apply(status);
      } else {
        publish({ unreachable: true, agentConnected: false });
      }
    }
    watch();
  }

  function connect(): void {
    timers.clearTimeout(retry);
    timers.clearTimeout(poll);
    retry = null;
    close();
    if (stopped) return;
    channels++;
    const sent = focusedAt;
    const channel = new EventSource(`/api/link/events?focusedAt=${String(sent)}`);
    source = channel;
    // Events of a channel already replaced are ignored.
    const on = (name: string, handle: (e: MessageEvent<string>) => void): void => {
      channel.addEventListener(name, (e) => {
        if (channel === source) handle(e);
      });
    };
    on('hello', (e) => {
      id = (JSON.parse(e.data) as { id: string }).id;
      publish({ online: true, released: false, unreachable: false });
      if (focusedAt > sent) void report(); // focused while the channel was opening
    });
    on('state', (e) => {
      states++;
      apply(JSON.parse(e.data) as LinkStatus);
    });
    on('command', (e) => {
      receive(JSON.parse(e.data) as LinkCommand);
    });
    on('confirm', (e) => {
      const request = JSON.parse(e.data) as ConfirmRequest;
      // Shown only in the tab it was sent to, under the id it has now.
      if (!onConfirm || request.tab !== id) return;
      showing = request.id;
      onConfirm(request);
    });
    on('release', () => {
      close();
      // The state sent just before stays valid; `look` keeps it current.
      publish({ online: false, released: true });
      // Focused while the release was on its way: no further focus event will come.
      if (document.hasFocus()) {
        focusedAt = now();
        later();
      } else {
        watch();
      }
    });
    // A new EventSource instead of its own retry, which gives up on an HTTP error.
    on('error', () => {
      offline();
      later();
    });
  }

  function receive(command: LinkCommand): void {
    const job: Job = {
      command,
      tab: id,
      // The server's expiry time (same machine, same clock), so a command read late is not run.
      deadline: command.expiresAt - REPLY_MARGIN_MS,
      over: false,
      lost: false,
      cancelled: false, // by a pause
    };
    jobs.add(job);
    // In the order received, so that two commands never move the screen at once.
    queue = queue.then(() => perform(job));
  }

  async function perform(job: Job): Promise<void> {
    const tooLate = (): Error => new Error('the tab could not finish the command in time; it stops here');
    const check = (): void => {
      if (stopped || job.lost) throw new Error('the tab lost its channel while the command ran');
      if (job.cancelled || state.paused) {
        throw Object.assign(new Error('the user paused the Dashboard link'), { refused: true });
      }
      if (job.over || now() >= job.deadline) throw tooLate();
    };
    let timer: unknown = null;
    let reply: Reply;
    try {
      check();
      if (!onCommand) throw new Error('this tab runs no commands');
      const late = new Promise<never>((_, reject) => {
        timer = timers.setTimeout(() => {
          job.over = true;
          reject(tooLate());
        }, job.deadline - now());
      });
      const { id: commandId, name, args } = job.command;
      reply = { ok: true, result: await Promise.race([onCommand({ id: commandId, name, args }, check), late]) };
    } catch (e) {
      const refused = typeof e === 'object' && e !== null && 'refused' in e && e.refused === true;
      reply = { ok: false, refused, error: e instanceof Error ? e.message : String(e) };
    }
    timers.clearTimeout(timer);
    jobs.delete(job);
    // Not awaited: a slow answer holds up no command.
    if (!stopped && !job.lost) void answer(job, reply);
  }

  async function answer(job: Job, reply: Reply): Promise<void> {
    try {
      await fetch(`/api/link/tabs/${encodeURIComponent(String(job.tab))}/result`, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ command: job.command.id, ...reply }),
      });
    } catch {
      // The server is gone, and the agent's request with it.
    }
  }

  /** Tell the server when this tab last had focus. */
  async function report(): Promise<void> {
    const tab = id;
    if (!tab) return; // `hello` reports it
    try {
      const r = await fetch(`/api/link/tabs/${encodeURIComponent(tab)}/focus`, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ at: focusedAt }),
      });
      // The server no longer has this tab.
      if (r.status === 404 && tab === id) connect();
    } catch {
      // An unreachable server also ends the channel, whose error reconnects.
    }
  }

  function focused(): void {
    focusedAt = now();
    if (state.released) {
      publish({ released: false });
      connect();
    } else {
      void report();
    }
  }

  function shown(): void {
    if (document.visibilityState === 'visible' && document.hasFocus()) focused();
  }

  /** Pause or resume; works with or without a channel. */
  async function post(path: string): Promise<void> {
    const before = states;
    const r = await fetch(path, { method: 'POST' });
    const body = await failureBody(r);
    if (!r.ok) throw new Error(body.error ?? 'HTTP ' + String(r.status));
    // The answer is the state at the time of the command. A `state` event taken meanwhile may be
    // newer; the channel then brings every later one.
    if (states === before) {
      commands++;
      apply(body as unknown as LinkStatus);
    }
  }

  /** The user's answer to a Confirm request this tab shows: `verb` is accept or reject. */
  async function answerConfirm(request: ConfirmRequest, verb: 'accept' | 'reject', text?: string): Promise<ConfirmRequest> {
    const body: { tab: string | undefined; text?: string } = { tab: request.tab };
    if (text !== undefined) body.text = text;
    const r = await fetch(`/api/link/confirm/${encodeURIComponent(request.id)}/${verb}`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(body),
    });
    return answerOf(r);
  }

  window.addEventListener('focus', focused);
  document.addEventListener('visibilitychange', shown);
  connect();

  return {
    pause: () => post('/api/link/pause'),
    resume: () => post('/api/link/resume'),
    /** Run the request: resolves to it as it ended (done, failed or stale). */
    accept: (request, text) => answerConfirm(request, 'accept', text),
    reject: (request) => answerConfirm(request, 'reject'),
    /** The request as the server has it now. */
    read: async (requestId: string) => answerOf(await fetch(`/api/link/confirm/${encodeURIComponent(requestId)}`)),
    stop() {
      stopped = true;
      timers.clearTimeout(retry);
      timers.clearTimeout(poll);
      timers.clearTimeout(expiry);
      window.removeEventListener('focus', focused);
      document.removeEventListener('visibilitychange', shown);
      close();
    },
  };
}
