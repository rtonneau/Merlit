// Tests of the read core (src/mobile/core) against the golden JSON the Rust server wrote.
//
// `golden/<case>.json` holds `{request, status, body}` for one request, produced by the
// real router on `tests/fixture` plus `test/fixture-extra` (dashboard/src/golden.rs;
// regenerate with `GOLDEN_UPDATE=1 cargo test golden`). Every case is replayed here on the
// same files loaded into a `{path: text}` map: the JS core must give the same body, and
// `null` where the server answered 404.
//
// Run with `npm test` (node --test).

import assert from 'node:assert/strict';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { dirname, join, relative, sep } from 'node:path';
import { test } from 'vitest';
import { fileURLToPath } from 'node:url';

import * as citations from '../src/mobile/core/citations.js';
import * as issues from '../src/mobile/core/issues.js';
import * as papers from '../src/mobile/core/papers.js';
import * as search from '../src/mobile/core/search.js';
import * as text from '../src/mobile/core/text.js';
import * as frontmatter from '../src/mobile/core/frontmatter.js';
import * as strip from '../src/mobile/core/strip.js';

const here = dirname(fileURLToPath(import.meta.url));
const FIXTURE = join(here, '..', '..', '..', 'tests', 'fixture');
const EXTRA = join(here, 'fixture-extra');
const GOLDEN = join(here, 'golden');

/** Every file under `dir` into `map` as `{posix relative path: utf-8 text}`. */
function loadInto(map, dir, base = dir) {
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) loadInto(map, p, base);
    else map[relative(base, p).split(sep).join('/')] = readFileSync(p, 'utf8');
  }
  return map;
}

/** tests/fixture with test/fixture-extra laid over it: the corpus the goldens were made on. */
const files = loadInto(loadInto({}, FIXTURE), EXTRA);
const index = search.buildIndex(files);

/** Split `/a/b?x=1&y=2` and percent-decode the parts (not through WHATWG URL: it collapses `%2e%2e`). */
function parse(request) {
  const q = request.indexOf('?');
  const path = q < 0 ? request : request.slice(0, q);
  const params = new Map();
  if (q >= 0) {
    for (const pair of request.slice(q + 1).split('&')) {
      if (pair === '') continue;
      const eq = pair.indexOf('=');
      const k = eq < 0 ? pair : pair.slice(0, eq);
      const v = eq < 0 ? '' : pair.slice(eq + 1);
      params.set(decodeURIComponent(k.replace(/\+/g, ' ')), decodeURIComponent(v.replace(/\+/g, ' ')));
    }
  }
  return { segments: path.split('/').slice(1).map(decodeURIComponent), params };
}

/** Answer a read request from the file map: `{status, body}`, body null on a 404. */
function route(request) {
  const { segments: s, params } = parse(request);
  const si = params.get('si') === 'true';
  if (s[0] !== 'api') return { status: 404, body: null };
  if (s[1] === 'papers' && s.length === 2) return { status: 200, body: papers.scan(files) };
  if (s[1] === 'papers' && s.length === 3) {
    const body = papers.getPaper(files, s[2]);
    if (body === null) return { status: 404, body: null };
    return { status: 'error' in body ? 422 : 200, body };
  }
  if (s[1] === 'papers' && s.length === 4 && s[3] === 'page') {
    const body = papers.getPaperPage(files, s[2], si, Number(params.get('page')));
    return body === null ? { status: 404, body: null } : { status: 200, body };
  }
  if (s[1] === 'papers' && s.length === 4 && s[3] === 'text') {
    const body = papers.getPaperText(files, s[2], si);
    return body === null ? { status: 404, body: null } : { status: 200, body };
  }
  if (s[1] === 'search' && s.length === 2) {
    const limit = params.has('limit')
      ? Math.min(Number(params.get('limit')), search.SEARCH_LIMIT_MAX)
      : search.SEARCH_LIMIT;
    return { status: 200, body: search.search(index, params.get('q') ?? '', limit) };
  }
  if (s[1] === 'issues' && s.length === 2) return { status: 200, body: issues.list(files) };
  if (s[1] === 'issues' && s.length === 3) {
    const body = issues.getIssue(files, s[2]);
    return body === null ? { status: 404, body: null } : { status: 200, body };
  }
  return { status: 404, body: null };
}

// The tags and authors routes moved to the wasm core: their golden cases are replayed by core-wasm.test.ts.
const MOVED = /^\/api\/(tags|authors)(\?|$)/;
const goldenFiles = readdirSync(GOLDEN)
  .filter((n) => n.endsWith('.json'))
  .filter((n) => !MOVED.test(JSON.parse(readFileSync(join(GOLDEN, n), 'utf8')).request))
  .sort();

test('there are golden files, with hits, misses and errors among them', () => {
  assert.ok(goldenFiles.length > 60, `${goldenFiles.length} golden files`);
  const statuses = new Set(goldenFiles.map((n) => JSON.parse(readFileSync(join(GOLDEN, n), 'utf8')).status));
  for (const st of [200, 404, 422]) assert.ok(statuses.has(st), `no golden case with status ${st}`);
});

for (const name of goldenFiles) {
  test(`golden ${name.slice(0, -'.json'.length)}`, () => {
    const g = JSON.parse(readFileSync(join(GOLDEN, name), 'utf8'));
    const got = route(g.request);
    assert.equal(got.status, g.status, `${g.request}: status`);
    if (g.status === 404) assert.equal(got.body, null);
    else assert.deepEqual(got.body, g.body);
  });
}

test('search: whitespace and case are ignored, a micro sign equals Greek mu', () => {
  const r = (q) => search.search(index, q).total;
  assert.ok(r('2 µm') > 0);
  assert.equal(r('2µm'), r('2 µm'));
  assert.equal(r('2 μm'), r('2 µm'));
  assert.equal(r('MYLAR'), r('mylar'));
  assert.equal(r('   '), 0);
});

test('search: the offset of a hit is a UTF-8 byte offset', () => {
  const hit = search.search(index, 'zebra').hits[0];
  const note = files[hit.file];
  const start = note.indexOf('zebra');
  assert.ok(start > 0);
  assert.equal(hit.offset, Buffer.byteLength(note.slice(0, start), 'utf8'));
  assert.notEqual(hit.offset, start); // the note has two-byte and four-byte characters before it
});

test('text: Rust white space, not the JS one', () => {
  assert.equal(text.isWhitespace('\u0085'), true); // NEL is white space in Rust
  assert.equal(text.isWhitespace('﻿'), false); // BOM is not
  assert.equal(text.isWhitespace(' '), true);
  assert.equal(text.trim('﻿ a \u0085'), '﻿ a');
});

test('text: parseU32 and parseI32 follow the Rust parsers', () => {
  assert.equal(text.parseU32('42'), 42);
  assert.equal(text.parseU32('+7'), 7);
  assert.equal(text.parseU32('-1'), null);
  assert.equal(text.parseU32(''), null);
  assert.equal(text.parseU32('4294967296'), null);
  assert.equal(text.parseU32('4294967295'), 4294967295);
  assert.equal(text.parseU32('1 2'), null);
  assert.equal(text.parseI32('-0'), 0);
  assert.equal(text.parseI32('-2147483648'), -2147483648);
  assert.equal(text.parseI32('2147483648'), null);
});

test('text: compare orders by code point, utf8Length counts bytes', () => {
  // UTF-16 order would put U+FF5E before U+1F600; code point (UTF-8) order does not
  assert.ok(text.compare('～', '\u{1f600}') < 0);
  assert.ok(text.compare('a', 'b') < 0);
  assert.equal(text.compare('a', 'a'), 0);
  assert.equal(text.utf8Length('aé€\u{1f600}'), 1 + 2 + 3 + 4);
  assert.equal(text.utf8Length('aé€\u{1f600}', 2), 3);
});

test('frontmatter: quotes, comments and inline lists', () => {
  const { fm, body } = frontmatter.parse('---\ntitle: "A: b"   # c\ntags: [x, "y"]\n---\nrest\n');
  assert.equal(fm.get('title'), 'A: b');
  assert.deepEqual(fm.get('tags'), ['x', 'y']);
  assert.equal(body, 'rest\n');
  assert.equal(frontmatter.parse('no frontmatter').fm.size, 0);
});

test('strip: LaTeX and markup become plain text, math spans are reported', () => {
  const s = strip.strip('Rate \\( k _ {1} \\) is **bold**.');
  assert.equal(strip.text(s).includes('bold'), true);
  assert.equal(strip.text(s).includes('**'), false);
  assert.equal(s.math.length, 1);
});

test('assetPath: plain names only, and only files in the map', () => {
  const folder = '2099_Testauthor_synthetic_paper';
  const asset = Object.keys(files).find((k) => k.startsWith(`papers/${folder}/assets/`));
  assert.ok(asset, 'the fixture has an asset');
  const name = asset.slice(asset.lastIndexOf('/') + 1);
  assert.equal(papers.assetPath(files, folder, name), asset);
  for (const bad of ['..', '../card.md', '..\\card.md', '.hidden', '', 'img-9.nope']) {
    assert.equal(papers.assetPath(files, folder, bad), null, bad);
  }
  assert.equal(papers.assetPath(files, '..', name), null);
});

test('issues: citedPage and safeName', () => {
  assert.equal(issues.citedPage('see PDF p. 3 and PDF p. 5'), 3);
  assert.equal(issues.citedPage('PDF pp. 2, 5'), 2);
  assert.equal(issues.citedPage('PDF p. 0 then PDF p.2'), 2);
  assert.equal(issues.citedPage('no page'), null);
  assert.equal(issues.safeName('2099_T_p'), true);
  for (const bad of ['', '.x', 'a/b', 'a\\b', 'C:x', 'a\u0007b']) assert.equal(issues.safeName(bad), false, bad);
});

// The expectations below were checked against the Rust functions (citations::parse_entries) with a throwaway cross-check.

test('citations: DOIs, titles and the references.bib blocks', () => {
  assert.equal(citations.normaliseDoi('https://doi.org/10.1021/ACS.est.9b05565.'), '10.1021/acs.est.9b05565');
  assert.equal(citations.normaliseDoi('https://doi.org/doi:10.5/A*'), '10.5/a');
  assert.equal(citations.normaliseTitle('Per- and  Poly-fluoro (PFAS): A Review!'), 'perandpolyfluoropfasareview');
  assert.equal(citations.normaliseTitle('a&amp;b'), 'ab');
  assert.deepEqual(
    citations.findDois('see [doi:10.1021/a.b-1](https://doi.org/10.1021/a.b-1) and 1210.5555/x, a10.1234/x, .10.1234/y, 10.123/short, 10.1234/'),
    ['10.1021/a.b-1'],
  );
  assert.deepEqual(citations.findDois('10.12345/abc\u201ddef and 10.12345/q<r>'), ['10.12345/abc', '10.12345/q']);
  // a lowercase longer than its letter (İ) shifts the bib fields after it: they are missed, as on the server
  const shifted = citations.parseEntries('<a id="ref-1"></a>x', '% [1]\n@a{k, author={İİİ}, title={After}, doi={10.1/after}}\n');
  assert.deepEqual(shifted, [{ n: 1, dois: [], text: 'x', bibTitle: null }]);
  const plain = citations.parseEntries('<a id="ref-007"></a>z<a id="ref-"></a>', '% [7]\n@a{k, TITLE="Quoted title", DoI = "10.6666/x.y"}\n');
  assert.deepEqual(plain, [{ n: 7, dois: ['10.6666/x.y'], text: 'zaidrefa', bibTitle: 'quotedtitle' }]);
});
