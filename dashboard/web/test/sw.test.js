// Tests of the Mobile Dashboard's service worker (src/mobile/sw.js) in Node: the worker globals
// (`self`, `caches`, `Request`, the build-time `__SHELL_FILES__`) are stubs set before it is
// imported, then its install, fetch and message handlers are called directly.
//
// Run with `npm test` (node --test; each test file runs in its own process).

import assert from 'node:assert/strict';
import { test } from 'node:test';

const SHELL = ['/', '/assets/mobile-x.js', '/manifest.webmanifest'];
const ORIGIN = 'https://pi.example.ts.net';

const handlers = {};
const added = [];
const store = new Map(); // url -> response of the stub cache
let claims = 0;

class FakeRequest {
  constructor(url, init = {}) {
    this.url = new URL(url, ORIGIN).href;
    this.cache = init.cache ?? 'default';
    this.mode = init.mode ?? 'cors';
    this.method = init.method ?? 'GET';
  }
}

globalThis.__SHELL_FILES__ = SHELL;
globalThis.__SHELL_VERSION__ = 'v1';
globalThis.Request = FakeRequest;
globalThis.self = {
  location: { origin: ORIGIN },
  addEventListener: (type, fn) => (handlers[type] = fn),
  skipWaiting: async () => {},
  clients: { claim: async () => void claims++ },
};
globalThis.caches = {
  open: async () => ({
    addAll: async (reqs) => added.push(...reqs),
    match: async (req) => store.get(typeof req === 'string' ? new URL(req, ORIGIN).href : req.url) ?? undefined,
  }),
  keys: async () => [],
  delete: async () => true,
};

await import('../src/mobile/sw.js');

/** Call a handler with an event stub; resolves with what it passed to waitUntil / respondWith. */
async function dispatch(type, fields = {}) {
  let pending = null;
  const event = { ...fields, waitUntil: (p) => (pending = p), respondWith: (p) => (pending = p) };
  handlers[type](event);
  return pending === null ? null : await pending;
}

test('install precaches every shell file past the HTTP cache', async () => {
  await dispatch('install');
  assert.deepEqual(
    added.map((r) => [new URL(r.url).pathname, r.cache]),
    SHELL.map((u) => [u, 'reload']),
  );
});

test('a navigation to a deep link is answered by the cached /', async () => {
  const index = { body: 'index' };
  store.set(`${ORIGIN}/`, index);
  const res = await dispatch('fetch', { request: new FakeRequest('/papers/2024_X', { mode: 'navigate' }) });
  assert.equal(res, index);
});

test('a claim message makes the worker take control of its pages', async () => {
  const before = claims;
  await dispatch('message', { data: { type: 'claim' } });
  assert.equal(claims, before + 1);
});
