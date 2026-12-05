// The golden JSON replayed against the wasm read core (crates/wasm), next to the JS core.
//
// `golden/<case>.json` holds `{request, status, body}` for one request, written by the real router
// on `tests/fixture` plus `test/fixture-extra` (dashboard/src/golden.rs; core.test.js replays the
// same files against the JS core). Here the same corpus is loaded into a file map, the wasm `Core`
// is built from it as the service worker will build it (worker/wasm.ts `coreFromFiles`), and every
// case must give the server's body, and `undefined` where the server answered 404. For the domains
// still answered by the JS core the JS answer is checked against the same body, so the two cores
// agree case by case (tags and authors are wasm only: ticket 10).
//
// Needs `npm run build:wasm` first: the glue and the module are generated, not committed.

import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { dirname, join, relative, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterAll, beforeAll, test } from 'vitest';

import type { FileMap } from '../src/mobile/core/files.js';
import * as issues from '../src/mobile/core/issues.js';
import * as papers from '../src/mobile/core/papers.js';
import * as search from '../src/mobile/core/search.js';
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
const jsIndex = search.buildIndex(files);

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

/** One read request answered by the wasm core (`wasm`) and by the JS core (`js`). */
function route(request: string): { wasm: Answer; js: Answer } {
  const { s, params } = parse(request);
  const si = params.get('si') === 'true';
  const folder = s[2] ?? '';
  const both = (wasm: () => unknown, js: () => unknown, paper = false): { wasm: Answer; js: Answer } => {
    const w = wasm();
    const j = js();
    return { wasm: answer(w, paper && isError(w)), js: answer(j, paper && isError(j)) };
  };
  const none = { wasm: answer(undefined), js: answer(undefined) };
  if (s[0] !== 'api') return none;
  if (s[1] === 'papers' && s.length === 2) return both(() => core.papers(), () => papers.scan(files));
  if (s[1] === 'papers' && s.length === 3) return both(() => core.paper(folder), () => papers.getPaper(files, folder), true);
  if (s[1] === 'papers' && s.length === 4 && s[3] === 'page') {
    const page = Number(params.get('page'));
    return both(() => core.page(folder, si, page), () => papers.getPaperPage(files, folder, si, page));
  }
  if (s[1] === 'papers' && s.length === 4 && s[3] === 'text') {
    return both(() => core.text(folder, si), () => papers.getPaperText(files, folder, si));
  }
  if (s[1] === 'search' && s.length === 2) {
    const q = params.get('q') ?? '';
    const limit = params.has('limit') ? Number(params.get('limit')) : undefined;
    const jsLimit = Math.min(limit ?? search.SEARCH_LIMIT, search.SEARCH_LIMIT_MAX);
    return both(() => core.search(q, limit), () => search.search(jsIndex, q, jsLimit));
  }
  // tags and authors moved to the wasm core: the JS core no longer answers them (`js` repeats the wasm answer)
  if (s[1] === 'tags' && s.length === 2) return both(() => core.tags(), () => core.tags());
  if (s[1] === 'authors' && s.length === 2) return both(() => core.authors(), () => core.authors());
  if (s[1] === 'issues' && s.length === 2) return both(() => core.issues(), () => issues.list(files));
  if (s[1] === 'issues' && s.length === 3) return both(() => core.issue(folder), () => issues.getIssue(files, folder));
  return none;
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
  test(`golden ${name.slice(0, -'.json'.length)} (wasm and JS)`, () => {
    const g = JSON.parse(readFileSync(join(GOLDEN, name), 'utf8')) as Golden;
    const { wasm, js } = route(g.request);
    const expected = g.status === 404 ? undefined : g.body;
    assert.equal(wasm.status, g.status, `${g.request}: wasm status`);
    assert.deepEqual(wasm.body, expected, `${g.request}: wasm body`);
    assert.equal(js.status, g.status, `${g.request}: JS status`);
    assert.deepEqual(js.body, expected, `${g.request}: JS body`);
  });
}

test('the wasm core matches paths exactly, case included, as the JS core does', () => {
  const folder = '2099_Testauthor_synthetic_paper';
  assert.notEqual(core.paper(folder), undefined);
  assert.equal(core.paper(folder.toUpperCase()), undefined);
  assert.equal(papers.getPaper(files, folder.toUpperCase()), null);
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
