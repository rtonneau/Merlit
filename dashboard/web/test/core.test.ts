// The golden JSON replayed against the wasm read core (crates/wasm).
//
// `golden/<case>.json` holds `{request, status, body}` for one request, written by the real router
// on `tests/fixture` plus `test/fixture-extra` (dashboard/src/golden.rs). Here the same corpus is
// loaded into a file map, the wasm `Core` is built from it as the service worker builds it
// (worker/wasm.ts `coreFromFiles`), and every case must give the server's body, and `undefined`
// where the server answered 404. api.test.ts replays the same cases through the service.
//
// Needs `npm run build:wasm` first: the glue and the module are generated, not committed.

import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { dirname, join, relative, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterAll, beforeAll, test } from 'vitest';

import type { FileMap } from '../src/mobile/snapshot/index.js';
import { Core, coreFromFiles, loadCore } from '../src/mobile/worker/wasm.js';

const here = dirname(fileURLToPath(import.meta.url));
const FIXTURE = join(here, '..', '..', '..', 'tests', 'fixture');
const EXTRA = join(here, 'fixture-extra');
const GOLDEN = join(here, 'golden');
const WASM = join(here, '..', 'src', 'generated', 'wasm', 'literarthur_wasm_bg.wasm');

/** Every file under `dir` into `map` as `{posix relative path: utf-8 text}` (the Snapshot's text files). */
function loadInto(map: FileMap, dir: string, base = dir): FileMap {
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) loadInto(map, p, base);
    else map[relative(base, p).split(sep).join('/')] = readFileSync(p, 'utf8');
  }
  return map;
}

/** tests/fixture with test/fixture-extra laid over it: the corpus the goldens were made on. */
const files = loadInto(loadInto({}, FIXTURE), EXTRA);

let core: Core;

beforeAll(async () => {
  assert.ok(existsSync(WASM), `${WASM} is missing: run \`npm run build:wasm\` first`);
  await loadCore(() => Promise.resolve(readFileSync(WASM)));
  core = coreFromFiles(files);
});

afterAll(() => {
  core.free();
});

/** A request split as the server reads it: path segments and query parameters, percent-decoded. */
function parse(request: string): { s: string[]; params: Map<string, string> } {
  const q = request.indexOf('?');
  const path = q < 0 ? request : request.slice(0, q);
  const params = new Map<string, string>();
  if (q >= 0) {
    for (const pair of request.slice(q + 1).split('&')) {
      if (pair === '') continue;
      const eq = pair.indexOf('=');
      const k = eq < 0 ? pair : pair.slice(0, eq);
      const v = eq < 0 ? '' : pair.slice(eq + 1);
      params.set(decodeURIComponent(k.replace(/\+/g, ' ')), decodeURIComponent(v.replace(/\+/g, ' ')));
    }
  }
  return { s: path.split('/').slice(1).map(decodeURIComponent), params };
}

interface Answer {
  status: number;
  body: unknown;
}

/** 404 when the core found nothing; 422 for an `{error}` body of a paper; else 200. */
function answer(body: unknown, unreadable = false): Answer {
  if (body === undefined || body === null) return { status: 404, body: undefined };
  return { status: unreadable ? 422 : 200, body };
}

const isError = (body: unknown): boolean => typeof body === 'object' && body !== null && 'error' in body;

/** One read request answered by the wasm core. */
function route(request: string): Answer {
  const { s, params } = parse(request);
  const si = params.get('si') === 'true';
  const folder = s[2] ?? '';
  if (s[0] !== 'api') return answer(undefined);
  if (s[1] === 'papers' && s.length === 2) return answer(core.papers());
  if (s[1] === 'papers' && s.length === 3) {
    const paper = core.paper(folder);
    return answer(paper, isError(paper));
  }
  if (s[1] === 'papers' && s.length === 4 && s[3] === 'page') return answer(core.page(folder, si, Number(params.get('page'))));
  if (s[1] === 'papers' && s.length === 4 && s[3] === 'text') return answer(core.text(folder, si));
  if (s[1] === 'search' && s.length === 2) {
    const limit = params.has('limit') ? Number(params.get('limit')) : undefined;
    return answer(core.search(params.get('q') ?? '', limit));
  }
  if (s[1] === 'tags' && s.length === 2) return answer(core.tags());
  if (s[1] === 'authors' && s.length === 2) return answer(core.authors());
  if (s[1] === 'issues' && s.length === 2) return answer(core.issues());
  if (s[1] === 'issues' && s.length === 3) return answer(core.issue(folder));
  return answer(undefined);
}

interface Golden {
  request: string;
  status: number;
  body: unknown;
}

const goldenFiles = readdirSync(GOLDEN)
  .filter((n) => n.endsWith('.json'))
  .sort();

test('there are golden files, with hits, misses and errors among them', () => {
  assert.ok(goldenFiles.length > 60, `${String(goldenFiles.length)} golden files`);
  const statuses = new Set(goldenFiles.map((n) => (JSON.parse(readFileSync(join(GOLDEN, n), 'utf8')) as Golden).status));
  for (const st of [200, 404, 422]) assert.ok(statuses.has(st), `no golden case with status ${String(st)}`);
});

for (const name of goldenFiles) {
  test(`golden ${name.slice(0, -'.json'.length)}`, () => {
    const g = JSON.parse(readFileSync(join(GOLDEN, name), 'utf8')) as Golden;
    const got = route(g.request);
    assert.equal(got.status, g.status, `${g.request}: status`);
    assert.deepEqual(got.body, g.status === 404 ? undefined : g.body, `${g.request}: body`);
  });
}

test('search: whitespace and case are ignored, a micro sign equals Greek mu (from the JS core tests)', () => {
  const total = (q: string): number => core.search(q).total;
  assert.ok(total('2 µm') > 0);
  assert.equal(total('2µm'), total('2 µm'));
  assert.equal(total('2 μm'), total('2 µm'));
  assert.equal(total('MYLAR'), total('mylar'));
  assert.equal(total('   '), 0);
});

test('search: the offset of a hit is a UTF-8 byte offset (from the JS core tests)', () => {
  const hit = core.search('zebra').hits[0];
  const note = files[hit.file];
  assert.equal(typeof note, 'string');
  const start = (note as string).indexOf('zebra');
  assert.ok(start > 0);
  assert.equal(hit.offset, Buffer.byteLength((note as string).slice(0, start), 'utf8'));
  assert.notEqual(hit.offset, start); // the note has two-byte and four-byte characters before it
});

test('the wasm core matches paths exactly, case included', () => {
  const folder = '2099_Testauthor_synthetic_paper';
  assert.notEqual(core.paper(folder), undefined);
  assert.equal(core.paper(folder.toUpperCase()), undefined);
});

test('inserting a file rebuilds the search index at the next search', () => {
  const c = coreFromFiles({ 'notes/a.md': 'one zebra' });
  try {
    assert.equal(c.search('zebra').total, 1);
    c.insertText('notes/b.md', 'two zebras');
    assert.equal(c.search('zebra').total, 2);
    c.insertBytes('papers/x/assets/img-0.jpeg', new Uint8Array([0xff, 0xd8]));
    assert.equal(c.papers().papers.length, 0);
  } finally {
    c.free();
  }
});

test('coreFromFiles keeps the path of a binary file but not its bytes', () => {
  const c = coreFromFiles({
    'papers/2099_A/card.md': '---\nkey: A_2099\ntitle: Alpha\n---\n',
    'papers/2099_A/assets/img-0.jpeg': new Uint8Array([0xff, 0xd8, 0xff, 0xe0]),
  });
  try {
    assert.equal(c.papers().papers.length, 1);
  } finally {
    c.free();
  }
});

/** The tags of a tags.toml text (`[name, description]`), through the wasm core. */
function tagsOf(toml: string): [string, string][] {
  const c = coreFromFiles({ 'tags.toml': toml });
  try {
    return c.tags().tags.map((t) => [t.name, t.description]);
  } finally {
    c.free();
  }
}

test('tags.toml as the toml crate reads it, a malformed one gives no tags (from the JS core tests)', () => {
  assert.deepEqual(tagsOf('\ufeff[tags]\na = "x"\n'), [['a', 'x']]); // a BOM is skipped
  assert.deepEqual(tagsOf("tags = {\n  a = \"x\", # c\n  b = 'y',\n}\n"), [['a', 'x'], ['b', 'y']]); // TOML 1.1 inline table
  assert.deepEqual(tagsOf('[tags]\na = "\\e\\x41 \\u00e9"\n'), [['a', '\x1bA é']]); // TOML 1.1 escapes
  assert.deepEqual(tagsOf('[tags]\nb = "1"\nBad_Name = "x"\na = "2"\n'), [['b', '1'], ['a', '2']]); // file order, kebab-case only
  for (const bad of ['[tags]\na = "x"\na = "y"\n', '[tags]\na = 2023-02-29\n', 'tags = "not a table"\n']) {
    assert.deepEqual(tagsOf(bad), [], JSON.stringify(bad));
  }
  assert.deepEqual(tagsOf(''), []);
});

test('authors: a tie in full-name length takes the first, an empty authors.toml entry is dropped, a malformed file adds no details', () => {
  const base: FileMap = {
    'library.bib': '@article{K4, author={Tie, Bbb}}\n@article{K5, author={Tie, Aaa}}\n@article{K6, author={Tie, Ccccc}}\n',
    'papers/a/card.md': '---\nkey: K4\ntitle: A\nauthors: ["  Tie \u00a0 T. "]\n---\n', // white space is normalised
    'papers/b/card.md': '---\nkey: K5\ntitle: B\nauthors: [Tie T., Tie T.]\n---\n',
    'papers/c/card.md': '---\nkey: K6\ntitle: C\nauthors: Tie T.\n---\n', // not a list: ignored
    'authors.toml': '["Tie T."]\naffiliation = "Lab"\n["Zed Z."]\nfull_name = ""\n',
  };
  const rows = (f: FileMap) => {
    const c = coreFromFiles(f);
    try {
      return c.authors().authors.map((a) => [a.name, a.full_name, a.count, a.affiliation, a.used]);
    } finally {
      c.free();
    }
  };
  assert.deepEqual(rows(base), [['Tie T.', 'Tie, Aaa', 2, 'Lab', true]]);
  assert.equal(rows({ ...base, 'authors.toml': 'not toml [' })[0][3], null);
});
