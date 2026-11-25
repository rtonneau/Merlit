// The app shell of the Mobile Dashboard: what the service worker precaches, and how.
// Shared by the mobile build (vite.mobile.config.js, which lists the files), the worker (sw.js)
// and the page (worker-ready.js). Plain functions with no browser globals, so Node tests them.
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
 * The shell's URL paths from the built files (paths relative to the output dir, `/` separators):
 * `/` first, then every file but the worker and `index.html` (served as `/`), sorted.
 */
export function shellUrls(files) {
  const rest = files.filter((p) => p !== WORKER_FILE && p !== 'index.html').sort();
  return [NAVIGATION_FALLBACK, ...rest.map((p) => `/${p}`)];
}

/** The precache requests: each one fetched from the network, past the browser HTTP cache. */
export function precacheRequests(urls, RequestType = globalThis.Request) {
  return urls.map((u) => new RequestType(u, { cache: 'reload' }));
}
