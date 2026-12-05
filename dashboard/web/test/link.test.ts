// Tests of the tab's side of the Dashboard link (src/link), with a stubbed EventSource,
// window, document, timers and fetch.
//
// Run with `npm test` (node --test).

import assert from 'node:assert/strict';
import { test } from 'vitest';

import type { ConfirmRequest } from '../src/confirm/index.js';
import {
  POLL_MS,
  REPLY_MARGIN_MS,
  RETRY_MS,
  WRITES_WAIT_MS,
  startLink,
  type Link,
  type ConfirmSummary,
  type LinkChange,
  type LinkError,
  type LinkDocument,
  type LinkState,
  type LinkStatus,
  type LinkWindow,
  type StartLinkOptions,
} from '../src/link/index.js';

type Listener = (event: never) => void;

/** A fake EventTarget: listeners by type, and `fire` to call them. */
function target<T extends object>(extra: T) {
  const listeners = new Map<string, Listener[]>();
  return {
    addEventListener: (type: string, fn: Listener) => listeners.set(type, [...(listeners.get(type) ?? []), fn]),
    removeEventListener: (type: string, fn: Listener) => listeners.set(type, (listeners.get(type) ?? []).filter((f) => f !== fn)),
    fire: (type: string, event?: unknown) => { (listeners.get(type) ?? []).forEach((fn) => { (fn as (e: unknown) => void)(event); }); },
    ...extra,
  };
}

interface Timer {
  fn: () => void;
  ms: number;
}

interface Request {
  url: string;
  method: string | undefined;
  headers: HeadersInit | Record<string, string>;
  body: string | undefined;
}

interface FakeChannel extends ReturnType<typeof target<object>> {
  url: string;
  closed: boolean;
  close(): void;
  send(type: string, data: unknown): void;
}

interface Reply {
  status: number;
  body: unknown;
}

interface TabOptions {
  focused?: boolean;
  readOnly?: boolean;
  reply?: (url: string) => Reply;
  onCommand?: StartLinkOptions['onCommand'];
  onWrites?: StartLinkOptions['onWrites'];
  onConfirm?: StartLinkOptions['onConfirm'];
  onConfirmEnded?: StartLinkOptions['onConfirmEnded'];
}

/** A tab: its fake browser, the channels it opened, the requests it sent and its states. */
function tab({ focused = false, readOnly = false, reply = () => ({ status: 204, body: null }), onCommand, onWrites, onConfirm, onConfirmEnded }: TabOptions = {}) {
  const channels: FakeChannel[] = [];
  const window = target({});
  const t = {
    channels,
    requests: [] as Request[],
    states: [] as LinkState[],
    pending: [] as Timer[],
    clock: 1000,
    hasFocus: focused,
    window,
    document: target({ hasFocus: () => t.hasFocus, visibilityState: 'visible' }),
    run: (ms: number): void => {
      const timer = t.pending.find((p) => p.ms === ms);
      assert.ok(timer, `no timer of ${String(ms)} ms`);
      t.pending = t.pending.filter((p) => p !== timer);
      timer.fn();
    },
    link: undefined as unknown as Link,
    last: (): FakeChannel => channels[channels.length - 1],
    state: (): LinkState => t.states[t.states.length - 1],
    focus: (): void => {
      t.hasFocus = true;
      t.window.fire('focus');
    },
  };
  class FakeEventSource {
    url: string;
    closed = false;
    private readonly events = target({});
    addEventListener = this.events.addEventListener;
    removeEventListener = this.events.removeEventListener;
    fire = this.events.fire;
    constructor(url: string) {
      this.url = url;
      channels.push(this);
    }
    close(): void {
      this.closed = true;
    }
    send(type: string, data: unknown): void {
      this.fire(type, { data: JSON.stringify(data) });
    }
  }
  const timers = {
    setTimeout: (fn: () => void, ms: number): Timer => {
      const timer = { fn, ms };
      t.pending.push(timer);
      return timer;
    },
    clearTimeout: (timer: unknown): void => {
      t.pending = t.pending.filter((p) => p !== timer);
    },
  };
  t.link = startLink({
    readOnly,
    EventSource: FakeEventSource as unknown as StartLinkOptions['EventSource'] & object,
    fetch: (url: string, options: RequestInit = {}) => {
      t.requests.push({ url, method: options.method, headers: options.headers ?? {}, body: options.body as string | undefined });
      const { status, body } = reply(url);
      return Promise.resolve({ ok: status < 300, status, json: () => Promise.resolve(body) });
    },
    window: t.window as unknown as LinkWindow,
    document: t.document as unknown as LinkDocument,
    timers,
    now: () => t.clock,
    onChange: (s) => t.states.push(s),
    onCommand,
    onWrites,
    onConfirm,
    onConfirmEnded,
  });
  return t;
}

/** The last element of a list the test knows is not empty. */
function lastOf<T>(list: T[]): T {
  const last = list[list.length - 1];
  assert.ok(last !== undefined, 'the list is empty');
  return last;
}

/** The list is empty (without narrowing its type, as `assert.deepEqual(list, [])` does). */
function empty(list: readonly unknown[], message?: string): void {
  assert.deepEqual([...list], [], message);
}

const settle = () => new Promise((resolve) => setImmediate(resolve));
const status = (patch: Partial<LinkStatus> = {}): LinkStatus => ({ paused: false, agentConnected: false, agentRecentMs: 0, tabs: [], freeChannels: 3, target: null, activity: [], ...patch });

interface FakeServer {
  status: LinkStatus;
  down?: boolean;
}

/** A tab whose requests get `server.status`, or fail while `server.down`. */
function releasedTab(server: FakeServer, options: TabOptions = {}) {
  const t = tab({
    ...options,
    reply: (url) => {
      if (server.down) throw new TypeError('fetch failed');
      return { status: 200, body: url.endsWith('/pause') ? status({ paused: true, freeChannels: 0 }) : server.status };
    },
  });
  t.last().send('hello', { id: 'tab-1' });
  t.last().send('release', {});
  /** Let the pending status request happen. */
  return Object.assign(t, {
    poll: async (): Promise<void> => {
      t.run(POLL_MS);
      await settle();
    },
  });
}

test('a read-only (Mobile) page opens no channel and sends nothing', async () => {
  const t = tab({ readOnly: true, focused: true });
  assert.equal(t.channels.length, 0);
  t.focus();
  await t.link.pause();
  await t.link.resume();
  t.link.stop();
  assert.equal(t.channels.length, 0);
  empty(t.requests);
  empty(t.states);
});

test('the tab opens a channel, takes its id and reports focus with it', async () => {
  const t = tab();
  assert.equal(t.last().url, '/api/link/events?focusedAt=0');
  t.last().send('hello', { id: 'tab-1' });
  assert.equal(t.state().online, true);
  empty(t.requests);
  t.clock = 2000;
  t.focus();
  await settle();
  assert.equal(t.requests.length, 1);
  assert.equal(t.requests[0].url, '/api/link/tabs/tab-1/focus');
  assert.equal(t.requests[0].method, 'POST');
  assert.deepEqual(JSON.parse(String(t.requests[0]?.body)), { at: 2000 });
  // the tab's requests are not marked as an agent's
  assert.ok(!Object.keys(t.requests[0].headers).some((h) => h.toLowerCase().includes('agent')));
});

test('a tab that has focus sends it with the channel; focus before hello is reported after it', async () => {
  const focused = tab({ focused: true });
  assert.equal(focused.last().url, '/api/link/events?focusedAt=1000');
  focused.last().send('hello', { id: 'tab-1' });
  await settle();
  empty(focused.requests);

  const late = tab();
  late.clock = 3000;
  late.focus();
  late.last().send('hello', { id: 'tab-2' });
  await settle();
  assert.deepEqual(JSON.parse(String(late.requests[0]?.body)), { at: 3000 });
});

test('a tab that becomes visible with focus reports it', async () => {
  const t = tab();
  t.last().send('hello', { id: 'tab-1' });
  t.document.fire('visibilitychange');
  await settle();
  assert.equal(t.requests.length, 0, 'visible without focus');
  t.hasFocus = true;
  t.document.fire('visibilitychange');
  await settle();
  assert.equal(t.requests.length, 1);
});

test('after a lost channel the tab opens a new one with its last focus time', async () => {
  const t = tab();
  t.last().send('hello', { id: 'tab-old' });
  t.clock = 5000;
  t.focus();
  await settle();
  const first = t.last();
  first.send('state', status({ paused: true }));
  first.fire('error'); // the server stopped
  assert.equal(first.closed, true);
  assert.equal(t.state().online, false);
  assert.equal(t.channels.length, 1, 'it waits before the next try');
  t.run(RETRY_MS);
  assert.equal(t.last().url, '/api/link/events?focusedAt=5000');
  t.last().fire('error'); // still down
  t.run(RETRY_MS);
  assert.equal(t.channels.length, 3);
  t.last().send('hello', { id: 'tab-new' });
  t.last().send('state', status()); // the restarted server is not paused
  assert.equal(t.state().online, true);
  assert.equal(t.state().paused, false);
  // a late event of a replaced channel changes nothing
  first.send('state', status({ paused: true }));
  assert.equal(t.state().paused, false);
  t.clock = 6000;
  t.focus();
  await settle();
  assert.equal(lastOf(t.requests).url, '/api/link/tabs/tab-new/focus');
});

test('a tab the server no longer knows opens a new channel', async () => {
  const t = tab({ reply: () => ({ status: 404, body: { error: 'no connected tab' } }) });
  t.last().send('hello', { id: 'tab-1' });
  t.focus();
  await settle();
  assert.equal(t.channels.length, 2);
  assert.equal(t.channels[0].closed, true);
});

test('a released tab waits for focus before it takes a channel again', () => {
  const t = tab();
  t.last().send('hello', { id: 'tab-1' });
  t.last().send('release', {});
  assert.equal(t.last().closed, true);
  assert.equal(t.state().online, false);
  assert.equal(t.state().released, true);
  assert.deepEqual(t.pending.map((p) => p.ms), [POLL_MS], 'no retry, only the check for a free channel');
  t.clock = 7000;
  t.focus();
  assert.equal(t.channels.length, 2);
  assert.equal(t.last().url, '/api/link/events?focusedAt=7000');
  assert.equal(t.state().released, false);
});

test('a release that reaches a focused tab is answered by a new channel after a while', () => {
  const t = tab({ focused: true });
  t.clock = 8000;
  t.last().send('release', {});
  t.run(RETRY_MS);
  assert.equal(t.last().url, '/api/link/events?focusedAt=8000');
});

test('while every channel is taken a released tab only asks, and shows what it is told', async () => {
  const activity = [{ time: '2026-01-01T10:00:00+01:00', action: 'GET /api/link/status', outcome: 'refused' as const, detail: 'paused' }];
  const server = { status: status({ freeChannels: 0, paused: true, agentConnected: true, agentRecentMs: 200000, activity }) };
  const t = releasedTab(server);
  for (let i = 0; i < 5; i++) await t.poll();
  assert.equal(t.channels.length, 1, 'no new channel, so no tab is pushed out');
  assert.deepEqual(t.requests.map((r) => [r.url, r.method]), Array(5).fill(['/api/link/status', undefined]));
  assert.equal(t.state().released, true);
  assert.equal(t.state().paused, true);
  assert.equal(t.state().agentConnected, true);
  assert.deepEqual(t.state().activity, activity);
});

test('a released tab takes a channel when all the holders are gone', async () => {
  const server = { status: status({ freeChannels: 0 }) };
  const t = releasedTab(server);
  await t.poll();
  assert.equal(t.channels.length, 1);
  server.status = status({ freeChannels: 4 }); // every holder disconnected
  await t.poll();
  assert.equal(t.channels.length, 2);
  assert.equal(t.last().url, '/api/link/events?focusedAt=0', 'it was not focused: it claims no focus time');
  empty(t.pending, 'it stops asking');
  t.last().send('hello', { id: 'tab-2' });
  assert.equal(t.state().online, true);
  assert.equal(t.state().released, false);
});

test('a released tab keeps asking while the server is down and comes back after the restart', async () => {
  const server: FakeServer = { status: status({ freeChannels: 0, agentConnected: true, agentRecentMs: 200000 }) };
  const t = releasedTab(server);
  await t.poll();
  server.down = true;
  await t.poll();
  assert.equal(t.state().agentConnected, false);
  assert.equal(t.state().unreachable, true, 'it no longer blames the other tabs');
  assert.equal(t.state().released, true, 'focus still connects at once');
  await t.poll();
  assert.equal(t.channels.length, 1);
  server.down = false;
  await t.poll(); // back, every channel still taken
  assert.equal(t.state().unreachable, false);
  server.status = status({ freeChannels: 4 });
  await t.poll();
  assert.equal(t.channels.length, 2);
});

test('an answer that arrives after focus gave the tab a channel opens no second one', async () => {
  let answer: (value: LinkStatus) => void = () => {};
  const t = tab({ reply: () => ({ status: 200, body: new Promise<LinkStatus>((resolve) => {
    answer = resolve;
  }) }) });
  t.last().send('hello', { id: 'tab-1' });
  t.last().send('release', {});
  t.run(POLL_MS);
  await settle();
  t.focus();
  assert.equal(t.channels.length, 2);
  answer(status({ freeChannels: 2, paused: true }));
  await settle();
  assert.equal(t.channels.length, 2);
  assert.equal(t.state().paused, false);
  empty(t.pending);
});

test('an answer asked before a pause does not undo it on a released tab', async () => {
  let answer: (value: LinkStatus) => void = () => {};
  const t = tab({
    reply: (url) => ({
      status: 200,
      body: url.endsWith('/pause') ? status({ paused: true }) : new Promise<LinkStatus>((resolve) => {
    answer = resolve;
  }),
    }),
  });
  t.last().send('hello', { id: 'tab-1' });
  t.last().send('release', {});
  t.run(POLL_MS);
  await settle();
  await t.link.pause();
  assert.equal(t.state().paused, true);
  answer(status({ freeChannels: 0 })); // from before the pause
  await settle();
  assert.equal(t.state().paused, true);
  assert.deepEqual(t.pending.map((p) => p.ms), [POLL_MS], 'and it goes on asking');
});

test('stop ends the questions of a released tab', () => {
  const t = releasedTab({ status: status({ freeChannels: 4 }) });
  t.link.stop();
  empty(t.pending);
  assert.equal(t.channels.length, 1);
});

test('a tab released as it connects shows the state sent before the release', () => {
  const t = tab();
  t.last().send('hello', { id: 'tab-5' });
  t.last().send('state', status({ freeChannels: 0, paused: true, agentConnected: true, agentRecentMs: 300000 }));
  t.last().send('release', {});
  assert.equal(t.state().released, true);
  assert.equal(t.state().paused, true);
  assert.equal(t.state().agentConnected, true);
});

test('the state follows the server, and the agent stops counting as connected in time', () => {
  const t = tab();
  const activity = [{ time: '2026-01-01T10:00:00+01:00', action: 'GET /api/link/status', outcome: 'refused' as const, detail: 'paused' }];
  t.last().send('hello', { id: 'tab-1' });
  t.last().send('state', status({ agentConnected: true, agentRecentMs: 300000, activity }));
  assert.equal(t.state().agentConnected, true);
  assert.deepEqual(t.state().activity, activity);
  // a later call restarts the wait
  t.last().send('state', status({ agentConnected: true, agentRecentMs: 299000, activity }));
  assert.equal(t.pending.length, 1);
  t.run(299000);
  assert.equal(t.state().agentConnected, false);
  assert.deepEqual(t.state().activity, activity);
});

test('pause and resume post to the server, with or without a channel', async () => {
  const t = tab({ reply: (url) => ({ status: 200, body: status({ paused: url.endsWith('/pause') }) }) });
  t.last().fire('error'); // no channel
  await t.link.pause();
  assert.equal(t.state().paused, true);
  await t.link.resume();
  assert.equal(t.state().paused, false);
  assert.deepEqual(
    t.requests.map((r) => [r.method, r.url]),
    [
      ['POST', '/api/link/pause'],
      ['POST', '/api/link/resume'],
    ],
  );
});

test('a pause answer that arrives after a newer state does not undo it', async () => {
  let answer: (value: LinkStatus) => void = () => {};
  const t = tab({ reply: () => ({ status: 200, body: new Promise<LinkStatus>((resolve) => {
    answer = resolve;
  }) }) });
  t.last().send('hello', { id: 'tab-1' });
  const pausing = t.link.pause();
  await settle();
  const activity = [{ time: '2026-01-01T10:00:00+01:00', action: 'GET /api/link/status', outcome: 'refused' as const, detail: 'paused' }];
  t.last().send('state', status({ paused: true }));
  t.last().send('state', status({ paused: true, activity })); // the agent was refused meanwhile
  answer(status({ paused: true })); // the state at the time of the pause
  await pausing;
  assert.equal(t.state().paused, true);
  assert.deepEqual(t.state().activity, activity);
});

test('a failed pause rejects with the reason of the server', async () => {
  const t = tab({ reply: () => ({ status: 403, body: { error: 'not from here' } }) });
  await assert.rejects(t.link.pause(), /not from here/);
});

test('stop closes the channel and ends the retries and the focus reports', async () => {
  const t = tab();
  t.last().send('hello', { id: 'tab-1' });
  t.last().fire('error');
  t.link.stop();
  empty(t.pending);
  t.focus();
  await settle();
  assert.equal(t.channels.length, 1);
  assert.equal(t.channels[0].closed, true);
  empty(t.requests);
});

// Screen commands. The tab's clock starts at 1000 and the server waits 20 s.
const BUDGET = 20000 - REPLY_MARGIN_MS;
const command = (id: number, name = 'view', args: Record<string, unknown> = {}) => ({ id, name, args, expiresAt: 21000 });

/** A tab with a channel whose commands run `onCommand`; `answers()` are the bodies it posted. */
function commanded(onCommand: StartLinkOptions['onCommand'], options: TabOptions = {}) {
  const t = tab({ onCommand, ...options });
  t.last().send('hello', { id: 'tab-1' });
  return Object.assign(t, {
    answers: () =>
      t.requests.filter((r) => r.url.endsWith('/result')).map((r) => JSON.parse(String(r.body)) as Answer),
  });
}

/** The body the tab posts as the answer to a command. */
interface Answer {
  command: number;
  ok: boolean;
  result?: unknown;
  refused?: boolean;
  error?: string;
}

/** A command handler whose every call waits until the test ends it. */
function held() {
  const calls: { cmd: { id: number; name: string; args: Record<string, unknown> }; check: () => void; resolve: (value: unknown) => void; reject: (reason: unknown) => void }[] = [];
  const handler: NonNullable<StartLinkOptions['onCommand']> = (cmd, check) =>
    new Promise((resolve, reject) => calls.push({ cmd, check, resolve, reject }));
  return { calls, handler };
}

test('a command is run and its result sent back as the answer of this tab', async () => {
  const seen: unknown[] = [];
  const t = commanded((cmd, check) => {
    check();
    seen.push(cmd);
    return Promise.resolve({ screen: { view: 'Issues' } });
  });
  t.last().send('command', command(7, 'view', { view: 'Issues' }));
  await settle();
  assert.deepEqual(seen, [{ id: 7, name: 'view', args: { view: 'Issues' } }]);
  assert.equal(t.requests.length, 1);
  assert.equal(t.requests[0].url, '/api/link/tabs/tab-1/result');
  assert.equal(t.requests[0].method, 'POST');
  assert.ok(!Object.keys(t.requests[0].headers).some((h) => h.toLowerCase().includes('agent')));
  assert.deepEqual(t.answers(), [{ command: 7, ok: true, result: { screen: { view: 'Issues' } } }]);
  empty(t.pending, 'no timer is left');
});

test('the answer tells a refusal from a failure', async () => {
  const t = commanded((cmd) => {
    if (cmd.name === 'no') return Promise.reject(Object.assign(new Error('unknown view "x"'), { refused: true }));
    return Promise.reject(new Error('HTTP 500'));
  });
  t.last().send('command', command(1, 'no'));
  t.last().send('command', command(2, 'broken'));
  await settle();
  assert.deepEqual(t.answers(), [
    { command: 1, ok: false, refused: true, error: 'unknown view "x"' },
    { command: 2, ok: false, refused: false, error: 'HTTP 500' },
  ]);
});

test('commands run one at a time, in the order received', async () => {
  const { calls, handler } = held();
  const t = commanded(handler);
  t.last().send('command', command(1));
  t.last().send('command', command(2));
  await settle();
  assert.equal(calls.length, 1, 'the second waits');
  calls[0].resolve('first');
  await settle();
  assert.equal(calls.length, 2);
  calls[1].resolve('second');
  await settle();
  assert.deepEqual(t.answers().map((a) => [a.command, a.result]), [[1, 'first'], [2, 'second']]);
});

test('a command that does not end in time is answered, may change nothing more, and frees the next', async () => {
  const { calls, handler } = held();
  const t = commanded(handler);
  t.last().send('command', command(1));
  t.last().send('command', command(2));
  await settle();
  calls[0].check();
  t.run(BUDGET);
  await settle();
  assert.equal(t.answers().length, 1);
  assert.equal(t.answers()[0].ok, false);
  assert.match(String(t.answers()[0]?.error), /could not finish the command in time/);
  assert.throws(() => { calls[0].check(); }, /in time/);
  assert.equal(calls.length, 2);
  calls[0].resolve('too late');
  calls[1].resolve('done');
  await settle();
  assert.deepEqual(t.answers().map((a) => [a.command, a.ok]), [[1, false], [2, true]]);
});

test('a command whose time passed while it waited in the queue is not run', async () => {
  const { calls, handler } = held();
  const t = commanded(handler);
  t.last().send('command', command(1));
  t.last().send('command', command(2));
  await settle();
  t.clock += BUDGET; // the tab was slow
  assert.throws(() => { calls[0].check(); }, /in time/);
  calls[0].resolve('first');
  await settle();
  assert.equal(calls.length, 1);
  assert.deepEqual(t.answers().map((a) => [a.command, a.ok]), [[1, true], [2, false]]);
});

test('after a pause a command changes nothing more, and a queued one is not run', async () => {
  const { calls, handler } = held();
  const t = commanded(handler);
  t.last().send('command', command(1));
  t.last().send('command', command(2));
  await settle();
  t.last().send('state', status({ paused: true }));
  assert.throws(() => { calls[0].check(); }, (e: LinkError) => e.refused === true && /paused/.test(e.message));
  calls[0].reject(new Error('stopped'));
  await settle();
  assert.equal(calls.length, 1);
  assert.equal(t.answers()[1].refused, true);
});

test('the commands of a broken channel stop and are not answered', async () => {
  const { calls, handler } = held();
  const t = commanded(handler);
  t.last().send('command', command(1));
  t.last().send('command', command(2));
  await settle();
  t.last().fire('error'); // the server has given up on them
  t.run(RETRY_MS);
  t.last().send('hello', { id: 'tab-2' });
  assert.throws(() => { calls[0].check(); }, /lost its channel/);
  calls[0].resolve('late');
  await settle();
  assert.equal(calls.length, 1);
  empty(t.answers());
  // a command of the new channel is answered under the new id
  t.last().send('command', command(3));
  await settle();
  calls[1].resolve('new');
  await settle();
  assert.equal(lastOf(t.requests).url, '/api/link/tabs/tab-2/result');
});

test('a released tab still answers the command it got, under the id it had', async () => {
  const { calls, handler } = held();
  const t = commanded(handler);
  t.last().send('command', command(1));
  t.last().send('release', {});
  await settle();
  calls[0].check();
  calls[0].resolve('done');
  await settle();
  assert.equal(lastOf(t.requests).url, '/api/link/tabs/tab-1/result');
});

test('a stopped link answers nothing', async () => {
  const { calls, handler } = held();
  const t = commanded(handler);
  t.last().send('command', command(1));
  await settle();
  t.link.stop();
  assert.throws(() => { calls[0].check(); });
  calls[0].resolve('done');
  await settle();
  empty(t.requests);
});

test('an answer the server does not take holds up no later command', async () => {
  const t = commanded(() => Promise.resolve('ok'), {
    reply: () => {
      throw new TypeError('fetch failed');
    },
  });
  t.last().send('command', command(1));
  t.last().send('command', command(2));
  await settle();
  assert.deepEqual(t.answers().map((a) => a.command), [1, 2]);
});

test('a command the tab reads after it has expired is not run', async () => {
  const { calls, handler } = held();
  const t = commanded(handler);
  t.clock = 60000; // the page was blocked while the command waited on the channel
  t.last().send('command', command(1));
  await settle();
  assert.equal(calls.length, 0);
  assert.equal(t.answers()[0].ok, false);
  assert.match(String(t.answers()[0]?.error), /in time/);
});

test('a pause ends the commands the tab holds for good, even after a resume', async () => {
  const { calls, handler } = held();
  const t = commanded(handler);
  t.last().send('command', command(1));
  t.last().send('command', command(2));
  await settle();
  t.last().send('state', status({ paused: true }));
  t.last().send('state', status({ paused: false })); // resumed before the command went on
  assert.equal(t.state().paused, false);
  assert.throws(() => { calls[0].check(); }, (e: LinkError) => e.refused === true && /paused/.test(e.message));
  calls[0].reject(new Error('stopped'));
  await settle();
  assert.equal(calls.length, 1, 'the queued command is not run');
  assert.deepEqual(t.answers().map((a) => [a.command, a.ok]), [[1, false], [2, false]]);
  assert.equal(t.answers()[1].refused, true);
  // a command sent after the resume runs
  t.last().send('command', command(3));
  await settle();
  assert.equal(calls.length, 2);
  calls[1].check();
});

test("the answers of the tab's own pause and resume end the commands it holds too", async () => {
  const { calls, handler } = held();
  const t = commanded(handler, {
    reply: (url) =>
      url.endsWith('/result') ? { status: 204, body: null } : { status: 200, body: status({ paused: url.endsWith('/pause') }) },
  });
  t.last().send('command', command(1));
  await settle();
  t.last().send('release', {}); // no channel brings states any more
  await t.link.pause();
  await t.link.resume();
  assert.equal(t.state().paused, false);
  assert.throws(() => { calls[0].check(); }, /paused/);
});

// The agent's changes to the base, which the state lists. The tab's clock starts at 1000.
const change = (at: number): LinkChange => ({ at, what: 'add tag: x', views: ['Tags'], paper: null, viewers: false });

/** The `at` of the changes handed to the tab's `onWrites`, call by call, and `missed`. */
function taking() {
  const calls: [number[], boolean][] = [];
  return { calls, onWrites: (writes: LinkChange[], missed: boolean) => calls.push([writes.map((w) => w.at), missed]) };
}

test('the tab takes each change of the agent once, and none from before it started', async () => {
  const { calls, onWrites } = taking();
  const t = commanded(null, { onWrites });
  t.last().send('state', status({ changes: [change(900), change(1000)] }));
  await settle();
  empty(calls);
  const state = status({ changes: [change(900), change(1500), change(1600)] });
  t.last().send('state', state);
  t.last().send('state', state);
  await settle();
  assert.deepEqual(calls, [[[1500, 1600], false]]);
  // a new channel brings the state again, with what is new in it
  t.last().fire('error');
  t.run(RETRY_MS);
  t.last().send('state', status({ changes: [change(1600), change(1700)] }));
  await settle();
  assert.deepEqual(calls.slice(1), [[[1700], false]]);
  assert.deepEqual(t.pending.filter((p) => p.ms === WRITES_WAIT_MS), [], 'no timer is left');
});

test('changes the state no longer lists are reported as missed, once', async () => {
  const { calls, onWrites } = taking();
  const t = commanded(null, { onWrites });
  t.last().send('state', status({ changesDroppedAt: 900 }));
  await settle();
  empty(calls, 'dropped before the tab started');
  const state = status({ changes: [change(2000)], changesDroppedAt: 1900 });
  t.last().send('state', state);
  t.last().send('state', state);
  await settle();
  assert.deepEqual(calls, [[[2000], true]]);
});

test('a released tab takes the changes from its status requests', async () => {
  const { calls, onWrites } = taking();
  const server = { status: status({ freeChannels: 0, changes: [change(1500)] }) };
  const t = releasedTab(server, { onWrites });
  await t.poll();
  await t.poll();
  assert.deepEqual(calls, [[[1500], false]]);
});

test('the screen loads again after a change before a later command runs', async () => {
  const order: string[] = [];
  let loaded: () => void = () => {};
  const t = commanded(() => Promise.resolve(order.push('command')), {
    onWrites: () =>
      new Promise<void>((resolve) => {
        loaded = () => {
          order.push('loaded');
          resolve();
        };
      }),
  });
  t.last().send('state', status({ changes: [change(1500)] }));
  t.last().send('command', command(1));
  await settle();
  empty(order, 'the command waits');
  loaded();
  await settle();
  assert.deepEqual(order, ['loaded', 'command']);
});

test('a load that does not end, or fails, holds up no command for good', async () => {
  const hangs = () => new Promise(() => {});
  const rejects = () => Promise.reject(new Error('HTTP 500'));
  const throws = () => {
    throw new Error('broken');
  };
  for (const onWrites of [hangs, rejects, throws]) {
    const ran: number[] = [];
    const t = commanded((cmd) => Promise.resolve(ran.push(cmd.id)), { onWrites });
    t.last().send('state', status({ changes: [change(1500)] }));
    t.last().send('command', command(1));
    await settle();
    if (onWrites === hangs) {
      empty(ran);
      t.run(WRITES_WAIT_MS);
      await settle();
    }
    assert.deepEqual(ran, [1], onWrites.toString());
  }
});

test('the answer to a pause hands on its changes too', async () => {
  const { calls, onWrites } = taking();
  const t = commanded(null, {
    onWrites,
    reply: () => ({ status: 200, body: status({ paused: true, changes: [change(1500)] }) }),
  });
  await t.link.pause();
  await settle();
  assert.deepEqual(calls, [[[1500], false]]);
});

// Confirm requests.
const asked = (id: string, tab = 'tab-1'): ConfirmRequest => ({ id, action: 'done', summary: 'Mark done issue x', tab, state: 'pending', expiresAt: 601000, preview: { issue: { id: 'x', title: 't', status: 'open', paper: 'A_1', severity: 'minor', body: '', decision: null } } });
const summary = (id: string, state: ConfirmSummary['state'] = 'pending'): ConfirmSummary => ({ id, action: 'done', summary: 'Mark done issue x', tab: 'tab-1', state, expiresAt: 601000 });

/** A tab with a channel that notes the Confirm requests it is to show, and those that ended. */
function confirming(options = {}) {
  const shown: ConfirmRequest[] = [];
  const ended: string[] = [];
  const t = commanded(null, { onConfirm: (r) => shown.push(r), onConfirmEnded: (id) => ended.push(id), ...options });
  return Object.assign(t, { shown, ended });
}

test('a Confirm request is shown only in the tab it was sent to, and the state says it waits', () => {
  const t = confirming();
  t.last().send('confirm', asked('c-1', 'tab-2'));
  empty(t.shown, 'sent to another tab');
  t.last().send('confirm', asked('c-1'));
  assert.deepEqual(t.shown, [asked('c-1')]);
  t.last().send('state', status({ confirm: summary('c-1') }));
  assert.deepEqual(t.state().confirm, summary('c-1'));
  t.last().send('state', status({ confirm: summary('c-1', 'running') }));
  empty(t.ended);
  // nothing is answered by itself
  empty(t.requests);
});

test('the first state without the shown request says it ended', () => {
  const t = confirming();
  // a state from before the request does not end it
  t.last().send('state', status());
  t.last().send('confirm', asked('c-1'));
  t.last().send('state', status({ confirm: summary('c-1') }));
  t.last().send('state', status());
  t.last().send('state', status());
  assert.deepEqual(t.ended, ['c-1']);
  assert.equal(t.state().confirm, null);
  // a newer request that takes its place ends the one shown before
  t.last().send('confirm', asked('c-2'));
  t.last().send('state', status({ confirm: summary('c-3') }));
  assert.deepEqual(t.ended, ['c-1', 'c-2']);
});

test('a request the tab no longer has a channel for ends with the next state', () => {
  const t = confirming();
  t.last().send('confirm', asked('c-1'));
  t.last().fire('error');
  t.run(RETRY_MS);
  t.last().send('hello', { id: 'tab-2' });
  empty(t.ended);
  t.last().send('state', status());
  assert.deepEqual(t.ended, ['c-1']);
});

test('accept and reject post the id of the tab it was shown in, and the text only when given', async () => {
  const t = confirming({ reply: () => ({ status: 200, body: { id: 'c-1', state: 'done' } }) });
  t.last().send('confirm', asked('c-1'));
  assert.deepEqual(await t.link.accept(t.shown[0], 'my ruling'), { id: 'c-1', state: 'done' });
  await t.link.accept(t.shown[0]);
  await t.link.reject(t.shown[0]);
  const read = await t.link.read('c-1');
  assert.equal(read.state, 'done');
  const sent = t.requests.map((r) => [r.url, r.method, r.body && (JSON.parse(r.body) as unknown)]);
  assert.deepEqual(sent, [
    ['/api/link/confirm/c-1/accept', 'POST', { tab: 'tab-1', text: 'my ruling' }],
    ['/api/link/confirm/c-1/accept', 'POST', { tab: 'tab-1' }],
    ['/api/link/confirm/c-1/reject', 'POST', { tab: 'tab-1' }],
    ['/api/link/confirm/c-1', undefined, undefined],
  ]);
  // the tab's answers are never marked as an agent's
  assert.ok(t.requests.every((r) => !Object.keys(r.headers).some((h) => h.toLowerCase().includes('agent'))));
});

test('a refused answer rejects with the reason and the status', async () => {
  const t = confirming({ reply: () => ({ status: 409, body: { error: 'this Confirm request has ended: expired' } }) });
  t.last().send('confirm', asked('c-1'));
  await assert.rejects(t.link.accept(t.shown[0]), (e: LinkError) => e.status === 409 && /ended: expired/.test(e.message));
});

test('the Mobile Dashboard shows and answers no Confirm request', async () => {
  const t = tab({ readOnly: true, onConfirm: () => assert.fail('shown') });
  await assert.rejects(t.link.accept(asked('c-1')));
  await assert.rejects(t.link.reject(asked('c-1')));
  await assert.rejects(t.link.read('c-1'));
  empty(t.requests);
  assert.equal(t.channels.length, 0);
});
