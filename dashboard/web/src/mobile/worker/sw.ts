// The Mobile Dashboard's service worker: a thin adapter over `api.ts`.
//
//   install     precaches the app shell (the files named by the build, below), past the HTTP cache
//   fetch       `/api/*` -> api.ts over the Snapshot in IndexedDB; the rest cache-first
//   message     `{type: 'snapshot-changed'}` from the page after a Sync -> rebuild the state (and the wasm core, with its search index);
//               `{type: 'claim'}` from an uncontrolled page (hard reload) -> take control of it;
//               `{type: 'wasm-check'}` -> load the wasm read core from `/core.wasm` (shell cache
//               first) and call it once, answering on the passed port (wasm.ts `wasmCheck`).
//               Besides, every read route of the core (papers, paper, page, text, search, tags, authors,
//               issues) is answered by the wasm core, built at its first request after a (re)load of the Snapshot (api.ts).
//
// The worker may be stopped and woken at any time with nothing in memory, so the Snapshot is
// loaded from IndexedDB at the first `/api` request (api.ts `createService`), never at install.
//
// BUILD-TIME INJECTION (replaced by the Vite `define` of the service worker build in
// vite.mobile.config.ts, and undefined in a plain Node or dev run; declared in src/globals.d.ts):
//   __SHELL_FILES__    array of the URL paths of the app shell, e.g. ['/', '/assets/x.js', ...]
//                      (no '/index.html': see shell.ts)
//   __SHELL_VERSION__  a string that changes whenever the shell files change (names the cache)

import { createService, isApiRequest, SNAPSHOT_CHANGED } from '../api/index.js';
import { createSnapshot, createIndexedDbStorage } from '../snapshot/index.js';
import { errorMessageSafe } from '../../shared/errors.js';
import { CLAIM, NAVIGATION_FALLBACK, precacheRequests, WASM_CHECK } from './shell.js';
import { CORE_WASM_URL, loadWasmCore, wasmCheck } from './wasm.js';

// `self` is typed Window & typeof globalThis (the DOM lib comes first); in the worker it is the worker scope.
const sw = self as unknown as ServiceWorkerGlobalScope;

const SHELL_FILES = typeof __SHELL_FILES__ === 'undefined' ? [] : __SHELL_FILES__;
const SHELL_VERSION = typeof __SHELL_VERSION__ === 'undefined' ? 'dev' : __SHELL_VERSION__;
const CACHE_PREFIX = 'literarthur-shell-';
const CACHE_NAME = CACHE_PREFIX + SHELL_VERSION;

sw.addEventListener('install', (event) => {
  event.waitUntil(
    caches
      .open(CACHE_NAME)
      .then((cache) => cache.addAll(precacheRequests(SHELL_FILES)))
      .then(() => sw.skipWaiting()),
  );
});

sw.addEventListener('activate', (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((names) => Promise.all(names.filter((n) => n.startsWith(CACHE_PREFIX) && n !== CACHE_NAME).map((n) => caches.delete(n))))
      .then(() => sw.clients.claim()),
  );
});

/** A shell file from the cache; a page navigation falls back to `/`, the app's index (the app routes itself). */
async function fromShell(request: Request): Promise<Response> {
  const cache = await caches.open(CACHE_NAME);
  const hit = await cache.match(request, { ignoreSearch: true });
  if (hit) return hit;
  if (request.mode === 'navigate') {
    const index = await cache.match(NAVIGATION_FALLBACK);
    if (index) return index;
  }
  return fetch(request);
}

/**
 * The bytes of a shell file by its URL, from this worker's shell cache only. A worker's own
 * `fetch` does not pass through its fetch handler, so the cache is asked here. There is no network
 * fallback: the wasm module must be the one built with this worker's JS glue, and a file fetched
 * after a deploy could be a newer one. A miss (the cache evicted) is an error, and the routes that
 * need the wasm answer 503 until the worker is replaced by the next deploy's.
 */
async function shellBytes(url: string): Promise<ArrayBuffer> {
  const cache = await caches.open(CACHE_NAME);
  const response = await cache.match(url);
  if (!response) throw new Error(`${url} is not in the shell cache ${CACHE_NAME}; reload the app to update it`);
  if (!response.ok) throw new Error(`${url}: HTTP ${String(response.status)}`);
  return response.arrayBuffer();
}

const service = createService(createSnapshot(createIndexedDbStorage()), (files) =>
  loadWasmCore(() => shellBytes(CORE_WASM_URL), files),
);

sw.addEventListener('fetch', (event) => {
  const { request } = event;
  const url = new URL(request.url);
  if (url.origin !== sw.location.origin) return;
  if (isApiRequest(request.url)) {
    event.respondWith(
      service.handle(request.method, request.url).then(({ status, headers, body }) => new Response(body, { status, headers })),
    );
    return;
  }
  if (request.method === 'GET') event.respondWith(fromShell(request));
});

sw.addEventListener('message', (event) => {
  // `data` is whatever the page posted (any); a message with none is ignored, as is an unknown one.
  const message = event.data as { type?: unknown } | null | undefined;
  if (message?.type === CLAIM) {
    event.waitUntil(sw.clients.claim());
    return;
  }
  if (message?.type === WASM_CHECK) {
    event.waitUntil(
      wasmCheck(shellBytes).then((result) => {
        (event.ports as readonly (MessagePort | undefined)[] | undefined)?.[0]?.postMessage(result);
      }),
    );
    return;
  }
  if (message?.type !== SNAPSHOT_CHANGED) return;
  const done = service.refresh().then(
    (rebuilt) => ({ ok: true, rebuilt }),
    (e: unknown) => ({ ok: false, error: errorMessageSafe(e) }),
  );
  // the page may pass a MessageChannel port to wait for the rebuild
  event.waitUntil(
    done.then((result) => {
      (event.ports as readonly (MessagePort | undefined)[] | undefined)?.[0]?.postMessage(result);
    }),
  );
});
