// Tests of the Mobile Dashboard's `/api` (src/mobile/api/api.ts) on `tests/fixture` plus
// `test/fixture-extra`, the corpus of the golden JSON the Rust server wrote (see core.test.ts).
//
// The corpus goes through a real Snapshot (in-memory storage) and the service, so what is
// tested is what the service worker runs, minus the `Response` wrapper of sw.js.
//
// Run with `npm test` (node --test).

import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { dirname, join, relative, sep } from 'node:path';
import { test } from 'vitest';
import { fileURLToPath } from 'node:url';

import { assetPath, contentType, createService, isApiRequest, parseTarget, READ_ONLY_MESSAGE, respond, safeName } from '../src/mobile/api/index.js';
import type { ApiResponse, CoreLoader, ServiceState } from '../src/mobile/api/index.js';
import type { Detail as PaperDetail, Library, SearchResult } from '../src/generated/api.js';
import { parseU32, parseUsizeClamped } from '../src/mobile/api/text.js';
import { createMemoryStorage, createSnapshot } from '../src/mobile/snapshot/index.js';
import type { FileMap, Manifest, Snapshot } from '../src/mobile/snapshot/index.js';
import { loadWasmCore } from '../src/mobile/worker/wasm.js';

const here = dirname(fileURLToPath(import.meta.url));
const FIXTURE = join(here, '..', '..', '..', 'tests', 'fixture');
const EXTRA = join(here, 'fixture-extra');
const GOLDEN = join(here, 'golden');

const WASM = join(here, '..', 'src', 'generated', 'wasm', 'literarthur_wasm_bg.wasm');

/** The worker's core loader, with the module read from the build output (`npm run build:wasm`). */
const nodeCore: CoreLoader = (files) => {
  assert.ok(existsSync(WASM), `${WASM} is missing: run \`npm run build:wasm\` first`);
  return loadWasmCore(() => Promise.resolve(readFileSync(WASM)), files);
};

/** The service over a Snapshot, with the real wasm core. */
const serviceOf = (snapshot: Snapshot) => createService(snapshot, nodeCore);

const enc = new TextEncoder();
const dec = new TextDecoder();

function loadInto(map: Record<string, string>, dir: string, base = dir): Record<string, string> {
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) loadInto(map, p, base);
    else map[relative(base, p).split(sep).join('/')] = readFileSync(p, 'utf8');
  }
  return map;
}

const corpus = loadInto(loadInto({}, FIXTURE), EXTRA);

const FOLDER = '2098_Mathauthor_math_paper';
const JPEG = Uint8Array.from([0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, 0x4a, 0x46, 0x49, 0x46]);
const PNG = Uint8Array.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
const assets: FileMap = {
  [`papers/${FOLDER}/assets/img-0.jpeg`]: JPEG,
  [`papers/${FOLDER}/assets/img-1.jpg`]: JPEG,
  [`papers/${FOLDER}/assets/img-2.png`]: PNG,
  [`papers/${FOLDER}/assets/plot.svg`]: '<svg xmlns="http://www.w3.org/2000/svg"/>',
  [`papers/${FOLDER}/assets/references.bib`]: '@article{a, title={A}}\n',
  [`papers/${FOLDER}/assets/blob.bin`]: Uint8Array.from([1, 2, 3]),
};

/** A Snapshot of `files` (`{path: text|bytes}`) in a fresh in-memory storage. */
async function snapshotOf(files: FileMap, commit = 'c1', syncedAt = '2026-11-25T10:00:00Z') {
  const storage = createMemoryStorage();
  const manifest: Manifest = { commit, date: '2026-11-25T09:00:00Z', syncedAt, files: {} };
  for (const [path, v] of Object.entries(files)) {
    const sha = `sha:${path}`;
    manifest.files[path] = sha;
    await storage.putBlob(sha, typeof v === 'string' ? enc.encode(v) : v);
  }
  await storage.putManifest(manifest);
  return { storage, snapshot: createSnapshot(storage) };
}

/** The JSON body of an answer, typed by the caller (the shape is checked by the assertions that follow). */
// eslint-disable-next-line @typescript-eslint/no-unnecessary-type-parameters -- the caller names the shape it expects
const body = <T = Record<string, unknown>>(r: ApiResponse): T => JSON.parse(typeof r.body === 'string' ? r.body : dec.decode(r.body)) as T;

const plain = await snapshotOf(corpus);
const plainService = serviceOf(plain.snapshot);
const withAssets = serviceOf((await snapshotOf({ ...corpus, ...assets })).snapshot);

// ---- the read endpoints match the Rust server's golden JSON -------------------------------

/** A golden case: the request, and the status and body the Rust server answered. */
interface Golden {
  request: string;
  status: number;
  body: unknown;
}

const goldenFiles = readdirSync(GOLDEN).filter((n) => n.endsWith('.json')).sort();

test('there are golden cases to replay', () => {
  assert.ok(goldenFiles.length > 60, `${String(goldenFiles.length)} golden files`);
});

for (const name of goldenFiles) {
  test(`golden ${name.slice(0, -'.json'.length)}`, async () => {
    const g = JSON.parse(readFileSync(join(GOLDEN, name), 'utf8')) as Golden;
    const r = await plainService.handle('GET', g.request);
    assert.equal(r.status, g.status, `${g.request}: status`);
    assert.equal(r.headers['content-type'], 'application/json');
    assert.deepEqual(body(r), g.body, `${g.request}: body`);
  });
}

test('a golden request given as a full URL, with the origin, is answered the same', async () => {
  const g = JSON.parse(readFileSync(join(GOLDEN, 'papers.json'), 'utf8')) as Golden;
  const r = await plainService.handle('GET', `https://phone.example.ts.net${g.request}`);
  assert.deepEqual(body(r), g.body);
});

// ---- health -------------------------------------------------------------------------------

test('health names the mode, the commit and the sync time of the Snapshot', async () => {
  const r = await plainService.handle('GET', '/api/health');
  assert.equal(r.status, 200);
  assert.deepEqual(body(r), { status: 'ok', mode: 'mobile', commit: 'c1', synced_at: '2026-11-25T10:00:00Z' });
});

test('health with no Snapshot stored answers nulls, and the library is empty', async () => {
  const svc = serviceOf(createSnapshot(createMemoryStorage()));
  assert.deepEqual(body(await svc.handle('GET', '/api/health')), {
    status: 'ok',
    mode: 'mobile',
    commit: null,
    synced_at: null,
  });
  assert.deepEqual(body(await svc.handle('GET', '/api/papers')), { papers: [], errors: [] });
});

// ---- writes and launches are refused ------------------------------------------------------

const WRITES: [string, string][] = [
  ['PUT', `/api/papers/${FOLDER}/meta`],
  ['GET', `/api/papers/${FOLDER}/meta`],
  ['POST', `/api/papers/${FOLDER}/open`],
  ['POST', `/api/papers/${FOLDER}/pdfcraft`],
  ['POST', '/api/issues/example/ruling'],
  ['GET', '/api/issues/example/ruling'],
  ['PUT', '/api/tasks/selection'],
  ['POST', '/api/tasks/start'],
  ['GET', '/api/tasks/log'],
  ['POST', '/api/tasks'],
  ['GET', '/api/ingest/scan'],
  ['POST', '/api/ingest/upload'],
  ['POST', '/api/ingest/start'],
  ['GET', '/api/ingest/status'],
  ['PUT', '/api/settings'],
  ['GET', `/api/pdf/${FOLDER}`],
  ['GET', `/api/pdf/${FOLDER}?si=true`],
  ['POST', '/api/papers'],
  ['DELETE', `/api/papers/${FOLDER}`],
  // the Tags and Authors editors
  ['POST', '/api/tags'],
  ['PUT', '/api/tags/flash'],
  ['DELETE', '/api/tags/flash'],
  ['GET', '/api/tags/flash'],
  ['PUT', '/api/authors/Testauthor%20A.'],
  ['DELETE', '/api/authors/Unused%20Z.'],
  ['GET', '/api/authors/Testauthor%20A.'],
  ['POST', '/api/authors/fetch'],
  ['GET', '/api/authors/fetch'],
  ['POST', '/api/authors/accept'],
  ['POST', '/api/authors'],
];

for (const [method, target] of WRITES) {
  test(`read-only: ${method} ${target} is 403`, async () => {
    const r = await plainService.handle(method, target);
    assert.equal(r.status, 403);
    assert.equal(r.headers['content-type'], 'application/json');
    assert.deepEqual(body(r), { error: READ_ONLY_MESSAGE });
    assert.equal(READ_ONLY_MESSAGE, 'read-only on the Mobile Dashboard');
  });
}

test('the stubs: settings, tasks and viewers answer empty read-only values', async () => {
  const stubs: [string, string[]][] = [
    ['/api/settings', ['machine', 'file', 'settings', 'problems', 'default_pdfcraft']],
    ['/api/tasks', ['tasks', 'errors', 'selection']],
    ['/api/viewers', ['viewers', 'last']],
  ];
  for (const [target, keys] of stubs) {
    const r = await plainService.handle('GET', target);
    assert.equal(r.status, 200, target);
    assert.deepEqual(Object.keys(body(r)), keys, target);
  }
  assert.deepEqual(body<{ tasks: unknown[] }>(await plainService.handle('GET', '/api/tasks')).tasks, []);
  assert.deepEqual(body<{ viewers: unknown[] }>(await plainService.handle('GET', '/api/viewers')).viewers, []);
  assert.equal(body<{ settings: Record<string, unknown> }>(await plainService.handle('GET', '/api/settings')).settings.theme, undefined);
  assert.equal((await plainService.handle('POST', '/api/viewers')).status, 403);
});

// ---- tags, authors and citations ----------------------------------------------------------

/** The fields of an author of `/api/authors` these tests read. */
interface Author {
  name: string;
  full_name: string | null;
  orcid: string | null;
  used: boolean;
}

test('tags and authors come from the Snapshot root files, and are empty without them', async () => {
  const t = await plainService.handle('GET', '/api/tags');
  assert.equal(t.status, 200);
  assert.equal(t.headers['content-type'], 'application/json');
  const flash = body<{ tags: { name: string; description: string; cards: { key: string }[] }[] }>(t).tags.find((x) => x.name === 'flash');
  assert.ok(flash);
  assert.match(flash.description, /FLASH/);
  assert.ok(flash.cards.some((c) => c.key === 'Testauthor_2099'));
  const a = body<{ authors: Author[] }>(await plainService.handle('GET', '/api/authors'));
  assert.equal(a.authors.find((x) => x.name === 'Testauthor A.')?.orcid, '0000-0002-1825-0097');

  const dropped = ['tags.toml', 'authors.toml', 'library.bib'];
  const bare = Object.fromEntries(Object.entries(corpus).filter(([f]) => !dropped.includes(f)));
  const svc = serviceOf((await snapshotOf(bare)).snapshot);
  assert.deepEqual(body(await svc.handle('GET', '/api/tags')), { tags: [] });
  const names = body<{ authors: Author[] }>(await svc.handle('GET', '/api/authors')).authors;
  assert.ok(names.length > 0); // the card names stay
  assert.ok(names.every((x) => x.full_name === null && x.orcid === null && x.used));
});

test('a paper lists the papers of the base it cites and that cite it', async () => {
  const d = body<PaperDetail>(await plainService.handle('GET', '/api/papers/2099_Testauthor_synthetic_paper'));
  assert.ok(d.citations.cites.some((c) => c.key === 'Mathauthor_2098' && c.n === 1));
  assert.ok(d.citations.cites.every((c) => c.folder !== '2099_Testauthor_synthetic_paper')); // no self-citation
  const m = body<PaperDetail>(await plainService.handle('GET', `/api/papers/${FOLDER}`));
  assert.deepEqual(m.citations.cites, []);
  assert.ok(m.citations.cited_by.some((c) => c.key === 'Testauthor_2099'));
});

// ---- assets -------------------------------------------------------------------------------

test('assets: bytes and the content type of the extension', async () => {
  const get = (f: string) => withAssets.handle('GET', `/api/papers/${FOLDER}/assets/${f}`);
  const cases: [string, string, Uint8Array][] = [
    ['img-0.jpeg', 'image/jpeg', JPEG],
    ['img-1.jpg', 'image/jpeg', JPEG],
    ['img-2.png', 'image/png', PNG],
    ['plot.svg', 'image/svg+xml', enc.encode(assets[`papers/${FOLDER}/assets/plot.svg`] as string)],
    ['references.md', 'text/markdown', enc.encode(corpus[`papers/${FOLDER}/assets/references.md`])],
    ['references.bib', 'text/x-bibtex', enc.encode(assets[`papers/${FOLDER}/assets/references.bib`] as string)],
    ['blob.bin', 'application/octet-stream', Uint8Array.from([1, 2, 3])],
  ];
  for (const [file, type, bytes] of cases) {
    const r = await get(file);
    assert.equal(r.status, 200, file);
    assert.equal(r.headers['content-type'], type, file);
    assert.ok(r.body instanceof Uint8Array, `${file}: bytes`);
    assert.deepEqual(r.body, bytes, file);
  }
});

test('assets: a missing file, a missing paper, a path trick and a hidden file are 404', async () => {
  for (const target of [
    `/api/papers/${FOLDER}/assets/nope.png`,
    `/api/papers/nope/assets/img-0.jpeg`,
    `/api/papers/${FOLDER}/assets/%2e%2e`,
    `/api/papers/${FOLDER}/assets/..%2fcard.md`,
    `/api/papers/%2e%2e/assets/img-0.jpeg`,
    `/api/papers/${FOLDER}/assets/.hidden`,
    `/api/papers/${FOLDER}/assets/ocr.json`, // not in the Snapshot
  ]) {
    const r = await withAssets.handle('GET', target);
    assert.equal(r.status, 404, target);
    assert.deepEqual(body(r), { error: 'no such asset' }, target);
  }
});

test('assetPath: plain names only, and only files in the map', () => {
  const folder = '2099_Testauthor_synthetic_paper';
  const asset = Object.keys(corpus).find((k) => k.startsWith(`papers/${folder}/assets/`));
  assert.ok(asset, 'the fixture has an asset');
  const name = asset.slice(asset.lastIndexOf('/') + 1);
  assert.equal(assetPath(corpus, folder, name), asset);
  for (const bad of ['..', '../card.md', '..\\card.md', '.hidden', '', 'img-9.nope']) {
    assert.equal(assetPath(corpus, folder, bad), null, bad);
  }
  assert.equal(assetPath(corpus, '..', name), null);
});

test('safeName: a single plain path component', () => {
  assert.equal(safeName('2099_T_p'), true);
  for (const bad of ['', '.x', 'a/b', 'a\\b', 'C:x', 'a\u0007b']) assert.equal(safeName(bad), false, bad);
});

test('contentType: by extension, case-insensitive, octet-stream when unknown', () => {
  assert.equal(contentType('A.JPEG'), 'image/jpeg');
  assert.equal(contentType('x.svg'), 'image/svg+xml');
  assert.equal(contentType('noext'), 'application/octet-stream');
  assert.equal(contentType('.md'), 'text/markdown');
  assert.equal(contentType('constructor'), 'application/octet-stream');
});

// ---- routing details ----------------------------------------------------------------------

test('unknown routes are 404 JSON; the query is checked as the server does', async () => {
  for (const target of ['/api/nope', '/api/papers/a/b/c/d', '/api/health/x', '/api']) {
    const r = await plainService.handle('GET', target);
    assert.equal(r.status, 404, target);
    assert.equal(typeof body<{ error: unknown }>(r).error, 'string');
  }
  for (const target of [
    `/api/papers/${FOLDER}/page`, // page is required
    `/api/papers/${FOLDER}/page?page=x`,
    `/api/papers/${FOLDER}/page?page=-1`,
    `/api/papers/${FOLDER}/page?page=1&page=2`,
    `/api/papers/${FOLDER}/page?page=1&si=yes`,
    `/api/papers/${FOLDER}/text?si=1`,
    '/api/search?limit=abc',
  ]) {
    const r = await plainService.handle('GET', target);
    assert.equal(r.status, 400, target);
    assert.match(body<{ error: string }>(r).error, /^Failed to deserialize query string/);
  }
  // unknown parameters are ignored; `+` is a space and `%20` too
  const a = body<SearchResult>(await plainService.handle('GET', '/api/search?q=2+%C2%B5m&other=1'));
  const b = body<SearchResult>(await plainService.handle('GET', '/api/search?q=2%20%C2%B5m'));
  assert.deepEqual(a.hits, b.hits);
  assert.ok(a.total > 0);
});

test('search: the limit is capped at 500 and the default is 50', async () => {
  const dflt = body<SearchResult>(await plainService.handle('GET', '/api/search?q=a'));
  assert.ok(dflt.hits.length <= 50);
  const big = body<SearchResult>(await plainService.handle('GET', '/api/search?q=a&limit=100000'));
  assert.ok(big.hits.length <= 500);
  assert.equal(body<SearchResult>(await plainService.handle('GET', '/api/search?q=a&limit=0')).hits.length, 0);
});

test('HEAD is a read; the method name is case-insensitive', async () => {
  assert.equal((await plainService.handle('HEAD', '/api/papers')).status, 200);
  assert.equal((await plainService.handle('get', '/api/papers')).status, 200);
});

test('parseTarget and isApiRequest', () => {
  assert.deepEqual(parseTarget('/api/a%20b/c?x=1&y=a+b&z'), {
    segments: ['api', 'a b', 'c'],
    query: [
      ['x', '1'],
      ['y', 'a b'],
      ['z', ''],
    ],
  });
  assert.deepEqual(parseTarget('https://h.ts.net:8443/api/x#frag').segments, ['api', 'x']);
  assert.deepEqual(parseTarget('/api/%2e%2e').segments, ['api', '..']); // not collapsed
  assert.deepEqual(parseTarget('/api/%E0%A4%A').segments, ['api', '%E0%A4%A']); // a bad escape is kept
  assert.equal(isApiRequest('/api/papers'), true);
  assert.equal(isApiRequest('https://x/api/health'), true);
  assert.equal(isApiRequest('/index.html'), false);
  assert.equal(isApiRequest('/apiary/x'), false);
  assert.equal(isApiRequest('/api'), false);
});

test('parseUsizeClamped follows str::parse::<usize>, clamped to u32', () => {
  assert.equal(parseUsizeClamped('42'), 42);
  assert.equal(parseUsizeClamped('+7'), 7);
  assert.equal(parseUsizeClamped('4294967296'), 4294967295);
  assert.equal(parseUsizeClamped('18446744073709551615'), 4294967295);
  for (const bad of ['18446744073709551616', '-1', '', 'NaN', '1.5', ' 1']) assert.equal(parseUsizeClamped(bad), null, bad);
});

test('parseU32 follows str::parse::<u32>', () => {
  assert.equal(parseU32('42'), 42);
  assert.equal(parseU32('+7'), 7);
  assert.equal(parseU32('-1'), null);
  assert.equal(parseU32(''), null);
  assert.equal(parseU32('4294967296'), null);
  assert.equal(parseU32('4294967295'), 4294967295);
  assert.equal(parseU32('1 2'), null);
  assert.equal(parseU32('NaN'), null);
});

// ---- the service: lazy load, rebuild on a new commit --------------------------------------

/** A snapshot wrapper that counts the loads. */
function counted(snapshot: Snapshot) {
  const calls = { files: 0, manifest: 0 };
  return {
    calls,
    manifest: () => {
      calls.manifest++;
      return snapshot.manifest();
    },
    files: () => {
      calls.files++;
      return snapshot.files();
    },
  };
}

test('service: nothing is read before the first request, then once for many', async () => {
  const { snapshot } = await snapshotOf(corpus);
  const c = counted(snapshot);
  const svc = serviceOf(c);
  assert.equal(c.calls.files, 0);
  await Promise.all([svc.handle('GET', '/api/papers'), svc.handle('GET', '/api/issues'), svc.handle('GET', '/api/health')]);
  await svc.handle('GET', '/api/search?q=mylar');
  assert.equal(c.calls.files, 1);
});

/** The body of `/api/health`. */
interface Health {
  commit: string | null;
  synced_at: string | null;
}

test('service: refresh rebuilds when the commit changes, and only then', async () => {
  const { storage, snapshot } = await snapshotOf(corpus, 'c1');
  const c = counted(snapshot);
  const svc = serviceOf(c);
  const before = body<Library>(await svc.handle('GET', '/api/papers'));
  assert.equal(body<Health>(await svc.handle('GET', '/api/health')).commit, 'c1');

  assert.equal(await svc.refresh(), false); // same commit
  assert.equal(c.calls.files, 1);

  // a Sync switches to commit c2 with one more paper
  const card = corpus['papers/2099_Testauthor_synthetic_paper/card.md'];
  const next = ((await storage.getManifest()) as Manifest).files;
  const extra = { 'papers/2100_New_paper/card.md': card.replace('2099', '2100') };
  for (const [p, t] of Object.entries(extra)) {
    await storage.putBlob(`sha:${p}`, enc.encode(t));
    next[p] = `sha:${p}`;
  }
  await storage.putManifest({ commit: 'c2', date: 'd', syncedAt: '2026-11-25T12:00:00Z', files: next });

  // before the message the worker still answers from c1 (its memory) ...
  assert.equal(body<Health>(await svc.handle('GET', '/api/health')).commit, 'c1');
  assert.equal(await svc.refresh(), true); // ... the message from the page rebuilds
  assert.equal(c.calls.files, 2);
  const health = body<Health>(await svc.handle('GET', '/api/health'));
  assert.deepEqual([health.commit, health.synced_at], ['c2', '2026-11-25T12:00:00Z']);
  const after = body<Library>(await svc.handle('GET', '/api/papers'));
  assert.equal(after.papers.length, before.papers.length + 1);
  assert.equal(await svc.refresh(), false);
});

test('service: a sign out (the Snapshot cleared) empties the answers on refresh', async () => {
  const { storage, snapshot } = await snapshotOf(corpus);
  const svc = serviceOf(snapshot);
  assert.ok(body<Library>(await svc.handle('GET', '/api/papers')).papers.length > 0);
  await storage.clear();
  assert.equal(await svc.refresh(), true);
  assert.deepEqual(body(await svc.handle('GET', '/api/papers')), { papers: [], errors: [] });
  assert.equal(body<Health>(await svc.handle('GET', '/api/health')).commit, null);
});

test('service: an incomplete Snapshot is a 503, and it recovers when the storage is complete', async () => {
  const { storage, snapshot } = await snapshotOf(corpus);
  const path = 'papers/2099_Testauthor_synthetic_paper/card.md';
  const sha = ((await storage.getManifest()) as Manifest).files[path];
  const blob = (await storage.getBlob(sha)) as Uint8Array<ArrayBuffer>;
  await storage.deleteBlob(sha);
  const svc = serviceOf(snapshot);
  const r = await svc.handle('GET', '/api/papers');
  assert.equal(r.status, 503);
  assert.match(body<{ error: string }>(r).error, /Snapshot/);
  await storage.putBlob(sha, blob);
  assert.equal((await svc.handle('GET', '/api/papers')).status, 200);
});

test('service: a request that arrives during a load waits for it', async () => {
  const { snapshot } = await snapshotOf(corpus);
  let release!: () => void;
  const gate = new Promise<void>((r) => (release = r));
  const slow: Snapshot = {
    manifest: () => snapshot.manifest(),
    files: async () => {
      await gate;
      return snapshot.files();
    },
  };
  const svc = serviceOf(slow);
  const pending = svc.handle('GET', '/api/health');
  const refreshing = svc.refresh();
  release();
  assert.equal((await pending).status, 200);
  await refreshing;
});

// ---- the wasm core behind papers, issues, tags and authors ---------------------------------

/** A core loader that counts its builds and the cores freed, answering fixed tags and authors. */
function countingLoader() {
  const calls = { built: 0, freed: 0 };
  const loader: CoreLoader = (files) => {
    calls.built++;
    const n = Object.keys(files).length;
    return Promise.resolve({
      papers: () => ({ papers: [], errors: [] }),
      paper: () => undefined,
      page: () => undefined,
      text: () => undefined,
      issues: () => ({ issues: [], errors: [] }),
      issue: () => undefined,
      search: () => ({ query: '', total: 0, indexed_files: 0, hits: [] }),
      tags: () => ({ tags: [{ name: `n${String(n)}`, description: '', count: 0, cards: [] }] }),
      authors: () => ({ authors: [] }),
      free: () => {
        calls.freed++;
      },
    });
  };
  return { calls, loader };
}

test('core: one wasm core per Snapshot, built at the first core request only', async () => {
  const { storage, snapshot } = await snapshotOf(corpus, 'c1');
  const { calls, loader } = countingLoader();
  const svc = createService(snapshot, loader);
  await svc.handle('GET', '/api/health');
  await svc.handle('GET', '/api/search?limit=-1'); // a 400 before the core is needed
  await svc.handle('GET', `/api/papers/${FOLDER}/assets/img-0.jpeg`);
  await svc.handle('GET', `/api/papers/${FOLDER}/page?page=x`); // a 400 before the core is needed
  await svc.handle('GET', `/api/papers/${FOLDER}/meta`);
  await svc.handle('GET', '/api/issues/example/ruling');
  assert.equal(calls.built, 0); // the health and asset routes, the refusals and the bad queries do not build it
  await Promise.all([svc.handle('GET', '/api/tags'), svc.handle('GET', '/api/authors'), svc.handle('GET', '/api/tags')]);
  await svc.handle('GET', '/api/tags');
  assert.equal(calls.built, 1);
  assert.equal(await svc.refresh(), false); // same commit: the core stays
  assert.deepEqual([calls.built, calls.freed], [1, 0]);

  const next = ((await storage.getManifest()) as Manifest).files;
  await storage.putBlob('sha:new', enc.encode('x'));
  next['notes/new.md'] = 'sha:new';
  await storage.putManifest({ commit: 'c2', date: 'd', syncedAt: '2026-11-25T12:00:00Z', files: next });
  assert.equal(await svc.refresh(), true);
  assert.deepEqual([calls.built, calls.freed], [1, 1]); // the old core is freed at the swap
  const r = await svc.handle('GET', '/api/tags');
  assert.deepEqual([calls.built, calls.freed], [2, 1]);
  assert.equal(body<{ tags: { name: string }[] }>(r).tags[0].name, `n${String(Object.keys(next).length)}`); // built from the new files
});

test('core: a Sync during the build of a core frees it and answers from the new Snapshot', async () => {
  const { storage, snapshot } = await snapshotOf(corpus, 'c1');
  let release!: () => void;
  const gate = new Promise<void>((r) => (release = r));
  const { calls, loader } = countingLoader();
  const svc = createService(snapshot, async (files) => {
    await gate;
    return loader(files);
  });
  const pending = svc.handle('GET', '/api/tags');
  await svc.handle('GET', '/api/health'); // loads the state
  const next = ((await storage.getManifest()) as Manifest).files;
  await storage.putBlob('sha:new', enc.encode('x'));
  next['notes/new.md'] = 'sha:new';
  await storage.putManifest({ commit: 'c2', date: 'd', syncedAt: '2026-11-25T12:00:00Z', files: next });
  assert.equal(await svc.refresh(), true);
  release();
  const r = await pending;
  assert.equal(r.status, 200);
  assert.equal(body<{ tags: { name: string }[] }>(r).tags[0].name, `n${String(Object.keys(next).length)}`);
  assert.equal(calls.built, 2);
  assert.equal(calls.freed, 1); // the stale one
});

test('core: when the wasm cannot be loaded the core routes answer 503 and the other routes work; the next request retries', async () => {
  const { snapshot } = await snapshotOf(corpus);
  let fail = true;
  const svc = createService(snapshot, (files) => (fail ? Promise.reject(new Error('core.wasm is not in the shell cache')) : nodeCore(files)));
  const routes = [
    '/api/tags',
    '/api/authors',
    '/api/papers',
    `/api/papers/${FOLDER}`,
    `/api/papers/${FOLDER}/page?page=1`,
    `/api/papers/${FOLDER}/text?si=true`,
    '/api/issues',
    '/api/issues/example',
    '/api/search?q=a',
  ];
  for (const route of routes) {
    const r = await svc.handle('GET', route);
    assert.equal(r.status, 503, route);
    assert.equal(r.headers['content-type'], 'application/json');
    assert.match(body<{ error: string }>(r).error, /read core \(wasm\) cannot be loaded: core\.wasm is not in the shell cache/);
  }
  assert.equal((await svc.handle('GET', '/api/health')).status, 200);
  assert.equal((await svc.handle('GET', `/api/papers/${FOLDER}/assets/nope.png`)).status, 404);
  assert.equal((await svc.handle('GET', '/api/tags/flash')).status, 403); // refused before the core is needed
  assert.equal((await svc.handle('GET', `/api/papers/${FOLDER}/page?page=x`)).status, 400); // a bad query too
  assert.equal((await svc.handle('GET', '/api/search?limit=-1')).status, 400);
  fail = false;
  assert.equal((await svc.handle('GET', '/api/tags')).status, 200);
  assert.equal((await svc.handle('GET', '/api/papers')).status, 200);
});

test('core: respond with no core loaded answers 503, and a throwing core call answers 500', () => {
  const state: ServiceState = { files: {}, manifest: null, core: null };
  for (const route of ['/api/tags', '/api/papers', `/api/papers/${FOLDER}`, '/api/issues/x']) assert.equal(respond(state, 'GET', route).status, 503, route);
  state.core = {
    papers: () => {
      throw new Error('boom');
    },
    paper: () => undefined,
    page: () => undefined,
    text: () => undefined,
    issues: () => ({ issues: [], errors: [] }),
    issue: () => undefined,
    search: () => ({ query: '', total: 0, indexed_files: 0, hits: [] }),
    tags: () => {
      throw new Error('boom');
    },
    authors: () => ({ authors: [] }),
    free: () => {},
  };
  for (const route of ['/api/tags', '/api/papers']) {
    const r = respond(state, 'GET', route);
    assert.equal(r.status, 500, route);
    assert.match(body<{ error: string }>(r).error, /boom/);
  }
  // an unreadable card is a 422 with its `{error}`; a missing paper, page, text and issue are 404 with the server's messages
  state.core.paper = () => ({ error: 'cannot read the card: x' });
  assert.equal(respond(state, 'GET', `/api/papers/${FOLDER}`).status, 422);
  const missing: [string, string][] = [
    [`/api/papers/${FOLDER}`, 'no such paper'],
    [`/api/papers/${FOLDER}/page?page=7`, 'no text for page 7'],
    [`/api/papers/${FOLDER}/text`, 'no such text'],
    ['/api/issues/x', 'no such issue'],
  ];
  state.core.paper = () => undefined;
  for (const [route, message] of missing) {
    const r = respond(state, 'GET', route);
    assert.equal(r.status, 404, route);
    assert.deepEqual(body(r), { error: message }, route);
  }
});

test('core: u32 page numbers reach the core as the server parses them, and a bad one never does', async () => {
  const seen: number[] = [];
  const state: ServiceState = { files: {}, manifest: null, core: null };
  state.core = {
    papers: () => ({ papers: [], errors: [] }),
    paper: () => undefined,
    page: (_f, _si, page) => {
      seen.push(page);
      return undefined;
    },
    text: () => undefined,
    issues: () => ({ issues: [], errors: [] }),
    issue: () => undefined,
    search: () => ({ query: '', total: 0, indexed_files: 0, hits: [] }),
    tags: () => ({ tags: [] }),
    authors: () => ({ authors: [] }),
    free: () => {},
  };
  for (const page of ['0', '%2B7', '4294967295']) respond(state, 'GET', `/api/papers/${FOLDER}/page?page=${page}`);
  for (const page of ['-1', '4294967296', 'NaN', '1.5', '']) {
    assert.equal(respond(state, 'GET', `/api/papers/${FOLDER}/page?page=${page}`).status, 400, page);
  }
  assert.deepEqual(seen, [0, 7, 4294967295]);
  // the real core: the largest u32 is a 404 like any page past the end, not a trap
  const real = await plainService.handle('GET', `/api/papers/${FOLDER}/page?page=4294967295`);
  assert.equal(real.status, 404);
  assert.deepEqual(body(real), { error: 'no text for page 4294967295' });
});

test('search: q and limit reach the core as the server reads them (u32, no coercion of -1 or NaN)', async () => {
  const seen: [string, number | undefined][] = [];
  const state: ServiceState = { files: {}, manifest: null, core: null };
  state.core = {
    papers: () => ({ papers: [], errors: [] }),
    paper: () => undefined,
    page: () => undefined,
    text: () => undefined,
    issues: () => ({ issues: [], errors: [] }),
    issue: () => undefined,
    search: (q, limit) => {
      seen.push([q, limit ?? undefined]);
      return { query: q, total: 0, indexed_files: 0, hits: [] };
    },
    tags: () => ({ tags: [] }),
    authors: () => ({ authors: [] }),
    free: () => {},
  };
  for (const t of ['', '?q=', '?q=a+b%20c&limit=0', '?limit=%2B7', '?q=x&limit=4294967295', '?q=y&limit=18446744073709551615', '?other=1']) respond(state, 'GET', `/api/search${t}`);
  for (const limit of ['-1', '18446744073709551616', 'NaN', 'abc', '1.5', '']) {
    const r = respond(state, 'GET', `/api/search?q=a&limit=${limit}`);
    assert.equal(r.status, 400, limit);
    assert.match(body<{ error: string }>(r).error, /^Failed to deserialize query string/);
  }
  assert.equal(respond(state, 'GET', '/api/search?q=a&q=b').status, 400); // a repeated field
  assert.deepEqual(seen, [
    ['', undefined],
    ['', undefined],
    ['a b c', 0],
    ['', 7],
    ['x', 4294967295],
    ['y', 4294967295], // above u32: valid for the server's usize, clamped
    ['', undefined],
  ]);
  // the real core: the largest u32 is capped at 500 like the server, 0 gives no hit but the same total
  const big = body<SearchResult>(await plainService.handle('GET', '/api/search?q=a&limit=4294967295'));
  const none = body<SearchResult>(await plainService.handle('GET', '/api/search?q=a&limit=0'));
  assert.ok(big.hits.length > 0 && big.hits.length <= 500);
  assert.deepEqual([none.hits.length, none.total], [0, big.total]);
  assert.deepEqual(body<SearchResult>(await plainService.handle('GET', '/api/search')).hits, []); // an empty query finds nothing
});

test('search: the index lives with the Core of a Snapshot, is kept across queries and rebuilt on snapshot-changed', async () => {
  const { storage, snapshot } = await snapshotOf({ 'notes/a.md': 'one zebra' }, 'c1');
  const svc = serviceOf(snapshot);
  const total = async (q: string) => body<SearchResult>(await svc.handle('GET', `/api/search?q=${q}`)).total;
  assert.equal(await total('zebra'), 1);
  assert.equal(await total('zebra'), 1); // the same Core answers the next query
  // a Sync adds a note: the page posts snapshot-changed, which is `refresh()`
  const next = ((await storage.getManifest()) as Manifest).files;
  await storage.putBlob('sha:b', enc.encode('two zebras'));
  next['notes/b.md'] = 'sha:b';
  await storage.putManifest({ commit: 'c2', date: 'd', syncedAt: '2026-11-25T12:00:00Z', files: next });
  assert.equal(await total('zebra'), 1); // before the message the worker still answers from c1
  assert.equal(await svc.refresh(), true);
  assert.equal(await total('zebra'), 2);
});
