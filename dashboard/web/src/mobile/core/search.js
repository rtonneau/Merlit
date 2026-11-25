// In-memory full-text index of the base and the `/api/search` logic. Port of
// dashboard/src/search.rs (without the file watcher): keep the two in step.
//
// Indexed files: `papers/<folder>/*.lite.md` (also `*.si.lite.md`),
// `papers/<folder>/card.md` and `notes/*.md`. Each file keeps its original text, its
// page markers and a search key: the stripped text (see strip.js) with white space
// removed, lower-cased, with a per-character map back to the original span.
//
// Matching is plain text, case-insensitive and ignores white space on both sides, so
// `2 µm` finds `2 \( \mu \) m` and a number the OCR spaced out (`1 0 ^ {9}`) is still
// found.
//
// Offsets inside the index are UTF-16 indices of the JS text; the `offset` of a hit is
// converted to the UTF-8 byte offset the Rust server reports.

import { strip } from './strip.js';
import { compare, isWhitespace, parseU32, utf8Length } from './text.js';

/** Characters of original text shown on each side of a match. */
const CONTEXT_CHARS = 80;
/** Default and largest number of hits one search returns (as in the server's handler). */
export const SEARCH_LIMIT = 50;
export const SEARCH_LIMIT_MAX = 500;

/** Fold a character for matching: lower case, Greek mu to the micro sign. Pushes code points. */
function fold(ch, out) {
  const before = out.length;
  for (const l of ch.toLowerCase()) out.push(l === 'μ' ? 0xb5 : l.codePointAt(0));
  return out.length - before;
}

function queryKey(q) {
  const key = [];
  for (const ch of q) if (!isWhitespace(ch)) fold(ch, key);
  return key;
}

const MARKER_OPEN = '<!-- page ';

/** `[offset, page]` of each `<!-- page N -->` marker, in file order. */
function parseMarkers(text) {
  const markers = [];
  let from = 0;
  for (;;) {
    const at = text.indexOf(MARKER_OPEN, from);
    if (at < 0) return markers;
    from = at + MARKER_OPEN.length;
    let digits = 0;
    while (from + digits < text.length && /[0-9]/.test(text[from + digits])) digits++;
    if (digits === 0 || !text.startsWith(' -->', from + digits)) continue;
    const page = parseU32(text.slice(from, from + digits));
    if (page !== null) markers.push([at, page]);
  }
}

function makeDoc(kind, paper, text) {
  const stripped = strip(text);
  const key = [];
  const starts = [];
  const ends = [];
  stripped.chars.forEach((c, k) => {
    if (isWhitespace(c)) return;
    const n = fold(c, key);
    const [s, e] = stripped.spans[k];
    for (let j = 0; j < n; j++) {
      starts.push(s);
      ends.push(e);
    }
  });
  return {
    kind,
    paper,
    text,
    markers: parseMarkers(text),
    key: Uint32Array.from(key),
    spanStart: Uint32Array.from(starts),
    spanEnd: Uint32Array.from(ends),
    math: stripped.math,
  };
}

/** What a path relative to the root is in the index, if anything: `[kind, paper]`. */
export function classify(rel) {
  const parts = rel.split('/');
  if (parts.length === 3 && parts[0] === 'papers' && !parts[1].startsWith('.')) {
    const file = parts[2];
    let kind;
    if (file === 'card.md') kind = 'card';
    else if (file.endsWith('.si.lite.md')) kind = 'si';
    else if (file.endsWith('.lite.md')) kind = 'lite';
    else return null;
    return [kind, parts[1]];
  }
  if (parts.length === 2 && parts[0] === 'notes' && parts[1].endsWith('.md') && !parts[1].startsWith('.')) {
    return ['note', null];
  }
  return null;
}

/**
 * Index every file of the base in the file map.
 * @returns {{docs: Map<string, object>}} ordered by path, like the server's `BTreeMap`
 */
export function buildIndex(files) {
  const docs = new Map();
  for (const rel of Object.keys(files).sort(compare)) {
    const c = classify(rel);
    if (c !== null) docs.set(rel, makeDoc(c[0], c[1], files[rel]));
  }
  return { docs };
}

export function fileCount(index) {
  return index.docs.size;
}

/**
 * Plain-text, case-insensitive search. `limit` caps the hits returned, not `total`.
 * The body of `GET /api/search`.
 */
export function search(index, q, limit = SEARCH_LIMIT) {
  const result = { query: q, total: 0, indexed_files: index.docs.size, hits: [] };
  const needle = queryKey(q);
  if (needle.length === 0) return result;
  const first = needle[0];
  for (const [rel, doc] of index.docs) {
    const key = doc.key;
    let i = 0;
    while (i + needle.length <= key.length) {
      if (key[i] === first && matchesAt(key, i, needle)) {
        result.total += 1;
        if (result.hits.length < limit) result.hits.push(makeHit(rel, doc, i, i + needle.length));
        i += needle.length;
      } else {
        i += 1;
      }
    }
  }
  return result;
}

function matchesAt(key, at, needle) {
  for (let j = 1; j < needle.length; j++) if (key[at + j] !== needle[j]) return false;
  return true;
}

/** UTF-16 index `n` code points before `at` (stops at 0). */
function stepBack(text, at, n) {
  let i = at;
  for (let k = 0; k < n && i > 0; k++) {
    i -= 1;
    const lo = text.charCodeAt(i);
    if (lo >= 0xdc00 && lo <= 0xdfff && i > 0) {
      const hi = text.charCodeAt(i - 1);
      if (hi >= 0xd800 && hi <= 0xdbff) i -= 1;
    }
  }
  return i;
}

/** UTF-16 index `n` code points after `at` (stops at the end). */
function stepForward(text, at, n) {
  let i = at;
  for (let k = 0; k < n && i < text.length; k++) i += text.codePointAt(i) > 0xffff ? 2 : 1;
  return i;
}

function makeHit(rel, doc, from, to) {
  let start = Infinity;
  let end = 0;
  for (let k = from; k < to; k++) {
    if (doc.spanStart[k] < start) start = doc.spanStart[k];
    if (doc.spanEnd[k] > end) end = doc.spanEnd[k];
  }
  if (start === Infinity) start = 0;
  // a match that ends inside a math span shows the whole span, delimiters included
  for (const [ms, me] of doc.math) {
    if (ms < start && start < me) start = ms;
    if (ms < end && end < me) end = me;
  }
  const text = doc.text;
  const beforeStart = stepBack(text, start, CONTEXT_CHARS);
  const afterEnd = stepForward(text, end, CONTEXT_CHARS);
  // page of the nearest marker at or before the match start
  let page = null;
  for (const [off, p] of doc.markers) {
    if (off <= start) page = p;
    else break;
  }
  return {
    file: rel,
    paper: doc.paper,
    kind: doc.kind,
    page,
    offset: utf8Length(text, start),
    before: text.slice(beforeStart, start),
    matched: text.slice(start, end),
    after: text.slice(end, afterEnd),
  };
}
