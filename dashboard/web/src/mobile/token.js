// The GitHub token (a fine-grained, read-only personal access token) and Sign out.
//
// The token lives in the same storage as the Snapshot (IndexedDB on the phone). Only the
// sync reads it; the UI saves it at sign-in and calls `signOut`.

import { defaultLocks, syncState, withSnapshotLock } from './snapshot.js';

/** True for a token that can go in an HTTP header: printable ASCII, no space (a GitHub token has none). */
export function isValidToken(token) {
  return typeof token === 'string' && /^[\x21-\x7e]+$/.test(token);
}

/** The stored token, or null when signed out. */
export async function getToken(storage) {
  return (await storage.getToken()) ?? null;
}

/**
 * Store the token pasted at sign-in (trimmed). An empty token, or one with anything but
 * printable ASCII (a space inside, a line break, an accent, a pasted quote mark of a word
 * processor), is refused.
 */
export async function setToken(storage, token) {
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
export async function signOut(storage, options = {}) {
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
