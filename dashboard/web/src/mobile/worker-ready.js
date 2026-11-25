// The page side of the service worker start-up: register it and wait until it controls the
// page, within time limits. The page shows nothing before that, since every `/api` request is
// answered by the worker. The container (`navigator.serviceWorker`) and the timers are
// parameters, so Node tests drive it with stubs.
//
// Two ways the wait could hang without the limits:
//   - the install fails (a shell file did not download, or the folder was swapped mid-install):
//     `ready` then never resolves;
//   - after a hard reload the page is uncontrolled, and an already active worker does not claim
//     it on its own: the page asks it to (`{type: 'claim'}`, answered by `clients.claim()`).

import { CLAIM } from './shell.js';

export const INSTALL_TIMEOUT = 'install-timeout';
export const NOT_CONTROLLED = 'not-controlled';

const MESSAGES = {
  [INSTALL_TIMEOUT]:
    'The offline worker did not finish installing: a file of the app may have failed to download. Check the connection, then retry.',
  [NOT_CONTROLLED]: 'The offline worker does not control this page yet. Reload it.',
};

function failure(code) {
  const e = new Error(MESSAGES[code]);
  e.code = code;
  return e;
}

/** `promise`, or a rejection with `code` after `ms`. */
function within(promise, ms, code, timers) {
  let timer;
  const limit = new Promise((_, reject) => {
    timer = timers.setTimeout(() => reject(failure(code)), ms);
  });
  return Promise.race([promise, limit]).finally(() => timers.clearTimeout(timer));
}

/**
 * Register `/sw.js` and resolve once it controls the page. Rejects with an Error whose `code` is
 * INSTALL_TIMEOUT or NOT_CONTROLLED (or the error of `register`).
 */
// readyMs: the first install downloads the whole shell (about 0.8 MB in 28 files) over the phone's link to the Pi,
// often relayed by Tailscale; 20 s proved too short there.
export async function workerReady(container, options = {}) {
  const { readyMs = 90000, claimMs = 5000, timers = globalThis } = options;
  if (!container) {
    throw new Error('This browser has no service worker, so the Mobile Dashboard cannot run here (it needs HTTPS).');
  }
  await container.register('/sw.js');
  const registration = await within(container.ready, readyMs, INSTALL_TIMEOUT, timers);
  if (container.controller) return;
  const changed = new Promise((resolve) => container.addEventListener('controllerchange', () => resolve(), { once: true }));
  if (container.controller) return;
  registration?.active?.postMessage({ type: CLAIM });
  await within(changed, claimMs, NOT_CONTROLLED, timers);
}
