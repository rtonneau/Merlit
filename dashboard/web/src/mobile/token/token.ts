// The GitHub token (a fine-grained, read-only personal access token) and Sign out.
//
// The token lives in the same storage as the Snapshot (IndexedDB on the phone). Only the
// sync reads it; the UI saves it at sign-in and calls `signOut`.

import { defaultLocks, syncState, withSnapshotLock } from '../snapshot/index.js';
import type { SnapshotLocks, SnapshotStorage } from '../snapshot/index.js';

/** The options of `signOut`: `locks` is a Web Locks `LockManager`; null is none, undefined is `navigator.locks`. */
export interface SignOutOptions {
  locks?: SnapshotLocks | null;
}

/** True for a token that can go in an HTTP header: printable ASCII, no space (a GitHub token has none). */
export function isValidToken(token: unknown): boolean {
  return typeof token === 'string' && /^[\x21-\x7e]+$/.test(token);
}

/** The stored token, or null when signed out. */
export async function getToken(storage: SnapshotStorage): Promise<string | null> {
  return (await storage.getToken()) ?? null;
}

/**
 * Store the token pasted at sign-in (trimmed). An empty token, or one with anything but
 * printable ASCII (a space inside, a line break, an accent, a pasted quote mark of a word
 * processor), is refused.
 */
export async function setToken(storage: SnapshotStorage, token: unknown): Promise<void> {
  // String(): the same coercion as the JS version (callers pass a string; others are coerced, not rejected).
  // eslint-disable-next-line @typescript-eslint/no-base-to-string -- keep the JS coercion exactly
  const trimmed = String(token ?? '').trim();
  if (trimmed === '') throw new Error('The token is empty.');
  if (!isValidToken(trimmed)) {
    throw new Error('The token has characters a GitHub token never has (a space, a line break or a non-ASCII character). Copy it again from GitHub.');
  }
  await storage.putToken(trimmed);
}

/**
 * Sign out: wipe the token, the manifest and every blob. A running sync is cancelled and
 * awaited first, and a sync started meanwhile is refused, so the Snapshot cannot come back.
 * The wipe holds the cross-tab Web Lock (`options.locks`, default `navigator.locks`; null for
 * none), so it waits for a sync running in another tab and that tab's next sync waits for it.
 */
export async function signOut(storage: SnapshotStorage, options: SignOutOptions = {}): Promise<void> {
  const locks = options.locks === undefined ? defaultLocks() : options.locks;
  const state = syncState(storage);
  state.signingOut++;
  try {
    state.controller?.abort();
    await state.running; // never rejects: `sync` resolves with the failure
    await withSnapshotLock(locks, () => storage.clear());
  } finally {
    state.signingOut--;
  }
}
