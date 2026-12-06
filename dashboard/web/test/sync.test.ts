// Tests of the Snapshot and Sync (src/mobile/snapshot, sync and token) against a fake
// GitHub: a `fetch` stub over a small repository kept in memory, and the in-memory storage.
// No call reaches the real GitHub API.
//
// Run with `npm test` (node --test).

import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { test } from 'vitest';

import { createMemoryStorage, createSnapshot, isSnapshotPath } from '../src/mobile/snapshot/index.js';
import type { SnapshotLocks, SnapshotStorage } from '../src/mobile/snapshot/index.js';
import { sync as syncRaw } from '../src/mobile/sync/index.js';
import type { FetchFn, SyncErrorKind, SyncOptions } from '../src/mobile/sync/index.js';
import { getToken, setToken, signOut } from '../src/mobile/token/index.js';

/** A sync result read loosely, as the assertions below do: the fields of both shapes (a success has no `kind`). */
interface LooseResult {
  ok: boolean;
  kind?: SyncErrorKind;
  message?: string;
  commit?: string;
  date?: string | null;
  added?: number;
  changed?: number;
  removed?: number;
  bytes?: number;
  upToDate?: boolean;
}

const sync: (storage: SnapshotStorage, options?: SyncOptions) => Promise<LooseResult> = syncRaw;

/** The value of something the test knows is there (a manifest after a sync). */
function must<T>(value: T | null | undefined): T {
  assert.ok(value !== null && value !== undefined);
  return value;
}

/** A file of the fake repository: text, or the bytes of a figure. */
type Content = string | Uint8Array<ArrayBuffer>;

const enc = new TextEncoder();
const bytesOf = (v: Content): Uint8Array<ArrayBuffer> => (typeof v === 'string' ? enc.encode(v) : v);

/** What a fake GitHub answers when `fail` makes it: a response, or a body that cannot be read. */
type FakeAnswer = Response | { ok: boolean; status: number; headers: Headers; json: () => Promise<unknown> };

/** A deferred promise: `release()` settles `gate`. */
function deferred(): { gate: Promise<void>; release: () => void } {
  let release!: () => void;
  const gate = new Promise<void>((r) => (release = r));
  return { gate, release };
}

/** The git blob SHA of some bytes, as GitHub computes it. */
function blobSha(data: Uint8Array): string {
  const h = createHash('sha1');
  h.update(`blob ${String(data.length)}\0`);
  h.update(data);
  return h.digest('hex');
}

/** Base64 with a line break every 60 characters, as the GitHub blobs API sends it. */
function base64Lines(data: Uint8Array): string {
  return Buffer.from(data).toString('base64').replace(/(.{60})/g, '$1\n');
}

const json = (body: unknown, init: ResponseInit = {}): Response =>
  new Response(JSON.stringify(body), { status: 200, headers: { 'content-type': 'application/json' }, ...init });

/**
 * A fake GitHub for one repository. `repo.files` is `{path: text|Uint8Array}`; `repo.commit`
 * names the head. `repo.fail(url, n)` may answer a Response or throw for the n-th call.
 */
interface FakeGithub {
  files: Record<string, Content>;
  commit: string;
  date: string;
  truncated: boolean;
  calls: { url: string; init: RequestInit }[];
  fail: ((url: string, n: number) => FakeAnswer | null | undefined) | null;
  token: string;
  fetch: FetchFn;
  blobCalls: () => number;
}

function fakeGithub(files: Record<string, Content>, commit = 'c1', date = '2026-11-25T10:00:00Z'): FakeGithub {
  const repo: FakeGithub = {
    files: { ...files },
    commit,
    date,
    truncated: false,
    calls: [],
    fail: null,
    token: 'tok',
    fetch: () => Promise.reject(new Error('set below')),
    blobCalls: () => 0,
  };
  const treeSha = () => `tree-${repo.commit}`;
  const answer = (url: string, init: RequestInit): Response => {
    repo.calls.push({ url, init });
    const n = repo.calls.length;
    const override = repo.fail?.(url, n);
    if (override) return override as Response;
    const headers = init.headers as Record<string, string> | undefined;
    const auth = headers?.Authorization;
    if (auth !== `Bearer ${repo.token}`) return json({ message: 'Bad credentials' }, { status: 401 });
    assert.equal(headers?.Accept, 'application/vnd.github+json');
    const path = url.replace('https://api.github.com', '');
    if (path === '/repos/rtonneau/LiterArthur/commits/main') {
      return json({ sha: repo.commit, commit: { committer: { date: repo.date }, tree: { sha: treeSha() } } });
    }
    if (path === `/repos/rtonneau/LiterArthur/git/trees/${treeSha()}?recursive=1`) {
      const tree = Object.entries(repo.files).map(([p, v]) => ({
        path: p,
        type: 'blob',
        sha: blobSha(bytesOf(v)),
      }));
      tree.push({ path: 'papers', type: 'tree', sha: 'dir' });
      return json({ sha: treeSha(), tree, truncated: repo.truncated });
    }
    const m = path.match(/^\/repos\/rtonneau\/LiterArthur\/git\/blobs\/([0-9a-f]+)$/);
    if (m) {
      for (const v of Object.values(repo.files)) {
        const data = bytesOf(v);
        if (blobSha(data) === m[1]) return json({ sha: m[1], encoding: 'base64', content: base64Lines(data) });
      }
      return json({ message: 'Not Found' }, { status: 404 });
    }
    return json({ message: 'Not Found' }, { status: 404 });
  };
  // a failure inside `answer` (a throw of `fail`, a failed assertion) rejects the promise, as an async function would
  repo.fetch = (url, init) =>
    new Promise<Response>((resolve) => {
      resolve(answer(url, init));
    });
  repo.blobCalls = () => repo.calls.filter((c) => c.url.includes('/git/blobs/')).length;
  return repo;
}

const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0xff, 0x00, 0xfe]);

/** A repository with Snapshot files, files that must be left out, and a binary figure. */
function baseFiles(): Record<string, Content> {
  return {
    'AGENTS.md': '# Rules\n',
    'papers/2024_A_x/card.md': '---\nkey: A_2024\n---\nCard é\n',
    'papers/2024_A_x/2024_A_x.lite.md': '<!-- page 1 -->\nText\n',
    'papers/2024_A_x/2024_A_x.si.lite.md': '<!-- page 1 -->\nSI\n',
    'papers/2024_A_x/assets/references.md': 'Refs\n',
    'papers/2024_A_x/assets/references.bib': '% [1]\n@article{x, title={T}}\n',
    'papers/2024_A_x/assets/img-0.jpeg': PNG,
    'papers/2024_A_x/assets/ocr.json': '{"big": true}',
    'papers/2024_A_x/assets/ocr.si.json': '{"big": true}',
    'papers/2024_A_x/not_to_use/2024_A_x.md': 'full',
    'papers/2024_A_x/records.yaml': 'records: []\n',
    'issues/one.md': '---\nstatus: open\n---\n',
    'notes/2026-01-01_n.md': 'note\n',
    'INDEX.md': 'index\n',
    'tags.toml': '[tags]\nflash = ""\n',
    'authors.toml': '["A B."]\norcid_source = "manual"\n',
    'library.bib': '@article{A_2024, author = {A, B}}\n',
    'records.sql': 'CREATE TABLE records ();\n',
    'tools/base/dashboard_mcp.py': 'pass\n',
  };
}

// Sorted as `Object.keys(...).sort()` sorts.
const KEPT = [
  'AGENTS.md',
  'authors.toml',
  'issues/one.md',
  'library.bib',
  'notes/2026-01-01_n.md',
  'papers/2024_A_x/2024_A_x.lite.md',
  'papers/2024_A_x/2024_A_x.si.lite.md',
  'papers/2024_A_x/assets/img-0.jpeg',
  'papers/2024_A_x/assets/references.bib',
  'papers/2024_A_x/assets/references.md',
  'papers/2024_A_x/card.md',
  'tags.toml',
];

test('isSnapshotPath keeps what the views read and nothing else', () => {
  for (const p of KEPT) assert.ok(isSnapshotPath(p), p);
  for (const p of [
    'INDEX.md',
    'papers/x/assets/ocr.json',
    'papers/x/assets/ocr.si.json',
    'papers/x/not_to_use/x.md',
    'papers/x/not_to_use/x.pdf',
    'papers/x/records.yaml',
    'papers/x/digitised/fig.json',
    'issues/sub/a.md',
    'issues/a.txt',
    'tools/base/dashboard_mcp.py',
    'README.md',
    'records.sql',
    'records.sqlite',
    'papers/tags.toml', // the root files only at the root
    'issues/authors.toml',
    'sub/library.bib',
    'library.bib.bak',
    'Tags.toml',
    'papers/x/assets/scan.pdf',
    'papers/x/assets/SCAN.PDF',
  ]) {
    assert.ok(!isSnapshotPath(p), p);
  }
});

test('first sync fills the Snapshot and reports what it did', async () => {
  const gh = fakeGithub(baseFiles());
  const storage = createMemoryStorage();
  await setToken(storage, '  tok \n');
  const r = await sync(storage, { fetch: gh.fetch });

  assert.equal(r.ok, true);
  assert.equal(r.commit, 'c1');
  assert.equal(r.date, '2026-11-25T10:00:00Z');
  assert.deepEqual([r.added, r.changed, r.removed], [KEPT.length, 0, 0]);
  const expectedBytes = KEPT.reduce((n, p) => n + bytesOf(baseFiles()[p]).length, 0);
  assert.equal(r.bytes, expectedBytes);
  assert.equal(gh.blobCalls(), KEPT.length);

  const snap = createSnapshot(storage);
  const manifest = must(await snap.manifest());
  assert.equal(manifest.commit, 'c1');
  assert.deepEqual(Object.keys(manifest.files).sort(), KEPT);

  const files = await snap.files();
  assert.deepEqual(Object.keys(files).sort(), KEPT);
  assert.equal(files['papers/2024_A_x/card.md'], '---\nkey: A_2024\n---\nCard é\n');
  assert.equal(typeof files['AGENTS.md'], 'string');
  const figure = files['papers/2024_A_x/assets/img-0.jpeg'];
  assert.ok(figure instanceof Uint8Array);
  assert.deepEqual([...figure], [...PNG]);
  assert.equal(await storage.getToken(), 'tok');
});

test('sync without a token or with the head already stored does nothing more', async () => {
  const gh = fakeGithub(baseFiles());
  const storage = createMemoryStorage();
  const none = await sync(storage, { fetch: gh.fetch });
  assert.deepEqual([none.ok, none.kind], [false, 'auth']);
  assert.equal(gh.calls.length, 0);

  const first = await sync(storage, { fetch: gh.fetch, token: 'tok' });
  assert.equal(first.ok, true);
  const calls = gh.calls.length;
  const again = await sync(storage, { fetch: gh.fetch, token: 'tok' });
  assert.deepEqual([again.ok, again.added, again.changed, again.removed, again.bytes], [true, 0, 0, 0, 0]);
  assert.equal(again.date, '2026-11-25T10:00:00Z');
  assert.equal(gh.calls.length, calls + 1); // the head only
});

test('incremental sync fetches only the changed and added files and drops the removed one', async () => {
  const gh = fakeGithub(baseFiles());
  const storage = createMemoryStorage();
  await sync(storage, { fetch: gh.fetch, token: 'tok' });
  const before = new Set(await storage.listBlobShas());

  gh.commit = 'c2';
  gh.date = '2026-11-26T08:30:00Z';
  gh.files['papers/2024_A_x/card.md'] = '---\nkey: A_2024\n---\nCard changed\n'; // changed
  delete gh.files['issues/one.md']; // removed
  gh.files['issues/two.md'] = '---\nstatus: open\n---\ntwo\n'; // added
  gh.files['INDEX.md'] = 'index changed\n'; // outside the Snapshot: no effect
  gh.calls.length = 0;

  const r = await sync(storage, { fetch: gh.fetch, token: 'tok' });
  assert.equal(r.ok, true);
  assert.equal(r.commit, 'c2');
  assert.equal(r.date, '2026-11-26T08:30:00Z');
  assert.deepEqual([r.added, r.changed, r.removed], [1, 1, 1]);
  assert.equal(gh.blobCalls(), 2);
  assert.equal(r.bytes, bytesOf(gh.files['papers/2024_A_x/card.md']).length + bytesOf(gh.files['issues/two.md']).length);

  const files = await createSnapshot(storage).files();
  assert.equal(files['papers/2024_A_x/card.md'], '---\nkey: A_2024\n---\nCard changed\n');
  assert.equal(files['issues/two.md'], '---\nstatus: open\n---\ntwo\n');
  assert.ok(!('issues/one.md' in files));
  assert.equal(files['AGENTS.md'], '# Rules\n');

  // The blobs the new manifest does not use (old card, removed issue) were collected.
  const used = new Set(Object.values(must(await storage.getManifest()).files));
  const after = await storage.listBlobShas();
  assert.deepEqual(new Set(after), used);
  assert.equal(after.length, before.size); // one out for one in, one removed, one added
  assert.ok(after.length > 0);
});

test('a file with the same content under two paths is fetched once', async () => {
  const gh = fakeGithub({ 'issues/a.md': 'same\n', 'issues/b.md': 'same\n' });
  const storage = createMemoryStorage();
  const r = await sync(storage, { fetch: gh.fetch, token: 'tok' });
  assert.equal(r.ok, true);
  assert.equal(gh.blobCalls(), 1);
  const files = await createSnapshot(storage).files();
  assert.deepEqual(files, { 'issues/a.md': 'same\n', 'issues/b.md': 'same\n' });
});

test('blob requests are limited to the concurrency given', async () => {
  const many: Record<string, Content> = {};
  for (let i = 0; i < 20; i++) many[`notes/n${String(i)}.md`] = `note ${String(i)}\n`;
  const gh = fakeGithub(many);
  let running = 0;
  let peak = 0;
  const inner = gh.fetch;
  const fetch: FetchFn = async (url, init) => {
    if (!url.includes('/git/blobs/')) return inner(url, init);
    running++;
    peak = Math.max(peak, running);
    await new Promise((r) => setTimeout(r, 2));
    running--;
    return inner(url, init);
  };
  const r = await sync(createMemoryStorage(), { fetch, token: 'tok', concurrency: 3 });
  assert.equal(r.ok, true);
  assert.ok(peak <= 3, `peak ${String(peak)}`);
  assert.ok(peak > 1, `peak ${String(peak)}`);
});

/** A storage and a repository synced at `c1`, then the repository moved to `c2` with changes. */
async function syncedThenChanged() {
  const gh = fakeGithub(baseFiles());
  const storage = createMemoryStorage();
  await sync(storage, { fetch: gh.fetch, token: 'tok' });
  const manifest = await storage.getManifest();
  const blobs = new Set(await storage.listBlobShas());
  const filesBefore = await createSnapshot(storage).files();
  gh.commit = 'c2';
  gh.files['papers/2024_A_x/card.md'] = 'changed card\n';
  gh.files['issues/new.md'] = 'new\n';
  delete gh.files['issues/one.md'];
  gh.calls.length = 0;
  return { gh, storage, manifest, blobs, filesBefore };
}

type Changed = Awaited<ReturnType<typeof syncedThenChanged>>;

/** The previous Snapshot is untouched: same manifest, same blobs, same files. */
async function assertPreviousKept({ storage, manifest, blobs, filesBefore }: Changed): Promise<void> {
  assert.deepEqual(await storage.getManifest(), manifest);
  assert.ok((await storage.listBlobShas()).length >= blobs.size);
  for (const sha of blobs) assert.notEqual(await storage.getBlob(sha), null);
  assert.deepEqual(await createSnapshot(storage).files(), filesBefore);
}

test('a network error in the middle of a sync keeps the previous Snapshot', async () => {
  const ctx = await syncedThenChanged();
  let blobs = 0;
  ctx.gh.fail = (url) => {
    if (url.includes('/git/blobs/') && ++blobs === 2) throw new TypeError('Failed to fetch');
    return null;
  };
  const r = await sync(ctx.storage, { fetch: ctx.gh.fetch, token: 'tok', concurrency: 1 });
  assert.deepEqual([r.ok, r.kind], [false, 'network']);
  assert.match(r.message as string, /connection/);
  await assertPreviousKept(ctx);

  // Retrying after the network is back succeeds and then collects the unused blobs.
  ctx.gh.fail = null;
  const again = await sync(ctx.storage, { fetch: ctx.gh.fetch, token: 'tok' });
  assert.equal(again.ok, true);
  assert.equal(again.commit, 'c2');
  const used = new Set(Object.values(must(await ctx.storage.getManifest()).files));
  assert.deepEqual(new Set(await ctx.storage.listBlobShas()), used);
});

test('a first sync that fails leaves no Snapshot', async () => {
  const gh = fakeGithub(baseFiles());
  gh.fail = (url) => (url.includes('/git/blobs/') ? json({ message: 'boom' }, { status: 500 }) : null);
  const storage = createMemoryStorage();
  const r = await sync(storage, { fetch: gh.fetch, token: 'tok' });
  assert.deepEqual([r.ok, r.kind], [false, 'unexpected']);
  assert.equal(await storage.getManifest(), null);
  assert.deepEqual(await createSnapshot(storage).files(), {});
});

test('a rate limit is classified and keeps the previous Snapshot', async () => {
  const ctx = await syncedThenChanged();
  ctx.gh.fail = (url) =>
    url.includes('/git/blobs/')
      ? json({ message: 'API rate limit exceeded' }, { status: 403, headers: { 'x-ratelimit-remaining': '0', 'x-ratelimit-reset': '1790000000' } })
      : null;
  const r = await sync(ctx.storage, { fetch: ctx.gh.fetch, token: 'tok' });
  assert.deepEqual([r.ok, r.kind], [false, 'rate_limit']);
  assert.match(r.message as string, /rate limit/i);
  await assertPreviousKept(ctx);

  ctx.gh.fail = () => json({ message: 'slow down' }, { status: 429 });
  const r2 = await sync(ctx.storage, { fetch: ctx.gh.fetch, token: 'tok' });
  assert.deepEqual([r2.ok, r2.kind], [false, 'rate_limit']);
});

test('a truncated tree is refused and keeps the previous Snapshot', async () => {
  const ctx = await syncedThenChanged();
  ctx.gh.truncated = true;
  const r = await sync(ctx.storage, { fetch: ctx.gh.fetch, token: 'tok' });
  assert.deepEqual([r.ok, r.kind], [false, 'unexpected']);
  assert.match(r.message as string, /short/);
  assert.equal(ctx.gh.blobCalls(), 0);
  await assertPreviousKept(ctx);
});

test('an auth failure (401, 403, 404) is classified and keeps the previous Snapshot', async () => {
  const ctx = await syncedThenChanged();

  // A wrong token: the fake answers 401 to every call.
  const bad = await sync(ctx.storage, { fetch: ctx.gh.fetch, token: 'revoked' });
  assert.deepEqual([bad.ok, bad.kind], [false, 'auth']);
  assert.match(bad.message as string, /sign in again/);
  await assertPreviousKept(ctx);

  for (const status of [403, 404]) {
    ctx.gh.fail = () => json({ message: 'nope' }, { status });
    const r = await sync(ctx.storage, { fetch: ctx.gh.fetch, token: 'tok' });
    assert.deepEqual([r.ok, r.kind], [false, 'auth'], String(status));
  }
  await assertPreviousKept(ctx);

  // The failure can also come after the head and the tree were read.
  ctx.gh.fail = (url) => (url.includes('/git/blobs/') ? json({ message: 'Bad credentials' }, { status: 401 }) : null);
  const late = await sync(ctx.storage, { fetch: ctx.gh.fetch, token: 'tok' });
  assert.deepEqual([late.ok, late.kind], [false, 'auth']);
  await assertPreviousKept(ctx);
});

test('a network failure on the first request is classified', async () => {
  const gh = fakeGithub(baseFiles());
  gh.fail = () => {
    throw new TypeError('Failed to fetch');
  };
  const storage = createMemoryStorage();
  const r = await sync(storage, { fetch: gh.fetch, token: 'tok' });
  assert.deepEqual([r.ok, r.kind], [false, 'network']);
});

test('a storage failure while switching keeps the previous Snapshot', async () => {
  const ctx = await syncedThenChanged();
  const putManifest = ctx.storage.putManifest;
  ctx.storage.putManifest = () => Promise.reject(Object.assign(new Error('full'), { name: 'QuotaExceededError' }));
  const r = await sync(ctx.storage, { fetch: ctx.gh.fetch, token: 'tok' });
  assert.deepEqual([r.ok, r.kind], [false, 'unexpected']);
  assert.match(r.message as string, /no room/);
  ctx.storage.putManifest = putManifest;
  await assertPreviousKept(ctx);
});

test('sign out clears the token, the manifest and every blob', async () => {
  const gh = fakeGithub(baseFiles());
  const storage = createMemoryStorage();
  await setToken(storage, 'tok');
  assert.equal((await sync(storage, { fetch: gh.fetch })).ok, true);
  assert.equal(await getToken(storage), 'tok');
  assert.ok((await storage.listBlobShas()).length > 0);

  await signOut(storage);
  assert.equal(await getToken(storage), null);
  assert.equal(await storage.getManifest(), null);
  assert.deepEqual(await storage.listBlobShas(), []);
  assert.deepEqual(await createSnapshot(storage).files(), {});

  // Signed out, a sync asks for a token and does not call GitHub.
  gh.calls.length = 0;
  const r = await sync(storage, { fetch: gh.fetch });
  assert.deepEqual([r.ok, r.kind], [false, 'auth']);
  assert.equal(gh.calls.length, 0);
});

test('an empty token is refused', async () => {
  await assert.rejects(setToken(createMemoryStorage(), '   '), /empty/);
});

// ---- correction pass 1 ----

/** The storage with every method but `readSnapshot` slowed down, to let tasks interleave. */
function slowStorage(inner: SnapshotStorage): SnapshotStorage {
  const slow =
    <A extends unknown[], R>(fn: (...args: A) => Promise<R>) =>
    async (...args: A): Promise<R> => {
      await new Promise((r) => setTimeout(r, 1));
      return fn(...args);
    };
  return {
    readSnapshot: inner.readSnapshot,
    getManifest: slow(inner.getManifest),
    putManifest: slow(inner.putManifest),
    getBlob: slow(inner.getBlob),
    putBlob: slow(inner.putBlob),
    deleteBlob: slow(inner.deleteBlob),
    listBlobShas: slow(inner.listBlobShas),
    getToken: slow(inner.getToken),
    putToken: slow(inner.putToken),
    deleteToken: slow(inner.deleteToken),
    clear: slow(inner.clear),
  };
}

test('files() reads the manifest and its blobs in one read', async () => {
  const gh = fakeGithub(baseFiles());
  const inner = createMemoryStorage();
  await sync(inner, { fetch: gh.fetch, token: 'tok' });
  let reads = 0;
  const storage: SnapshotStorage = {
    ...inner,
    readSnapshot: () => {
      reads++;
      return inner.readSnapshot();
    },
    getManifest: () => assert.fail('files() must not read the manifest on its own'),
    getBlob: () => assert.fail('files() must not read a blob on its own'),
  };
  const files = await createSnapshot(storage).files();
  assert.equal(reads, 1);
  assert.deepEqual(Object.keys(files).sort(), KEPT);
});

test('files() fails on a blob the manifest names but the storage lacks', async () => {
  const gh = fakeGithub(baseFiles());
  const storage = createMemoryStorage();
  await sync(storage, { fetch: gh.fetch, token: 'tok' });
  const manifest = must(await storage.getManifest());
  await storage.deleteBlob(manifest.files['papers/2024_A_x/card.md']);
  await assert.rejects(createSnapshot(storage).files(), /incomplete.*card\.md/);
});

test('a reader running while a sync switches and collects sees a complete old or new Snapshot', async () => {
  const gh = fakeGithub(baseFiles());
  const storage = slowStorage(createMemoryStorage());
  await sync(storage, { fetch: gh.fetch, token: 'tok' });
  const snap = createSnapshot(storage);
  const oldFiles = await snap.files();

  gh.commit = 'c2';
  gh.files['papers/2024_A_x/card.md'] = 'changed card\n';
  gh.files['issues/new.md'] = 'new\n';
  delete gh.files['issues/one.md'];
  gh.files['AGENTS.md'] = '# Rules 2\n';

  const progress = { finished: false };
  const syncing = sync(storage, { fetch: gh.fetch, token: 'tok' }).then((r) => {
    progress.finished = true;
    return r;
  });
  const reads: Promise<Record<string, Content>>[] = [];
  while (!progress.finished) {
    reads.push(snap.files());
    await new Promise((r) => setTimeout(r, 1));
  }
  assert.equal((await syncing).ok, true);
  const newFiles = await snap.files();
  assert.notDeepEqual(newFiles, oldFiles);
  assert.ok(reads.length > 3);
  for (const r of await Promise.all(reads)) {
    assert.ok(
      JSON.stringify(r) === JSON.stringify(oldFiles) || JSON.stringify(r) === JSON.stringify(newFiles),
      'a torn Snapshot',
    );
  }
});

test('a failure while collecting unused blobs does not fail a sync that switched', async () => {
  const ctx = await syncedThenChanged();
  const deleteBlob = ctx.storage.deleteBlob;
  ctx.storage.deleteBlob = () => Promise.reject(new Error('disk error'));
  const r = await sync(ctx.storage, { fetch: ctx.gh.fetch, token: 'tok' });
  assert.equal(r.ok, true);
  assert.equal(r.commit, 'c2');
  assert.equal(must(await ctx.storage.getManifest()).commit, 'c2');
  assert.equal((await createSnapshot(ctx.storage).files())['papers/2024_A_x/card.md'], 'changed card\n');

  // The leftovers are still stored; the next sync that switches collects them.
  const used = new Set(Object.values(must(await ctx.storage.getManifest()).files));
  assert.ok((await ctx.storage.listBlobShas()).some((sha) => !used.has(sha)));
  ctx.storage.deleteBlob = deleteBlob;
  ctx.gh.commit = 'c3';
  ctx.gh.files['issues/three.md'] = 'three\n';
  assert.equal((await sync(ctx.storage, { fetch: ctx.gh.fetch, token: 'tok' })).ok, true);
  const used3 = new Set(Object.values(must(await ctx.storage.getManifest()).files));
  assert.deepEqual(new Set(await ctx.storage.listBlobShas()), used3);
});

test('two syncs started together share one run', async () => {
  const gh = fakeGithub(baseFiles());
  const storage = createMemoryStorage();
  const [a, b] = await Promise.all([
    sync(storage, { fetch: gh.fetch, token: 'tok' }),
    sync(storage, { fetch: gh.fetch, token: 'tok' }),
  ]);
  assert.equal(a, b);
  assert.equal(a.ok, true);
  assert.equal(gh.calls.filter((c) => c.url.endsWith('/commits/main')).length, 1);
  assert.equal(gh.blobCalls(), KEPT.length);
  // Once it is over, a new sync runs again.
  const c = await sync(storage, { fetch: gh.fetch, token: 'tok' });
  assert.equal(c.upToDate, true);
});

test('sign out during a sync cancels it and nothing comes back', async () => {
  const gh = fakeGithub(baseFiles());
  let blobRequests = 0;
  const { gate, release } = deferred();
  const fetch: FetchFn = async (url, init) => {
    if (url.includes('/git/blobs/')) {
      blobRequests++;
      await gate;
    }
    return gh.fetch(url, init);
  };
  const storage = createMemoryStorage();
  await setToken(storage, 'tok');
  const syncing = sync(storage, { fetch, concurrency: 2 });
  while (blobRequests < 2) await new Promise((r) => setTimeout(r, 1));

  const signingOut = signOut(storage);
  // A sync asked for while signing out is refused.
  const refused = await sync(storage, { fetch, token: 'tok' });
  assert.deepEqual([refused.ok, refused.kind], [false, 'auth']);
  release();
  await signingOut;
  const r = await syncing;

  assert.equal(r.ok, false);
  assert.match(r.message as string, /cancelled/);
  assert.equal(await getToken(storage), null);
  assert.equal(await storage.getManifest(), null);
  assert.deepEqual(await storage.listBlobShas(), []);
  assert.equal(blobRequests, 2); // no new blob request once aborted

  // After the sign-out finished, a new sync runs again.
  const again = await sync(storage, { fetch: gh.fetch, token: 'tok' });
  assert.equal(again.ok, true);
});

test('the up-to-date shortcut refetches a blob that went missing', async () => {
  const gh = fakeGithub(baseFiles());
  const storage = createMemoryStorage();
  await sync(storage, { fetch: gh.fetch, token: 'tok' });
  const manifest = must(await storage.getManifest());
  const sha = manifest.files['papers/2024_A_x/card.md'];
  await storage.deleteBlob(sha);
  gh.calls.length = 0;
  const r = await sync(storage, { fetch: gh.fetch, token: 'tok' });
  assert.equal(r.ok, true);
  assert.equal(r.upToDate, false);
  assert.equal(gh.blobCalls(), 1);
  assert.equal(r.bytes, bytesOf(baseFiles()['papers/2024_A_x/card.md']).length);
  assert.notEqual(await storage.getBlob(sha), null);
  assert.equal((await createSnapshot(storage).files())['papers/2024_A_x/card.md'], baseFiles()['papers/2024_A_x/card.md']);
});

test('a connection dropped while reading the body is a network error; bad JSON is unexpected', async () => {
  const gh = fakeGithub(baseFiles());
  const dropped: FakeAnswer = {
    ok: true,
    status: 200,
    headers: new Headers(),
    json: () => Promise.reject(new TypeError('terminated')),
  };
  gh.fail = (url) => (url.includes('/git/blobs/') ? dropped : null);
  const r = await sync(createMemoryStorage(), { fetch: gh.fetch, token: 'tok' });
  assert.deepEqual([r.ok, r.kind], [false, 'network']);

  gh.fail = (url) => (url.includes('/git/trees/') ? new Response('<html>not json', { status: 200 }) : null);
  const r2 = await sync(createMemoryStorage(), { fetch: gh.fetch, token: 'tok' });
  assert.deepEqual([r2.ok, r2.kind], [false, 'unexpected']);
});

test('a retry-after header on a 403 or 429 is a rate limit', async () => {
  const gh = fakeGithub(baseFiles());
  for (const status of [403, 429]) {
    gh.fail = () => json({ message: 'secondary rate limit' }, { status, headers: { 'retry-after': '60' } });
    const r = await sync(createMemoryStorage(), { fetch: gh.fetch, token: 'tok' });
    assert.deepEqual([r.ok, r.kind], [false, 'rate_limit'], String(status));
  }
  // Without it, a plain 403 stays an auth failure.
  gh.fail = () => json({ message: 'forbidden' }, { status: 403 });
  const plain = await sync(createMemoryStorage(), { fetch: gh.fetch, token: 'tok' });
  assert.equal(plain.kind, 'auth');
});

test('a token that is not printable ASCII is refused', async () => {
  const storage = createMemoryStorage();
  for (const bad of ['gh p_abc', 'ghp_abc\ndef', 'ghp_é', 'ghp_“abc”', 'ghp_a\u0000b', 'ghp_​abc']) {
    await assert.rejects(setToken(storage, bad), /characters/, JSON.stringify(bad));
  }
  assert.equal(await getToken(storage), null);
  await setToken(storage, '\n  github_pat_11AAAA_bbb-CCC\t');
  assert.equal(await getToken(storage), 'github_pat_11AAAA_bbb-CCC');

  // A bad token handed to sync directly is an auth error, not a "network" one from fetch.
  const gh = fakeGithub(baseFiles());
  const r = await sync(createMemoryStorage(), { fetch: gh.fetch, token: 'ghp_é' });
  assert.deepEqual([r.ok, r.kind], [false, 'auth']);
  assert.equal(gh.calls.length, 0);
});

// Cross-tab lock (Web Locks): the installed app and a browser tab share the storage but not the
// per-storage sync state, so sync and sign out hold `navigator.locks` 'literarthur-snapshot'.

/** An exclusive, first-come-first-served lock manager standing in for `navigator.locks`. */
function stubLocks(): SnapshotLocks & { requests: { name: string; mode: string }[] } {
  const requests: { name: string; mode: string }[] = [];
  let tail: Promise<unknown> = Promise.resolve();
  return {
    requests,
    request<T>(name: string, options: { mode: 'exclusive' }, fn: () => Promise<T>): Promise<T> {
      requests.push({ name, mode: options.mode });
      const run = tail.then(() => fn());
      tail = run.catch(() => {});
      return run;
    },
  };
}

/** A second tab: another storage object over the same data (its own sync state). */
const otherTab = (storage: SnapshotStorage): SnapshotStorage => ({ ...storage });

const tick = () => new Promise((r) => setTimeout(r, 5));

test('a sign-out in another tab waits for the sync of this tab, and the Snapshot does not come back', async () => {
  const gh = fakeGithub(baseFiles());
  const { gate, release } = deferred();
  let blobRequests = 0;
  const fetch: FetchFn = async (url, init) => {
    if (url.includes('/git/blobs/')) {
      blobRequests++;
      await gate;
    }
    return gh.fetch(url, init);
  };
  const locks = stubLocks();
  const tab1 = createMemoryStorage();
  const tab2 = otherTab(tab1);
  await setToken(tab1, 'tok');

  const syncing = sync(tab1, { fetch, locks });
  while (blobRequests === 0) await tick();
  let signedOut = false;
  const signingOut = signOut(tab2, { locks }).then(() => (signedOut = true));
  await tick();
  assert.equal(signedOut, false, 'the sign-out must wait for the sync holding the lock');

  release();
  const r = await syncing;
  await signingOut;
  assert.equal(r.ok, true);
  assert.equal(await tab1.getManifest(), null);
  assert.equal(await tab1.getToken(), null);
  assert.deepEqual(await tab1.listBlobShas(), []);
  assert.deepEqual(
    locks.requests.map((q) => [q.name, q.mode]),
    [
      ['literarthur-snapshot', 'exclusive'],
      ['literarthur-snapshot', 'exclusive'],
    ],
  );
});

test('a sync waits for the lock held by another tab before it calls GitHub', async () => {
  const gh = fakeGithub(baseFiles());
  const locks = stubLocks();
  const storage = createMemoryStorage();
  await setToken(storage, 'tok');
  let release!: () => void;
  const held = locks.request('literarthur-snapshot', { mode: 'exclusive' }, () => new Promise<void>((r) => (release = r)));

  const syncing = sync(storage, { fetch: gh.fetch, locks });
  await tick();
  assert.equal(gh.calls.length, 0);
  release();
  await held;
  const r = await syncing;
  assert.equal(r.ok, true);
  assert.equal(must(await storage.getManifest()).commit, 'c1');
});

test('a sign-out in this tab cancels a sync still waiting for the lock', async () => {
  const gh = fakeGithub(baseFiles());
  const locks = stubLocks();
  const storage = createMemoryStorage();
  await setToken(storage, 'tok');
  let release!: () => void;
  const held = locks.request('literarthur-snapshot', { mode: 'exclusive' }, () => new Promise<void>((r) => (release = r)));

  const syncing = sync(storage, { fetch: gh.fetch, locks });
  const signingOut = signOut(storage, { locks });
  await tick();
  release();
  await held;
  const r = await syncing;
  await signingOut;
  assert.equal(r.ok, false);
  assert.match(r.message as string, /cancelled/);
  assert.equal(gh.calls.length, 0);
  assert.equal(await storage.getToken(), null);
});

test('sync never throws when the lock manager fails', async () => {
  const gh = fakeGithub(baseFiles());
  const storage = createMemoryStorage();
  const locks = {
    request() {
      throw new Error('locks unavailable');
    },
  };
  const r = await sync(storage, { fetch: gh.fetch, token: 'tok', locks });
  assert.deepEqual([r.ok, r.kind], [false, 'unexpected']);
  assert.match(r.message as string, /locks unavailable/);
  // the state was released: the next sync runs
  const again = await sync(storage, { fetch: gh.fetch, token: 'tok', locks: null });
  assert.equal(again.ok, true);
});
