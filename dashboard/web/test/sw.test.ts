// Tests of the Mobile Dashboard's service worker (src/mobile/worker/sw.ts) in Node: the worker globals
// (`self`, `caches`, `Request`, the build-time `__SHELL_FILES__`) are stubs set before it is
// imported, then its install, fetch and message handlers are called directly.
//
// Run with `npm test` (node --test; each test file runs in its own process).

import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { test } from 'vitest';

const SHELL = ['/', '/assets/mobile-x.js', '/manifest.webmanifest'];
const ORIGIN = 'https://pi.example.ts.net';

type Handler = (event: unknown) => void;

const handlers: Record<string, Handler> = {};
const added: FakeRequest[] = [];
const store = new Map<string, unknown>(); // url -> response of the stub cache
let claims = 0;

class FakeRequest {
  url: string;
  cache: string;
  mode: string;
  method: string;
  constructor(url: string, init: { cache?: string; mode?: string; method?: string } = {}) {
    this.url = new URL(url, ORIGIN).href;
    this.cache = init.cache ?? 'default';
    this.mode = init.mode ?? 'cors';
    this.method = init.method ?? 'GET';
  }
}

// The worker globals, as stubs (the module reads them when it is imported). They are not the real types.
Object.assign(globalThis, {
  __SHELL_FILES__: SHELL,
  __SHELL_VERSION__: 'v1',
  Request: FakeRequest,
  self: {
    location: { origin: ORIGIN },
    addEventListener: (type: string, fn: Handler) => (handlers[type] = fn),
    skipWaiting: () => Promise.resolve(),
    clients: {
      claim: () => {
        claims++;
        return Promise.resolve();
      },
    },
  },
  caches: {
    open: () =>
      Promise.resolve({
        addAll: (reqs: FakeRequest[]) => Promise.resolve(added.push(...reqs)),
        match: (req: string | FakeRequest) => Promise.resolve(store.get(typeof req === 'string' ? new URL(req, ORIGIN).href : req.url)),
      }),
    keys: () => Promise.resolve([]),
    delete: () => Promise.resolve(true),
  },
});

await import('../src/mobile/worker/sw.js');

/** Call a handler with an event stub; resolves with what it passed to waitUntil / respondWith. */
function dispatch(type: string, fields: Record<string, unknown> = {}): Promise<unknown> {
  let pending: unknown = null;
  const event = {
    ...fields,
    waitUntil: (p: unknown) => (pending = p),
    respondWith: (p: unknown) => (pending = p),
  };
  handlers[type](event);
  return Promise.resolve(pending);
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

/** Post `{type: 'wasm-check'}` with a port; resolves with what the worker answered on it. */
async function wasmCheckReply(): Promise<unknown> {
  let reply: unknown = null;
  await dispatch('message', { data: { type: 'wasm-check' }, ports: [{ postMessage: (m: unknown) => (reply = m) }] });
  return reply;
}

test('a wasm check with no core.wasm in the shell cache answers ok: false, and never goes to the network', async () => {
  const reply = (await wasmCheckReply()) as { ok: boolean; url: string; error: string };
  assert.equal(reply.ok, false);
  assert.equal(reply.url, '/core.wasm');
  assert.match(reply.error, /not in the shell cache/);
});

test('a wasm check loads /core.wasm from the shell cache by its URL and calls the core', async () => {
  const wasm = join(dirname(fileURLToPath(import.meta.url)), '..', 'src', 'generated', 'wasm', 'literarthur_wasm_bg.wasm');
  assert.ok(existsSync(wasm), `${wasm} is missing: run \`npm run build:wasm\` first`);
  const bytes = readFileSync(wasm);
  store.set(`${ORIGIN}/core.wasm`, new Response(bytes));
  assert.deepEqual(await wasmCheckReply(), { ok: true, url: '/core.wasm', bytes: bytes.length, papers: 0 });
  // loaded once per worker: a second check does not read the module again
  assert.deepEqual(await wasmCheckReply(), { ok: true, url: '/core.wasm', bytes: 0, papers: 0 });
});
