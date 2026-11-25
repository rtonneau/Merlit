// The Mobile Dashboard's service worker: a thin adapter over `api.js`.
//
//   install     precaches the app shell (the files named by the build, below), past the HTTP cache
//   fetch       `/api/*` -> api.js over the Snapshot in IndexedDB; the rest cache-first
//   message     `{type: 'snapshot-changed'}` from the page after a Sync -> rebuild the index;
//               `{type: 'claim'}` from an uncontrolled page (hard reload) -> take control of it
//
// The worker may be stopped and woken at any time with nothing in memory, so the Snapshot is
// loaded from IndexedDB at the first `/api` request (api.js `createService`), never at install.
//
// BUILD-TIME INJECTION (ticket 4 fills these two; they are replaced by the Vite `define` of the
// mobile build, and are undefined in a plain Node or dev run):
//   __SHELL_FILES__    array of the URL paths of the app shell, e.g. ['/', '/assets/x.js', ...]
//                      (no '/index.html': see shell.js)
//   __SHELL_VERSION__  a string that changes whenever the shell files change (names the cache)

import { createService, isApiRequest, SNAPSHOT_CHANGED } from './api.js';
import { createSnapshot, createIndexedDbStorage } from './snapshot.js';
import { CLAIM, NAVIGATION_FALLBACK, precacheRequests } from './shell.js';

/* global __SHELL_FILES__, __SHELL_VERSION__ */
const SHELL_FILES = typeof __SHELL_FILES__ === 'undefined' ? [] : __SHELL_FILES__;
const SHELL_VERSION = typeof __SHELL_VERSION__ === 'undefined' ? 'dev' : __SHELL_VERSION__;
const CACHE_PREFIX = 'literarthur-shell-';
const CACHE_NAME = CACHE_PREFIX + SHELL_VERSION;

const service = createService(createSnapshot(createIndexedDbStorage()));

self.addEventListener('install', (event) => {
  event.waitUntil(
    caches
      .open(CACHE_NAME)
      .then((cache) => cache.addAll(precacheRequests(SHELL_FILES)))
      .then(() => self.skipWaiting()),
  );
});

self.addEventListener('activate', (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((names) => Promise.all(names.filter((n) => n.startsWith(CACHE_PREFIX) && n !== CACHE_NAME).map((n) => caches.delete(n))))
      .then(() => self.clients.claim()),
  );
});

/** A shell file from the cache; a page navigation falls back to `/`, the app's index (the app routes itself). */
async function fromShell(request) {
  const cache = await caches.open(CACHE_NAME);
  const hit = await cache.match(request, { ignoreSearch: true });
  if (hit) return hit;
  if (request.mode === 'navigate') {
    const index = await cache.match(NAVIGATION_FALLBACK);
    if (index) return index;
  }
  return fetch(request);
}

self.addEventListener('fetch', (event) => {
  const { request } = event;
  const url = new URL(request.url);
  if (url.origin !== self.location.origin) return;
  if (isApiRequest(request.url)) {
    event.respondWith(
      service.handle(request.method, request.url).then(({ status, headers, body }) => new Response(body, { status, headers })),
    );
    return;
  }
  if (request.method === 'GET') event.respondWith(fromShell(request));
});

self.addEventListener('message', (event) => {
  if (event.data?.type === CLAIM) {
    event.waitUntil(self.clients.claim());
    return;
  }
  if (event.data?.type !== SNAPSHOT_CHANGED) return;
  const done = service.refresh().then(
    (rebuilt) => ({ ok: true, rebuilt }),
    (e) => ({ ok: false, error: String(e?.message ?? e) }),
  );
  // the page may pass a MessageChannel port to wait for the rebuild
  event.waitUntil(done.then((result) => event.ports?.[0]?.postMessage(result)));
});
