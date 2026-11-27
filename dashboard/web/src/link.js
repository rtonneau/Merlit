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
// The Mobile Dashboard (`readOnly`) opens no channel.

import { readOnly as buildReadOnly } from './mode.js';

/** How long after a lost channel the tab opens a new one. */
export const RETRY_MS = 2000;
/** How often a released tab asks whether a channel is free (and what the state is). */
export const POLL_MS = 5000;

/** The state before the first `state` event. `online`: this tab holds a channel. */
export const INITIAL = Object.freeze({
  online: false,
  released: false,
  unreachable: false, // a released tab's last status request failed
  paused: false,
  agentConnected: false,
  activity: [],
});

const none = () => {};

/**
 * Open the link and keep it open. `onChange(state)` gets every new state (see `INITIAL`).
 * Returns `{ pause, resume, stop }`; pause and resume reject with the server's reason.
 * The other options exist for the tests.
 */
export function startLink({
  onChange = none,
  readOnly = buildReadOnly,
  EventSource = globalThis.EventSource,
  fetch = globalThis.fetch,
  window = globalThis.window,
  document = globalThis.document,
  timers = globalThis,
  now = Date.now,
  retryMs = RETRY_MS,
  pollMs = POLL_MS,
} = {}) {
  if (readOnly) return { pause: async () => {}, resume: async () => {}, stop: none };

  let state = { ...INITIAL };
  let source = null; // the channel
  let id = null; // this tab's id on that channel
  let focusedAt = document.hasFocus() ? now() : 0;
  let retry = null;
  let expiry = null; // when the agent stops counting as connected
  let poll = null; // a released tab's next status request
  let states = 0; // `state` events taken so far
  let commands = 0; // pause and resume answers applied
  let channels = 0; // channels opened
  let stopped = false;

  function publish(patch) {
    state = { ...state, ...patch };
    onChange(state);
  }

  /** Take over a status of the server. */
  function apply(status) {
    if (stopped) return;
    timers.clearTimeout(expiry);
    if (status.agentRecentMs > 0) {
      expiry = timers.setTimeout(() => publish({ agentConnected: false }), status.agentRecentMs);
    }
    publish({ paused: status.paused, agentConnected: status.agentConnected, activity: status.activity });
  }

  function close() {
    source?.close();
    source = null;
    id = null;
  }

  function offline() {
    close();
    timers.clearTimeout(expiry);
    publish({ online: false, released: false, unreachable: false, agentConnected: false });
  }

  function later() {
    timers.clearTimeout(retry);
    retry = timers.setTimeout(connect, retryMs);
  }

  function watch() {
    timers.clearTimeout(poll);
    poll = timers.setTimeout(look, pollMs);
  }

  /** A released tab asks for the status, and takes a channel if one is free. */
  async function look() {
    const opened = channels;
    const commanded = commands;
    let status = null;
    try {
      const r = await fetch('/api/link/status');
      if (r.ok) status = await r.json();
    } catch {
      // The server is down: ask again later.
    }
    if (stopped || channels !== opened) return; // focus took a channel meanwhile
    if (status?.freeChannels > 0) return connect();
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

  function connect() {
    timers.clearTimeout(retry);
    timers.clearTimeout(poll);
    retry = null;
    close();
    if (stopped) return;
    channels++;
    const sent = focusedAt;
    const channel = new EventSource(`/api/link/events?focusedAt=${sent}`);
    source = channel;
    // Events of a channel already replaced are ignored.
    const on = (name, handle) =>
      channel.addEventListener(name, (e) => {
        if (channel === source) handle(e);
      });
    on('hello', (e) => {
      id = JSON.parse(e.data).id;
      publish({ online: true, released: false, unreachable: false });
      if (focusedAt > sent) report(); // focused while the channel was opening
    });
    on('state', (e) => {
      states++;
      apply(JSON.parse(e.data));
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

  /** Tell the server when this tab last had focus. */
  async function report() {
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

  function focused() {
    focusedAt = now();
    if (state.released) {
      publish({ released: false });
      connect();
    } else {
      report();
    }
  }

  function shown() {
    if (document.visibilityState === 'visible' && document.hasFocus()) focused();
  }

  /** Pause or resume; works with or without a channel. */
  async function post(path) {
    const before = states;
    const r = await fetch(path, { method: 'POST' });
    const body = await r.json().catch(() => ({}));
    if (!r.ok) throw new Error(body.error ?? 'HTTP ' + r.status);
    // The answer is the state at the time of the command. A `state` event taken meanwhile may be
    // newer; the channel then brings every later one.
    if (states === before) {
      commands++;
      apply(body);
    }
  }

  window.addEventListener('focus', focused);
  document.addEventListener('visibilitychange', shown);
  connect();

  return {
    pause: () => post('/api/link/pause'),
    resume: () => post('/api/link/resume'),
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
