// Tests of the tab's side of the Dashboard link (src/link.js), with a stubbed EventSource,
// window, document, timers and fetch.
//
// Run with `npm test` (node --test).

import assert from 'node:assert/strict';
import { test } from 'node:test';

import { POLL_MS, RETRY_MS, startLink } from '../src/link.js';

function target(extra = {}) {
  const listeners = new Map();
  return {
    addEventListener: (type, fn) => listeners.set(type, [...(listeners.get(type) ?? []), fn]),
    removeEventListener: (type, fn) => listeners.set(type, (listeners.get(type) ?? []).filter((f) => f !== fn)),
    fire: (type, event) => (listeners.get(type) ?? []).forEach((fn) => fn(event)),
    ...extra,
  };
}

/** A tab: its fake browser, the channels it opened, the requests it sent and its states. */
function tab({ focused = false, readOnly = false, reply = () => ({ status: 204, body: null }) } = {}) {
  const t = { channels: [], requests: [], states: [], pending: [], clock: 1000, hasFocus: focused };
  class FakeEventSource {
    constructor(url) {
      Object.assign(this, target(), { url, closed: false });
      t.channels.push(this);
    }
    close() {
      this.closed = true;
    }
    send(type, data) {
      this.fire(type, { data: JSON.stringify(data) });
    }
  }
  t.window = target();
  t.document = target({ hasFocus: () => t.hasFocus, visibilityState: 'visible' });
  const timers = {
    setTimeout: (fn, ms) => {
      const timer = { fn, ms };
      t.pending.push(timer);
      return timer;
    },
    clearTimeout: (timer) => {
      t.pending = t.pending.filter((p) => p !== timer);
    },
  };
  /** Run the one pending timer of this delay. */
  t.run = (ms) => {
    const timer = t.pending.find((p) => p.ms === ms);
    assert.ok(timer, `no timer of ${ms} ms`);
    t.pending = t.pending.filter((p) => p !== timer);
    timer.fn();
  };
  t.link = startLink({
    readOnly,
    EventSource: FakeEventSource,
    fetch: async (url, options = {}) => {
      t.requests.push({ url, method: options.method, headers: options.headers ?? {}, body: options.body });
      const { status, body } = reply(url);
      return { ok: status < 300, status, json: async () => body };
    },
    window: t.window,
    document: t.document,
    timers,
    now: () => t.clock,
    onChange: (s) => t.states.push(s),
  });
  t.last = () => t.channels.at(-1);
  t.state = () => t.states.at(-1);
  t.focus = () => {
    t.hasFocus = true;
    t.window.fire('focus');
  };
  return t;
}

const settle = () => new Promise((resolve) => setImmediate(resolve));
const status = (patch = {}) => ({ paused: false, agentConnected: false, agentRecentMs: 0, tabs: [], freeChannels: 3, target: null, activity: [], ...patch });
/** A tab whose requests get `server.status`, or fail while `server.down`. */
function releasedTab(server) {
  const t = tab({
    reply: (url) => {
      if (server.down) throw new TypeError('fetch failed');
      return { status: 200, body: url.endsWith('/pause') ? status({ paused: true, freeChannels: 0 }) : server.status };
    },
  });
  t.last().send('hello', { id: 'tab-1' });
  t.last().send('release', {});
  /** Let the pending status request happen. */
  t.poll = async () => {
    t.run(POLL_MS);
    await settle();
  };
  return t;
}

test('a read-only (Mobile) page opens no channel and sends nothing', async () => {
  const t = tab({ readOnly: true, focused: true });
  assert.equal(t.channels.length, 0);
  t.focus();
  await t.link.pause();
  await t.link.resume();
  t.link.stop();
  assert.equal(t.channels.length, 0);
  assert.deepEqual(t.requests, []);
  assert.deepEqual(t.states, []);
});

test('the tab opens a channel, takes its id and reports focus with it', async () => {
  const t = tab();
  assert.equal(t.last().url, '/api/link/events?focusedAt=0');
  t.last().send('hello', { id: 'tab-1' });
  assert.equal(t.state().online, true);
  assert.deepEqual(t.requests, []);
  t.clock = 2000;
  t.focus();
  await settle();
  assert.equal(t.requests.length, 1);
  assert.equal(t.requests[0].url, '/api/link/tabs/tab-1/focus');
  assert.equal(t.requests[0].method, 'POST');
  assert.deepEqual(JSON.parse(t.requests[0].body), { at: 2000 });
  // the tab's requests are not marked as an agent's
  assert.ok(!Object.keys(t.requests[0].headers).some((h) => h.toLowerCase().includes('agent')));
});

test('a tab that has focus sends it with the channel; focus before hello is reported after it', async () => {
  const focused = tab({ focused: true });
  assert.equal(focused.last().url, '/api/link/events?focusedAt=1000');
  focused.last().send('hello', { id: 'tab-1' });
  await settle();
  assert.deepEqual(focused.requests, []);

  const late = tab();
  late.clock = 3000;
  late.focus();
  late.last().send('hello', { id: 'tab-2' });
  await settle();
  assert.deepEqual(JSON.parse(late.requests[0].body), { at: 3000 });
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
  assert.equal(t.requests.at(-1).url, '/api/link/tabs/tab-new/focus');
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
  const activity = [{ time: '2026-01-01T10:00:00+01:00', action: 'GET /api/link/status', outcome: 'refused', detail: 'paused' }];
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
  assert.deepEqual(t.pending, [], 'it stops asking');
  t.last().send('hello', { id: 'tab-2' });
  assert.equal(t.state().online, true);
  assert.equal(t.state().released, false);
});

test('a released tab keeps asking while the server is down and comes back after the restart', async () => {
  const server = { status: status({ freeChannels: 0, agentConnected: true, agentRecentMs: 200000 }) };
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
  let answer;
  const t = tab({ reply: () => ({ status: 200, body: new Promise((resolve) => (answer = resolve)) }) });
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
  assert.deepEqual(t.pending, []);
});

test('an answer asked before a pause does not undo it on a released tab', async () => {
  let answer;
  const t = tab({
    reply: (url) => ({
      status: 200,
      body: url.endsWith('/pause') ? status({ paused: true }) : new Promise((resolve) => (answer = resolve)),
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

test('stop ends the questions of a released tab', async () => {
  const t = releasedTab({ status: status({ freeChannels: 4 }) });
  t.link.stop();
  assert.deepEqual(t.pending, []);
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
  const activity = [{ time: '2026-01-01T10:00:00+01:00', action: 'GET /api/link/status', outcome: 'refused', detail: 'paused' }];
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
  let answer;
  const t = tab({ reply: () => ({ status: 200, body: new Promise((resolve) => (answer = resolve)) }) });
  t.last().send('hello', { id: 'tab-1' });
  const pausing = t.link.pause();
  await settle();
  const activity = [{ time: '2026-01-01T10:00:00+01:00', action: 'GET /api/link/status', outcome: 'refused', detail: 'paused' }];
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
  assert.deepEqual(t.pending, []);
  t.focus();
  await settle();
  assert.equal(t.channels.length, 1);
  assert.equal(t.channels[0].closed, true);
  assert.deepEqual(t.requests, []);
});
