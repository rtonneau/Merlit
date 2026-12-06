// Sync: bring the Snapshot to the head of `main` of rtonneau/LiterArthur.
//
//   1. GET the head commit of `main` and its recursive tree.
//   2. Keep only the Snapshot paths; compare their blob SHAs with the stored manifest.
//   3. GET the blobs whose SHA is not stored yet (at most `concurrency` at a time).
//   4. Write the new manifest in one put: the switch. Only then delete the blobs no file uses.
//
// A failure before step 4 leaves the manifest and its blobs untouched, so the previous
// Snapshot stays readable. `sync` never throws: it resolves with `{ok: true, ...}` or
// `{ok: false, kind, message}`, `kind` being `auth`, `rate_limit`, `network` or `unexpected`.
//
// One sync runs at a time per storage: a call made while one runs joins it. `signOut` cancels
// the running sync and waits for it, so a sign-out cannot be undone by a sync still writing.
// Across tabs (the installed app and a browser tab share the storage, not this state) a sync
// and a sign-out each hold the Web Lock `SNAPSHOT_LOCK` while they run, so they queue.

import { errorMessageSafe } from '../../shared/errors.js';
import { defaultLocks, isSnapshotPath, syncState, withSnapshotLock } from '../snapshot/index.js';
import type { SnapshotLocks, SnapshotStorage } from '../snapshot/index.js';
import { getToken, isValidToken } from '../token/index.js';

export const OWNER = 'rtonneau';
export const REPO = 'LiterArthur';
export const BRANCH = 'main';
export const API = 'https://api.github.com';

/** The class of a failure, as `sync` reports it. */
export type SyncErrorKind = 'auth' | 'rate_limit' | 'network' | 'unexpected';

/** What a finished sync reports. */
export interface SyncSuccess {
  ok: true;
  commit: string;
  date: string | null;
  added: number;
  changed: number;
  removed: number;
  bytes: number;
  upToDate: boolean;
}

/** What a failed sync reports: its class and the sentence to show the user. */
export interface SyncFailure {
  ok: false;
  kind: SyncErrorKind;
  message: string;
}

export type SyncResult = SyncSuccess | SyncFailure;

/** The blobs downloaded so far, out of the ones to download. */
export interface SyncProgress {
  done: number;
  total: number;
}

/** The `fetch` of the GitHub API calls (default: the global one). */
export type FetchFn = (url: string, init: RequestInit) => Promise<Response>;

/**
 * Options of `sync`: `token` (default: the stored one), `fetch`, `concurrency`, `onProgress`,
 * `locks` (a Web Locks `LockManager`; null runs without the cross-tab lock, undefined uses
 * `navigator.locks`).
 */
export interface SyncOptions {
  token?: string | null;
  fetch?: FetchFn;
  concurrency?: number;
  onProgress?: (progress: SyncProgress) => void;
  locks?: SnapshotLocks | null;
}

// The parts of the GitHub answers that are read. Every field may be missing or of another type:
// the code checks what it uses, as the JavaScript did.
interface CommitAnswer {
  sha?: unknown;
  commit?: {
    tree?: { sha?: unknown } | null;
    committer?: { date?: string | null } | null;
    author?: { date?: string | null } | null;
  } | null;
}
interface TreeAnswer {
  truncated?: unknown;
  tree?: { type?: string; path: string; sha: string }[];
}
interface BlobAnswer {
  encoding?: unknown;
  content?: unknown;
}

const CONCURRENCY = 6;
const NETWORK_MESSAGE = 'Cannot reach GitHub: check the connection and try again.';
const CANCELLED = 'Sync cancelled by sign out. The previous Snapshot was kept.';

/** A failure with its class and the sentence to show the user. */
export class SyncError extends Error {
  readonly kind: SyncErrorKind;

  constructor(kind: SyncErrorKind, message: string) {
    super(message);
    this.kind = kind;
  }
}

/** Decode GitHub's base64 blob content (it holds line breaks) to bytes. */
export function base64ToBytes(b64: string): Uint8Array<ArrayBuffer> {
  const bin = atob(b64.replace(/\s+/g, ''));
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
  return bytes;
}

function resetTime(response: Response): string {
  const reset = Number(response.headers.get('x-ratelimit-reset'));
  if (!Number.isFinite(reset) || reset <= 0) return '';
  return ` It resets at ${new Date(reset * 1000).toLocaleTimeString()}.`;
}

/** The error for a non-2xx answer. */
function httpError(response: Response, what: string): SyncError {
  const { status } = response;
  const remaining = response.headers.get('x-ratelimit-remaining');
  const retryAfter = response.headers.get('retry-after') !== null;
  if (
    status === 429 ||
    ((status === 403 || status === 401) && remaining === '0') ||
    ((status === 403 || status === 429) && retryAfter)
  ) {
    return new SyncError('rate_limit', `GitHub rate limit reached: try again later.${resetTime(response)}`);
  }
  if (status === 401) {
    return new SyncError('auth', 'GitHub refused the token (401). It may have expired or been revoked: sign in again.');
  }
  if (status === 403) {
    return new SyncError('auth', 'GitHub refused access (403). Check that the token can read the contents of the repository.');
  }
  if (status === 404) {
    return new SyncError('auth', `GitHub cannot find ${what} (404). The token probably has no access to the repository.`);
  }
  return new SyncError('unexpected', `GitHub answered ${String(status)} for ${what}.`);
}

/** A fetch of a GitHub API path with the token; JSON body of a 2xx answer. */
async function githubJson<T>(fetchFn: FetchFn, token: string, path: string, what: string, signal: AbortSignal): Promise<T | null> {
  let response: Response;
  try {
    response = await fetchFn(`${API}${path}`, {
      headers: { Authorization: `Bearer ${token}`, Accept: 'application/vnd.github+json' },
      cache: 'no-store',
      signal,
    });
  } catch {
    throw new SyncError('network', NETWORK_MESSAGE);
  }
  if (!response.ok) throw httpError(response, what);
  try {
    return (await response.json()) as T | null;
  } catch (e) {
    // A dropped connection fails the body read with a TypeError (or an AbortError); bad JSON is a SyntaxError.
    if (e instanceof SyntaxError) throw new SyncError('unexpected', `GitHub sent an unreadable answer for ${what}.`);
    throw new SyncError('network', NETWORK_MESSAGE);
  }
}

/** Run `task(item)` over `items`, at most `limit` at a time; stop starting new ones after a failure or an abort. */
async function pool<T>(items: T[], limit: number, signal: AbortSignal, task: (item: T) => Promise<void>): Promise<void> {
  let next = 0;
  let failure: unknown = null;
  const worker = async () => {
    while (failure === null && !signal.aborted && next < items.length) {
      const item = items[next++];
      try {
        await task(item);
      } catch (e) {
        failure ??= e;
      }
    }
  };
  await Promise.all(Array.from({ length: Math.min(limit, items.length) }, worker));
  // eslint-disable-next-line @typescript-eslint/only-throw-error -- rethrows what a task threw (an Error in practice), as the JS did
  if (failure !== null) throw failure;
}

async function run(
  storage: SnapshotStorage,
  token: string,
  fetchFn: FetchFn,
  concurrency: number,
  onProgress: SyncOptions['onProgress'],
  signal: AbortSignal,
): Promise<SyncSuccess> {
  const base = `/repos/${OWNER}/${REPO}`;
  const previous = await storage.getManifest();

  const head = await githubJson<CommitAnswer>(fetchFn, token, `${base}/commits/${BRANCH}`, `the branch ${BRANCH}`, signal);
  const commit = head?.sha;
  const treeSha = head?.commit?.tree?.sha;
  if (typeof commit !== 'string' || typeof treeSha !== 'string') {
    throw new SyncError('unexpected', 'GitHub sent a commit without a sha or a tree.');
  }
  const date = head?.commit?.committer?.date ?? head?.commit?.author?.date ?? null; // `head.commit` exists: the checks above passed

  if (previous !== null && previous.commit === commit) {
    // Up to date only if every blob of the manifest is still there; else go on and fetch the missing ones.
    const have = new Set(await storage.listBlobShas());
    if (Object.values(previous.files).every((sha) => have.has(sha))) {
      return { ok: true, commit, date: previous.date, added: 0, changed: 0, removed: 0, bytes: 0, upToDate: true };
    }
  }

  const tree = await githubJson<TreeAnswer>(fetchFn, token, `${base}/git/trees/${treeSha}?recursive=1`, 'the file tree', signal);
  if (tree?.truncated) {
    throw new SyncError('unexpected', 'GitHub cut the file tree short (too many files): the Snapshot was not changed.');
  }
  if (!Array.isArray(tree?.tree)) throw new SyncError('unexpected', 'GitHub sent a file tree without entries.');

  const files: Record<string, string> = {};
  for (const entry of tree.tree) {
    if (entry.type === 'blob' && isSnapshotPath(entry.path)) files[entry.path] = entry.sha;
  }

  const old = previous?.files ?? {};
  let added = 0;
  let changed = 0;
  let removed = 0;
  for (const [path, sha] of Object.entries(files)) {
    if (!(path in old)) added++;
    else if (old[path] !== sha) changed++;
  }
  for (const path of Object.keys(old)) if (!(path in files)) removed++;

  const stored = new Set(await storage.listBlobShas());
  const missing = [...new Set(Object.values(files))].filter((sha) => !stored.has(sha));
  let bytes = 0;
  let done = 0;
  await pool(missing, concurrency, signal, async (sha) => {
    const blob = await githubJson<BlobAnswer>(fetchFn, token, `${base}/git/blobs/${sha}`, `the file ${sha.slice(0, 7)}`, signal);
    if (blob?.encoding !== 'base64' || typeof blob.content !== 'string') {
      throw new SyncError('unexpected', `GitHub sent the file ${sha.slice(0, 7)} in an unknown encoding.`);
    }
    const data = base64ToBytes(blob.content);
    await storage.putBlob(sha, data);
    bytes += data.length;
    onProgress?.({ done: ++done, total: missing.length });
  });

  // The switch: one write. Everything before it left the previous Snapshot as it was.
  if (signal.aborted) throw new SyncError('unexpected', CANCELLED);
  await storage.putManifest({ commit, date, syncedAt: new Date().toISOString(), files });

  // Garbage collection, only now: the new manifest is in place. The switch is done, so a failure
  // here is not a failed sync: the leftovers are collected by the next one.
  try {
    const used = new Set(Object.values(files));
    for (const sha of await storage.listBlobShas()) {
      if (!used.has(sha)) await storage.deleteBlob(sha);
    }
  } catch {
    // ignored on purpose
  }

  return { ok: true, commit, date, added, changed, removed, bytes, upToDate: false };
}

async function runGuarded(storage: SnapshotStorage, options: SyncOptions, signal: AbortSignal): Promise<SyncResult> {
  const { fetch: fetchFn = globalThis.fetch, concurrency = CONCURRENCY, onProgress } = options;
  try {
    // A sign-out may have cancelled this sync while it waited for the lock.
    if (signal.aborted) return { ok: false, kind: 'unexpected', message: CANCELLED };
    const token = options.token ?? (await getToken(storage));
    if (!token) throw new SyncError('auth', 'Sign in with a GitHub token first.');
    if (!isValidToken(token)) {
      throw new SyncError('auth', 'The token has characters a GitHub token never has: sign in again with a fresh copy.');
    }
    return await run(storage, token, fetchFn, concurrency, onProgress, signal);
  } catch (e) {
    if (signal.aborted) return { ok: false, kind: 'unexpected', message: CANCELLED };
    if (e instanceof SyncError) return { ok: false, kind: e.kind, message: e.message };
    const quota = (e as { name?: unknown } | null | undefined)?.name === 'QuotaExceededError';
    return {
      ok: false,
      kind: 'unexpected',
      message: quota
        ? 'The phone has no room left for the Snapshot. The previous one was kept.'
        : `Sync failed: ${errorMessageSafe(e)}. The previous Snapshot was kept.`,
    };
  }
}

/**
 * Sync the Snapshot in `storage` with `main`. Options: `token` (default: the stored one),
 * `fetch` (default: the global one), `concurrency`, `onProgress({done, total})`, `locks` (a Web
 * Locks `LockManager`, default `navigator.locks`; null runs without the cross-tab lock). A call
 * made while a sync runs on the same storage returns that sync's promise (its options win).
 */
export function sync(storage: SnapshotStorage, options: SyncOptions = {}): Promise<SyncResult> {
  const state = syncState(storage);
  if (state.signingOut > 0) {
    return Promise.resolve<SyncFailure>({ ok: false, kind: 'auth', message: 'You are signing out: sign in again to sync.' });
  }
  if (state.running !== null) return state.running;
  const controller = new AbortController();
  state.controller = controller;
  const locks = options.locks === undefined ? defaultLocks() : options.locks;
  const locked = (async () => withSnapshotLock(locks, () => runGuarded(storage, options, controller.signal)))();
  const running = locked
    .catch((e: unknown): SyncFailure => ({ ok: false, kind: 'unexpected', message: `Sync failed: ${errorMessageSafe(e)}. The previous Snapshot was kept.` }))
    .finally(() => {
      state.running = null;
      state.controller = null;
    });
  state.running = running;
  return running;
}
