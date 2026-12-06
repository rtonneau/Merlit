// The Snapshot: the on-phone copy of the tracked files of `main` at one commit.
//
// It sits over a storage interface so the same logic runs on IndexedDB (the phone) and on
// a Map (the tests). A storage is async and holds three things:
//
//   getManifest() / putManifest(m)    the one record naming the Snapshot; a single write, so
//                                     switching to a new Snapshot is atomic
//   readSnapshot()                    `{manifest, blobs: Map(sha -> bytes)}` read in ONE transaction,
//                                     so a sync switching and collecting meanwhile cannot tear it
//   getBlob(sha) / putBlob(sha, u8)   file contents by git blob SHA (a file is never fetched twice)
//   deleteBlob(sha) / listBlobShas()  garbage collection
//   getToken() / putToken(t) / deleteToken()   the GitHub token, kept next to the Snapshot
//   clear()                           everything above, for Sign out
//
// The manifest is `{commit, date, syncedAt, files: {path: blobSha}}`. `files()` of a Snapshot
// returns the file map the read core takes (`FileMap`): `{path: text}`, with the binary
// assets (figures) as `Uint8Array`.

import type { SyncResult } from '../sync/sync.js';

/**
 * The tracked files of the base: path (relative to the root, `/` separators) to content. A text
 * file is a string; the binary assets (figures) of a Snapshot are `Uint8Array`. The read core
 * only opens text files.
 */
export type FileMap = Record<string, string | Uint8Array<ArrayBuffer>>;

/** The record naming the Snapshot: the commit, and the git blob SHA of every file. */
export interface Manifest {
  commit: string;
  date: string | null;
  syncedAt: string;
  files: Record<string, string>;
}

/** What `readSnapshot` returns: the manifest and the blobs it names that the storage holds. */
export interface SnapshotRead {
  manifest: Manifest | null;
  blobs: Map<string, Uint8Array<ArrayBuffer>>;
}

/** The storage under a Snapshot (IndexedDB on the phone, a Map in the tests). */
export interface SnapshotStorage {
  getManifest: () => Promise<Manifest | null>;
  putManifest: (m: Manifest) => Promise<void>;
  readSnapshot: () => Promise<SnapshotRead>;
  getBlob: (sha: string) => Promise<Uint8Array<ArrayBuffer> | null>;
  putBlob: (sha: string, bytes: Uint8Array<ArrayBuffer>) => Promise<void>;
  deleteBlob: (sha: string) => Promise<void>;
  listBlobShas: () => Promise<string[]>;
  getToken: () => Promise<string | null>;
  putToken: (t: string) => Promise<void>;
  deleteToken: () => Promise<void>;
  clear: () => Promise<void>;
}

/** The Snapshot over a storage. */
export interface Snapshot {
  manifest: () => Promise<Manifest | null>;
  files: () => Promise<FileMap>;
}

/** Extensions read as UTF-8 text; every other file of the Snapshot is kept as bytes. */
const TEXT_EXTENSIONS = new Set(['md', 'bib', 'yaml', 'yml', 'json', 'csv', 'txt', 'toml']);

export function isTextPath(path: string): boolean {
  const name = path.slice(path.lastIndexOf('/') + 1);
  const dot = name.lastIndexOf('.');
  return dot > 0 && TEXT_EXTENSIONS.has(name.slice(dot + 1).toLowerCase());
}

/** The files at the repository root that the read core opens. */
const ROOT_FILES = new Set([
  'AGENTS.md',
  'tags.toml', // the Tags view and the tag tooltips
  'authors.toml', // author details: the Authors view and the author tooltips
  'library.bib', // the full names of the authors
]);

/**
 * True for the paths the views read: `papers/<folder>/card.md`, the main and supplement text
 * (`*.lite.md`, `*.si.lite.md`), `papers/<folder>/assets/*` except `ocr*.json` (figures, and
 * `references.md` and `references.bib` for the bibliography and the citations), `issues/*.md`,
 * `notes/*.md` (search), and `AGENTS.md`, `tags.toml`, `authors.toml` and `library.bib` at the
 * root. Never `not_to_use/`, never a PDF (a `*.pdf` is refused whatever its folder, as a safety
 * net).
 */
export function isSnapshotPath(path: string): boolean {
  if (path.toLowerCase().endsWith('.pdf')) return false;
  if (ROOT_FILES.has(path)) return true;
  const parts = path.split('/');
  if (parts.length === 2) {
    return (parts[0] === 'issues' || parts[0] === 'notes') && parts[1].endsWith('.md');
  }
  if (parts.length === 3 && parts[0] === 'papers') {
    return parts[2] === 'card.md' || parts[2].endsWith('.lite.md');
  }
  if (parts.length === 4 && parts[0] === 'papers' && parts[2] === 'assets') {
    const name = parts[3];
    return !(name.startsWith('ocr') && name.endsWith('.json'));
  }
  return false;
}

/** The Snapshot over a storage. */
export function createSnapshot(storage: SnapshotStorage): Snapshot {
  return {
    /** The manifest of the stored Snapshot, or null when none was synced. */
    manifest: () => storage.getManifest(),

    /**
     * The file map for the read core; empty when no Snapshot is stored. The manifest and its
     * blobs come from one read, so the map is a complete Snapshot (the old or the new one when a
     * sync runs meanwhile). A blob the manifest names but the storage lacks is an error.
     */
    async files() {
      const { manifest, blobs } = await storage.readSnapshot();
      const out: FileMap = {};
      if (manifest === null) return out;
      const decoder = new TextDecoder('utf-8', { ignoreBOM: true });
      for (const [path, sha] of Object.entries(manifest.files)) {
        const bytes = blobs.get(sha);
        if (bytes === undefined) throw new Error(`The Snapshot is incomplete: the file ${path} is missing from the storage.`);
        out[path] = isTextPath(path) ? decoder.decode(bytes) : bytes;
      }
      return out;
    },
  };
}

/** The name of the Web Lock that sync and Sign out hold while they touch the Snapshot. */
export const SNAPSHOT_LOCK = 'literarthur-snapshot';

/** What the Snapshot lock needs of the Web Locks API (`navigator.locks`, a `LockManager`). */
export interface SnapshotLocks {
  request: <T>(name: string, options: { mode: 'exclusive' }, callback: () => Promise<T>) => Promise<T>;
}

/** The Web Locks API of this context (`navigator.locks`), or null where there is none. */
export function defaultLocks(): SnapshotLocks | null {
  return (globalThis as { navigator?: { locks?: SnapshotLocks } }).navigator?.locks ?? null;
}

/**
 * Run `fn` holding the exclusive Snapshot lock, when `locks` (a Web Locks `LockManager`) is
 * given; else run it directly. The lock spans every tab and the installed app of this origin,
 * so two tabs cannot run a sync and a sign-out (or the garbage collection of two syncs) at the
 * same time; the per-storage state below only covers one tab.
 */
export function withSnapshotLock<T>(locks: SnapshotLocks | null | undefined, fn: () => Promise<T>): Promise<T> {
  if (!locks || typeof locks.request !== 'function') return fn();
  return locks.request(SNAPSHOT_LOCK, { mode: 'exclusive' }, () => fn());
}

/**
 * What is running on a storage, shared by `sync` and `signOut` (which cannot import each other):
 * the running sync, its controller, and how many sign-outs are in progress.
 */
export interface SyncState {
  running: Promise<SyncResult> | null;
  controller: AbortController | null;
  signingOut: number;
}

const syncStates = new WeakMap<SnapshotStorage, SyncState>();

/** The state of the sync and sign-out running on `storage`. */
export function syncState(storage: SnapshotStorage): SyncState {
  let state = syncStates.get(storage);
  if (state === undefined) {
    state = { running: null, controller: null, signingOut: 0 };
    syncStates.set(storage, state);
  }
  return state;
}

/** A storage in memory (the tests, and the fallback where IndexedDB is missing). */
export function createMemoryStorage(): SnapshotStorage {
  let manifest: Manifest | null = null;
  let token: string | null = null;
  const blobs = new Map<string, Uint8Array<ArrayBuffer>>();
  return {
    getManifest() {
      return Promise.resolve(manifest === null ? null : structuredClone(manifest));
    },
    putManifest(m) {
      manifest = structuredClone(m);
      return Promise.resolve();
    },
    async readSnapshot() {
      await Promise.resolve(); // a real storage is asynchronous; the read itself is one step
      const m = manifest === null ? null : structuredClone(manifest);
      const found = new Map<string, Uint8Array<ArrayBuffer>>();
      if (m !== null) {
        for (const sha of Object.values(m.files)) {
          if (blobs.has(sha)) found.set(sha, blobs.get(sha) as Uint8Array<ArrayBuffer>);
        }
      }
      return { manifest: m, blobs: found };
    },
    getBlob(sha) {
      return Promise.resolve(blobs.has(sha) ? (blobs.get(sha) as Uint8Array<ArrayBuffer>) : null);
    },
    putBlob(sha, bytes) {
      blobs.set(sha, bytes);
      return Promise.resolve();
    },
    deleteBlob(sha) {
      blobs.delete(sha);
      return Promise.resolve();
    },
    listBlobShas() {
      return Promise.resolve([...blobs.keys()]);
    },
    getToken() {
      return Promise.resolve(token);
    },
    putToken(t) {
      token = t;
      return Promise.resolve();
    },
    deleteToken() {
      token = null;
      return Promise.resolve();
    },
    clear() {
      manifest = null;
      token = null;
      blobs.clear();
      return Promise.resolve();
    },
  };
}

const DB_VERSION = 1;
const META = 'meta'; // key -> value: 'manifest', 'token'
const BLOBS = 'blobs'; // blob sha -> Uint8Array

/**
 * The error of a failed request, from the `error` event that reached the transaction. At that
 * point `tx.error` is still null (it is set only when the transaction aborts), so the error is
 * the one of the request the event came from.
 */
function requestError(event: Event | undefined, tx: IDBTransaction): Error {
  return (event?.target as IDBRequest | null | undefined)?.error ?? tx.error ?? new Error('IndexedDB request failed');
}

/** A storage on IndexedDB (the phone). Not exercised by the Node tests: Node has no IndexedDB. */
export function createIndexedDbStorage(name = 'literarthur-snapshot', idb: IDBFactory = globalThis.indexedDB): SnapshotStorage {
  let opened: Promise<IDBDatabase> | null = null;
  const open = (): Promise<IDBDatabase> => {
    if (opened === null) {
      opened = new Promise<IDBDatabase>((resolve, reject) => {
        const req = idb.open(name, DB_VERSION);
        req.onupgradeneeded = () => {
          req.result.createObjectStore(META);
          req.result.createObjectStore(BLOBS);
        };
        req.onsuccess = () => {
          resolve(req.result);
        };
        req.onerror = () => {
          // eslint-disable-next-line @typescript-eslint/prefer-promise-reject-errors -- rejects with the request's own error, as the JS did
          reject(req.error);
        };
        req.onblocked = () => {
          reject(new Error('the Snapshot database is blocked by another tab'));
        };
      });
      opened.catch(() => {
        opened = null;
      });
    }
    return opened;
  };

  /** Run `fn(...stores)` in one transaction; resolves with its request's result once committed. */
  const run = async <T>(
    storeNames: string[],
    mode: IDBTransactionMode,
    fn: (...stores: IDBObjectStore[]) => IDBRequest<T> | undefined,
  ): Promise<T | undefined> => {
    const db = await open();
    return new Promise<T | undefined>((resolve, reject) => {
      const tx = db.transaction(storeNames, mode);
      const stores = storeNames.map((n) => tx.objectStore(n));
      let result: T | undefined;
      const req = fn(...stores);
      if (req) {
        req.onsuccess = () => {
          result = req.result;
        };
      }
      tx.oncomplete = () => {
        resolve(result);
      };
      tx.onerror = (event) => {
        reject(requestError(event, tx));
      };
      tx.onabort = () => {
        reject(tx.error ?? new Error('transaction aborted'));
      };
    });
  };

  const getMeta = async <T>(key: string): Promise<T | null> => (await run<T>([META], 'readonly', (s) => s.get(key) as IDBRequest<T>)) ?? null;
  const putMeta = async (key: string, value: unknown): Promise<void> => {
    await run([META], 'readwrite', (s) => s.put(value, key));
  };
  const deleteMeta = async (key: string): Promise<void> => {
    await run([META], 'readwrite', (s) => s.delete(key));
  };

  return {
    getManifest: () => getMeta<Manifest>('manifest'),
    putManifest: (m) => putMeta('manifest', m),
    async readSnapshot() {
      const db = await open();
      return new Promise<SnapshotRead>((resolve, reject) => {
        const tx = db.transaction([META, BLOBS], 'readonly');
        const blobStore = tx.objectStore(BLOBS);
        const out: SnapshotRead = { manifest: null, blobs: new Map() };
        const req = tx.objectStore(META).get('manifest');
        req.onsuccess = () => {
          out.manifest = (req.result as Manifest | undefined) ?? null;
          if (out.manifest === null) return;
          for (const sha of new Set(Object.values(out.manifest.files))) {
            const r = blobStore.get(sha);
            r.onsuccess = () => {
              if (r.result !== undefined) out.blobs.set(sha, r.result as Uint8Array<ArrayBuffer>);
            };
          }
        };
        tx.oncomplete = () => {
          resolve(out);
        };
        tx.onerror = (event) => {
          reject(requestError(event, tx));
        };
        tx.onabort = () => {
          reject(tx.error ?? new Error('transaction aborted'));
        };
      });
    },
    async getBlob(sha) {
      return (await run<Uint8Array<ArrayBuffer>>([BLOBS], 'readonly', (s) => s.get(sha) as IDBRequest<Uint8Array<ArrayBuffer>>)) ?? null;
    },
    putBlob: async (sha, bytes) => {
      await run([BLOBS], 'readwrite', (s) => s.put(bytes, sha));
    },
    deleteBlob: async (sha) => {
      await run([BLOBS], 'readwrite', (s) => s.delete(sha));
    },
    async listBlobShas() {
      return (await run<string[]>([BLOBS], 'readonly', (s) => s.getAllKeys() as IDBRequest<string[]>)) ?? [];
    },
    getToken: () => getMeta<string>('token'),
    putToken: (t) => putMeta('token', t),
    deleteToken: () => deleteMeta('token'),
    clear: async () => {
      await run([META, BLOBS], 'readwrite', (meta, blobs) => {
        meta.clear();
        return blobs.clear();
      });
    },
  };
}
