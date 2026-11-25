// Tests of the Mobile Dashboard's app shell helpers (src/mobile/shell.js) and of the page side of
// the worker start-up (src/mobile/worker-ready.js), with a stubbed service worker container.
//
// Run with `npm test` (node --test).

import assert from 'node:assert/strict';
import { test } from 'node:test';

import { CLAIM, NAVIGATION_FALLBACK, precacheRequests, shellUrls } from '../src/mobile/shell.js';
import { INSTALL_TIMEOUT, NOT_CONTROLLED, workerReady } from '../src/mobile/worker-ready.js';

test('the shell lists / first, never /index.html nor the worker', () => {
  const urls = shellUrls(['sw.js', 'manifest.webmanifest', 'index.html', 'assets/mobile-x.js', 'icons/icon-192.png']);
  assert.deepEqual(urls, ['/', '/assets/mobile-x.js', '/icons/icon-192.png', '/manifest.webmanifest']);
  assert.equal(NAVIGATION_FALLBACK, '/');
  assert.ok(!urls.includes('/index.html'), 'a 301 from the file server must not be cached for navigations');
});

test('the shell keeps only the woff2 fonts', () => {
  const urls = shellUrls(['assets/K-a.woff2', 'assets/K-b.woff', 'assets/K-c.ttf', 'index.html']);
  assert.deepEqual(urls, ['/', '/assets/K-a.woff2']);
});

test('the precache requests bypass the browser HTTP cache', () => {
  class FakeRequest {
    constructor(url, init) {
      this.url = url;
      this.cache = init?.cache;
    }
  }
  const reqs = precacheRequests(['/', '/assets/a.js'], FakeRequest);
  assert.deepEqual(
    reqs.map((r) => [r.url, r.cache]),
    [
      ['/', 'reload'],
      ['/assets/a.js', 'reload'],
    ],
  );
});

/** A service worker container stub: `ready` and the controller are set by each test. */
function container({ ready, controller = null, active = null } = {}) {
  const listeners = new Map();
  const c = {
    controller,
    registered: [],
    register: async (url) => c.registered.push(url),
    ready: ready ?? Promise.resolve({ active }),
    addEventListener: (type, fn) => listeners.set(type, fn),
    fire: (type) => listeners.get(type)?.(),
  };
  return c;
}

test('a page the worker already controls is ready at once', async () => {
  const posted = [];
  const c = container({ controller: {}, active: { postMessage: (m) => posted.push(m) } });
  await workerReady(c, { readyMs: 50, claimMs: 50 });
  assert.deepEqual(c.registered, ['/sw.js']);
  assert.deepEqual(posted, []);
});

test('an install that never finishes fails with a clear message instead of hanging', async () => {
  const c = container({ ready: new Promise(() => {}) });
  await assert.rejects(workerReady(c, { readyMs: 20, claimMs: 20 }), (e) => {
    assert.equal(e.code, INSTALL_TIMEOUT);
    assert.match(e.message, /did not finish installing/);
    return true;
  });
});

test('an uncontrolled page (hard reload) asks the active worker to claim it', async () => {
  const posted = [];
  let c;
  const active = {
    postMessage: (m) => {
      posted.push(m);
      c.controller = active; // clients.claim() in the worker
      queueMicrotask(() => c.fire('controllerchange'));
    },
  };
  c = container({ active });
  await workerReady(c, { readyMs: 50, claimMs: 50 });
  assert.deepEqual(posted, [{ type: CLAIM }]);
});

test('a worker that does not claim the page fails with NOT_CONTROLLED', async () => {
  const c = container({ active: { postMessage: () => {} } });
  await assert.rejects(workerReady(c, { readyMs: 50, claimMs: 20 }), (e) => e.code === NOT_CONTROLLED);
});

test('no service worker support is an error', async () => {
  await assert.rejects(workerReady(undefined), /no service worker/);
});
