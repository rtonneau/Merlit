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

/** The two ways the start-up fails; the `code` of the Error `workerReady` rejects with. */
export type WorkerFailureCode = typeof INSTALL_TIMEOUT | typeof NOT_CONTROLLED;

/** The Error `workerReady` rejects with when a time limit passes. */
export type WorkerFailure = Error & { code: WorkerFailureCode };

/** What a service worker registration gives the page: the active worker, which it can message. */
export interface WorkerRegistrationLike {
  active?: { postMessage: (message: unknown) => void } | null;
}

/** The part of `navigator.serviceWorker` that `workerReady` uses, so Node tests drive it with stubs. */
export interface WorkerContainer {
  register: (url: string) => Promise<unknown>;
  ready: Promise<WorkerRegistrationLike | null | undefined>;
  controller: unknown;
  addEventListener: (type: 'controllerchange', listener: () => void, options: { once: true }) => void;
}

/** The timers `workerReady` uses (default: the globals). */
export interface Timers {
  setTimeout(handler: () => void, ms: number): unknown;
  clearTimeout(id: unknown): void;
}

export interface WorkerReadyOptions {
  readyMs?: number;
  claimMs?: number;
  timers?: Timers;
}

const MESSAGES: Record<WorkerFailureCode, string> = {
  [INSTALL_TIMEOUT]:
    'The offline worker did not finish installing: a file of the app may have failed to download. Check the connection, then retry.',
  [NOT_CONTROLLED]: 'The offline worker does not control this page yet. Reload it.',
};

function failure(code: WorkerFailureCode): WorkerFailure {
  return Object.assign(new Error(MESSAGES[code]), { code });
}

/** `promise`, or a rejection with `code` after `ms`. */
function within<T>(promise: Promise<T>, ms: number, code: WorkerFailureCode, timers: Timers): Promise<T> {
  let timer: unknown;
  const limit = new Promise<never>((_, reject) => {
    timer = timers.setTimeout(() => {
      reject(failure(code));
    }, ms);
  });
  return Promise.race([promise, limit]).finally(() => {
    timers.clearTimeout(timer);
  });
}

/**
 * Register `/sw.js` and resolve once it controls the page. Rejects with an Error whose `code` is
 * INSTALL_TIMEOUT or NOT_CONTROLLED (or the error of `register`).
 */
// readyMs: the first install downloads the whole shell (about 1.5 MB in 29 files, 0.65 MB of it the wasm core) over the phone's link to the Pi,
// often relayed by Tailscale; 20 s proved too short there.
export async function workerReady(container: WorkerContainer | null | undefined, options: WorkerReadyOptions = {}): Promise<void> {
  const { readyMs = 90000, claimMs = 5000, timers = globalThis } = options;
  if (!container) {
    throw new Error('This browser has no service worker, so the Mobile Dashboard cannot run here (it needs HTTPS).');
  }
  await container.register('/sw.js');
  const registration = await within(container.ready, readyMs, INSTALL_TIMEOUT, timers);
  // `controller` is read through a function: it changes while the page waits (TypeScript would narrow a repeated property read).
  const controlled = (): boolean => Boolean(container.controller);
  if (controlled()) return;
  const changed = new Promise<void>((resolve) => {
    container.addEventListener(
      'controllerchange',
      () => {
        resolve();
      },
      { once: true },
    );
  });
  if (controlled()) return;
  registration?.active?.postMessage({ type: CLAIM });
  await within(changed, claimMs, NOT_CONTROLLED, timers);
}
