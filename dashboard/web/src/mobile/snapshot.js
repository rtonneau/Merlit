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
// returns the file map the read core takes (`core/files.js`): `{path: text}`, with the binary
// assets (figures) as `Uint8Array`.

/** Extensions read as UTF-8 text; every other file of the Snapshot is kept as bytes. */
const TEXT_EXTENSIONS = new Set(['md', 'bib', 'yaml', 'yml', 'json', 'csv', 'txt', 'toml']);

export function isTextPath(path) {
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
export function isSnapshotPath(path) {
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
export function createSnapshot(storage) {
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
      const out = {};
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

/** The Web Locks API of this context (`navigator.locks`), or null where there is none. */
export function defaultLocks() {
  return globalThis.navigator?.locks ?? null;
}

/**
 * Run `fn` holding the exclusive Snapshot lock, when `locks` (a Web Locks `LockManager`) is
 * given; else run it directly. The lock spans every tab and the installed app of this origin,
 * so two tabs cannot run a sync and a sign-out (or the garbage collection of two syncs) at the
 * same time; the per-storage state below only covers one tab.
 */
export function withSnapshotLock(locks, fn) {
  if (!locks || typeof locks.request !== 'function') return fn();
  return locks.request(SNAPSHOT_LOCK, { mode: 'exclusive' }, () => fn());
}

const syncStates = new WeakMap();

/**
 * What is running on a storage, shared by `sync` and `signOut` (which cannot import each other):
 * `{running: Promise|null, controller: AbortController|null, signingOut: number}`.
 */
export function syncState(storage) {
  let state = syncStates.get(storage);
  if (state === undefined) {
    state = { running: null, controller: null, signingOut: 0 };
    syncStates.set(storage, state);
  }
  return state;
}

/** A storage in memory (the tests, and the fallback where IndexedDB is missing). */
export function createMemoryStorage() {
  let manifest = null;
  let token = null;
  const blobs = new Map();
  return {
    async getManifest() {
      return manifest === null ? null : structuredClone(manifest);
    },
    async putManifest(m) {
      manifest = structuredClone(m);
    },
    async readSnapshot() {
      await null; // a real storage is asynchronous; the read itself is one step
      const m = manifest === null ? null : structuredClone(manifest);
      const found = new Map();
      if (m !== null) {
        for (const sha of Object.values(m.files)) if (blobs.has(sha)) found.set(sha, blobs.get(sha));
      }
      return { manifest: m, blobs: found };
    },
    async getBlob(sha) {
      return blobs.has(sha) ? blobs.get(sha) : null;
    },
    async putBlob(sha, bytes) {
      blobs.set(sha, bytes);
    },
    async deleteBlob(sha) {
      blobs.delete(sha);
    },
    async listBlobShas() {
      return [...blobs.keys()];
    },
    async getToken() {
      return token;
    },
    async putToken(t) {
      token = t;
    },
    async deleteToken() {
      token = null;
    },
    async clear() {
      manifest = null;
      token = null;
      blobs.clear();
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
function requestError(event, tx) {
  return event?.target?.error ?? tx.error ?? new Error('IndexedDB request failed');
}

/** A storage on IndexedDB (the phone). Not exercised by the Node tests: Node has no IndexedDB. */
export function createIndexedDbStorage(name = 'literarthur-snapshot', idb = globalThis.indexedDB) {
  let opened = null;
  const open = () => {
    if (opened === null) {
      opened = new Promise((resolve, reject) => {
        const req = idb.open(name, DB_VERSION);
        req.onupgradeneeded = () => {
          req.result.createObjectStore(META);
          req.result.createObjectStore(BLOBS);
        };
        req.onsuccess = () => resolve(req.result);
        req.onerror = () => reject(req.error);
        req.onblocked = () => reject(new Error('the Snapshot database is blocked by another tab'));
      });
      opened.catch(() => {
        opened = null;
      });
    }
    return opened;
  };

  /** Run `fn(...stores)` in one transaction; resolves with its request's result once committed. */
  const run = async (storeNames, mode, fn) => {
    const db = await open();
    return new Promise((resolve, reject) => {
      const tx = db.transaction(storeNames, mode);
      const stores = storeNames.map((n) => tx.objectStore(n));
      let result;
      const req = fn(...stores);
      if (req) req.onsuccess = () => (result = req.result);
      tx.oncomplete = () => resolve(result);
      tx.onerror = (event) => reject(requestError(event, tx));
      tx.onabort = () => reject(tx.error ?? new Error('transaction aborted'));
    });
  };

  const getMeta = async (key) => (await run([META], 'readonly', (s) => s.get(key))) ?? null;
  const putMeta = (key, value) => run([META], 'readwrite', (s) => s.put(value, key));
  const deleteMeta = (key) => run([META], 'readwrite', (s) => s.delete(key));

  return {
    getManifest: () => getMeta('manifest'),
    putManifest: (m) => putMeta('manifest', m),
    async readSnapshot() {
      const db = await open();
      return new Promise((resolve, reject) => {
        const tx = db.transaction([META, BLOBS], 'readonly');
        const blobStore = tx.objectStore(BLOBS);
        const out = { manifest: null, blobs: new Map() };
        const req = tx.objectStore(META).get('manifest');
        req.onsuccess = () => {
          out.manifest = req.result ?? null;
          if (out.manifest === null) return;
          for (const sha of new Set(Object.values(out.manifest.files))) {
            const r = blobStore.get(sha);
            r.onsuccess = () => {
              if (r.result !== undefined) out.blobs.set(sha, r.result);
            };
          }
        };
        tx.oncomplete = () => resolve(out);
        tx.onerror = (event) => reject(requestError(event, tx));
        tx.onabort = () => reject(tx.error ?? new Error('transaction aborted'));
      });
    },
    async getBlob(sha) {
      return (await run([BLOBS], 'readonly', (s) => s.get(sha))) ?? null;
    },
    putBlob: (sha, bytes) => run([BLOBS], 'readwrite', (s) => s.put(bytes, sha)),
    deleteBlob: (sha) => run([BLOBS], 'readwrite', (s) => s.delete(sha)),
    async listBlobShas() {
      return (await run([BLOBS], 'readonly', (s) => s.getAllKeys())) ?? [];
    },
    getToken: () => getMeta('token'),
    putToken: (t) => putMeta('token', t),
    deleteToken: () => deleteMeta('token'),
    clear: () =>
      run([META, BLOBS], 'readwrite', (meta, blobs) => {
        meta.clear();
        return blobs.clear();
      }),
  };
}
