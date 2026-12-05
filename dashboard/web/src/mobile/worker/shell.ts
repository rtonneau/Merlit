// The app shell of the Mobile Dashboard: what the service worker precaches, and how.
// Shared by the mobile build (vite.mobile.config.ts, which lists the files), the worker (sw.ts)
// and the page (worker-ready.ts). Plain functions with no browser globals, so Node tests them.
//
// The host is a static file server (e.g. `tailscale serve`, Go's http.FileServer) that:
//   - answers `/index.html` with a 301 to `./`: a redirected response, which Chrome refuses to
//     use for a navigation. So `/index.html` is not in the shell, and `/` is the navigation
//     fallback (it serves the same index.html);
//   - sends Last-Modified but no Cache-Control, so the browser HTTP cache may treat an old file
//     as fresh. So the precache bypasses it (`cache: 'reload'`): a new worker never stores an
//     old index.html next to the new hashed assets.

/** The URL every page navigation falls back to (the app routes itself). */
export const NAVIGATION_FALLBACK = '/';

/** The page asks an active worker to take control of it (after a hard reload it is uncontrolled). */
export const CLAIM = 'claim';

/** The service worker's own file: never part of the shell it caches. */
export const WORKER_FILE = 'sw.js';

/**
 * The read core compiled to WebAssembly (crates/wasm), copied by the mobile build to the root of
 * the app under this fixed name. It is a shell file like any other (precached, and the cache name
 * changes with its bytes); the worker loads it by this explicit URL (wasm.ts).
 */
export const CORE_WASM_FILE = 'core.wasm';

/** The page asks the worker to load the wasm core and answer one call (wasm.ts `wasmCheck`). */
export const WASM_CHECK = 'wasm-check';

/**
 * Font formats left out of the precache. KaTeX ships every font as woff2, woff and ttf; the
 * browsers the app targets all take woff2 (listed first in KaTeX's CSS), so the other two would
 * only triple the download a phone must finish before the app opens. Asked for anyway, they come
 * from the network (sw.ts `fromShell`).
 */
const SKIPPED_FONTS = /\.(woff|ttf)$/;

/**
 * The shell's URL paths from the built files (paths relative to the output dir, `/` separators):
 * `/` first, then every file but the worker, `index.html` (served as `/`) and the non-woff2
 * fonts, sorted.
 */
export function shellUrls(files: string[]): string[] {
  const rest = files.filter((p) => p !== WORKER_FILE && p !== 'index.html' && !SKIPPED_FONTS.test(p)).sort();
  return [NAVIGATION_FALLBACK, ...rest.map((p) => `/${p}`)];
}

/** The precache requests: each one fetched from the network, past the browser HTTP cache. */
export function precacheRequests(
  urls: string[],
  RequestType: new (url: string, init: RequestInit) => Request = globalThis.Request,
): Request[] {
  return urls.map((u) => new RequestType(u, { cache: 'reload' }));
}
