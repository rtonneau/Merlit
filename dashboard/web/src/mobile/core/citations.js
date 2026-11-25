// Citations inside the base: which papers of the base a paper's bibliography cites, and which
// papers cite it. Port of dashboard/src/citations.rs: keep the two in step. Computed per request
// from the cards and `papers/<folder>/assets/references.md` (+ `references.bib`).
//
// An entry of `references.md` is the text after its `<a id="ref-N"></a>` anchor up to the next
// anchor. It matches a base paper
//
// 1. by DOI: every DOI written in the entry and the DOI of entry N of `references.bib` (the
//    `% [N]` block), against the card's `doi:` (lowercase, resolver prefix and `doi:` stripped);
// 2. else by title: the normalised card title (lowercase alphanumerics) equals the one of bib
//    entry N, or is contained in the normalised entry text (titles of 20 UTF-8 bytes or more).
//
// A paper matching itself is dropped.
//
// Quirks kept from the Rust code: lengths are UTF-8 byte lengths; the BibTeX `field` finds the
// field name in the lowercased text and reads the value at the same byte offset of the original
// text, so a character whose lowercase has another UTF-8 length (`İ`, the Kelvin sign) before a
// field shifts it (the field is then missed, as on the server; where the server would slice
// inside a character and panic, this throws).

import * as frontmatter from './frontmatter.js';
import { dirNames, readText } from './files.js';
import { compare, isAlphanumeric, isWhitespaceCode, lines, parseU32, trim, trimStart, utf8Length } from './text.js';

/** Lowercase alphanumerics only. */
export function normaliseTitle(t) {
  let out = '';
  for (const c of t.split('&amp;').join('&')) {
    if (isAlphanumeric(c)) out += c.toLowerCase();
  }
  return out;
}

const DOI_PREFIXES = ['https://doi.org/', 'http://doi.org/', 'https://dx.doi.org/', 'http://dx.doi.org/', 'doi:'];
const DOI_TAIL = new Set(['.', ',', ';', ')', ']', '>', '"', '*']);

/** A DOI in its comparison form: lowercase, without the resolver prefix or `doi:`. */
export function normaliseDoi(d) {
  d = trim(d).toLowerCase();
  for (const p of DOI_PREFIXES) {
    if (d.startsWith(p)) d = trim(d.slice(p.length));
  }
  let j = d.length;
  while (j > 0 && DOI_TAIL.has(d[j - 1])) j--;
  return d.slice(0, j);
}

const isAsciiDigitCode = (c) => c >= 0x30 && c <= 0x39;
const isAsciiAlnumCode = (c) => isAsciiDigitCode(c) || (c >= 0x41 && c <= 0x5a) || (c >= 0x61 && c <= 0x7a);
const DOI_END = new Set([')', ']', '>', '"', '<', '”']);

/** Every DOI written in `s` (`10.NNNN/suffix`), normalised and without repeats. */
export function findDois(s) {
  const out = [];
  let i = 0;
  for (;;) {
    const at = s.indexOf('10.', i);
    if (at < 0) break;
    i = at + 3;
    let digits = 0;
    while (i + digits < s.length && isAsciiDigitCode(s.charCodeAt(i + digits))) digits++;
    if (digits < 4 || digits > 9 || s[i + digits] !== '/') continue;
    // not in the middle of a number or word
    if (at > 0 && (isAsciiAlnumCode(s.charCodeAt(at - 1)) || s[at - 1] === '.')) continue;
    let end = s.length;
    for (let k = i + digits + 1; k < s.length; k++) {
      if (isWhitespaceCode(s.charCodeAt(k)) || DOI_END.has(s[k])) {
        end = k;
        break;
      }
    }
    const doi = normaliseDoi(s.slice(at, end));
    if (utf8Length(doi) > digits + 4 && !out.includes(doi)) out.push(doi);
    i = Math.max(end, i);
  }
  return out;
}

const ANCHOR = '<a id="ref-';
const ANCHOR_END = '"></a>';

/** The entries of `references.md`, with the DOI and title of the matching `references.bib` block. */
export function parseEntries(md, bib) {
  const starts = []; // [anchor start, text start, n]
  let i = 0;
  for (;;) {
    const at = md.indexOf(ANCHOR, i);
    if (at < 0) break;
    const numAt = at + ANCHOR.length;
    let after = numAt;
    while (after < md.length && isAsciiDigitCode(md.charCodeAt(after))) after++;
    const n = parseU32(md.slice(numAt, after));
    if (n !== null && md.startsWith(ANCHOR_END, after)) starts.push([at, after + ANCHOR_END.length, n]);
    i = Math.max(after, at + 1);
  }
  const bibs = bib === null ? new Map() : parseBib(bib);
  const out = [];
  starts.forEach(([, textAt, n], k) => {
    const end = k + 1 < starts.length ? starts[k + 1][0] : md.length;
    const text = md.slice(textAt, end);
    const dois = findDois(text);
    let bibTitle = null;
    if (bibs.has(n)) {
      const [d, t] = bibs.get(n);
      if (d !== null && !dois.includes(d)) dois.push(d);
      bibTitle = t;
    }
    out.push({ n, dois, text: normaliseTitle(text), bibTitle });
  });
  return out;
}

/** `% [N] ...` blocks of a references.bib: N -> [DOI, normalised title] (null when absent). */
function parseBib(bib) {
  const out = new Map();
  let cur = null;
  let body = '';
  const flush = () => {
    if (cur !== null) {
      const d = field(body, 'doi');
      const doi = d === null ? null : normaliseDoi(d) || null;
      const t = field(body, 'title');
      const title = t === null ? null : normaliseTitle(t) || null;
      out.set(cur, [doi, title]);
      cur = null;
    }
    body = '';
  };
  for (const line of lines(bib)) {
    let n = null;
    if (line.startsWith('% [')) {
      const rest = line.slice(3);
      const close = rest.indexOf(']');
      if (close >= 0) n = parseU32(rest.slice(0, close));
    }
    if (n !== null) {
      flush();
      cur = n;
    } else if (cur !== null) {
      body += line + '\n';
    }
  }
  flush();
  return out;
}

const encoder = new TextEncoder();
const decoder = new TextDecoder();

function indexOfBytes(hay, needle, from) {
  outer: for (let i = from; i + needle.length <= hay.length; i++) {
    for (let k = 0; k < needle.length; k++) if (hay[i + k] !== needle[k]) continue outer;
    return i;
  }
  return -1;
}

/**
 * The value of a BibTeX field written `name={...}` or `name="..."` (case-insensitive name), or
 * null. The name is found in the lowercased text, the value read at that byte offset of `body`.
 */
function field(body, name) {
  const lower = encoder.encode(body.toLowerCase());
  const bytes = encoder.encode(body);
  const needle = encoder.encode(name);
  let from = 0;
  for (;;) {
    const at = indexOfBytes(lower, needle, from);
    if (at < 0) return null;
    from = at + needle.length;
    if (at > 0 && isAsciiAlnumCode(lower[at - 1])) continue;
    if (from > bytes.length || (from < bytes.length && (bytes[from] & 0xc0) === 0x80)) {
      throw new Error(`references.bib: byte index ${from} is not a char boundary (the server panics here)`);
    }
    let rest = trimStart(decoder.decode(bytes.subarray(from)));
    if (!rest.startsWith('=')) continue;
    rest = trimStart(rest.slice(1));
    if (rest.startsWith('{')) {
      let depth = 1;
      for (let j = 1; j < rest.length; j++) {
        if (rest[j] === '{') depth++;
        else if (rest[j] === '}') {
          depth--;
          if (depth === 0) return rest.slice(1, j);
        }
      }
    } else if (rest.startsWith('"')) {
      const r = rest.slice(1);
      const q = r.indexOf('"');
      return q < 0 ? r : r.slice(0, q);
    }
  }
}

/**
 * The base papers an entry cites: those with a DOI found in the entry, else those whose title
 * matches. A paper never matches itself.
 */
export function matchEntry(e, base, ownFolder) {
  const byDoi = base.filter((p) => p.folder !== ownFolder && p.doi !== null && e.dois.includes(p.doi));
  if (byDoi.length) return byDoi;
  return base.filter((p) => {
    if (p.folder === ownFolder) return false;
    const t = normaliseTitle(p.title);
    return t !== '' && (e.bibTitle === t || (utf8Length(t) >= 20 && e.text.includes(t)));
  });
}

/** Every paper of the base with a card: `{folder, key, doi, title}`, in folder order. */
export function basePapers(files) {
  const out = [];
  for (const folder of dirNames(files, 'papers').sort(compare)) {
    const card = readText(files, `papers/${folder}/card.md`);
    if (card === null) continue;
    const { fm } = frontmatter.parse(card);
    const text = (k) => {
      const v = fm.get(k);
      return typeof v === 'string' && v !== '' ? v : null;
    };
    const key = text('key');
    const title = text('title');
    if (key === null || title === null) continue;
    const d = text('doi');
    const doi = d === null ? null : normaliseDoi(d) || null;
    out.push({ folder, key, doi, title });
  }
  return out;
}

function entriesOf(files, folder) {
  const md = readText(files, `papers/${folder}/assets/references.md`);
  if (md === null) return [];
  return parseEntries(md, readText(files, `papers/${folder}/assets/references.bib`));
}

/** The citations of one folder: `{cites: [{n, key, folder}], cited_by: [{key, folder, n}]}`. */
export function forPaper(files, base, folder) {
  const cites = [];
  for (const e of entriesOf(files, folder)) {
    for (const p of matchEntry(e, base, folder)) cites.push({ n: e.n, key: p.key, folder: p.folder });
  }
  const citedBy = [];
  const seen = new Set();
  for (const other of base) {
    if (other.folder === folder) continue;
    for (const e of entriesOf(files, other.folder)) {
      if (matchEntry(e, base, other.folder).some((p) => p.folder === folder) && !seen.has(other.folder)) {
        seen.add(other.folder);
        citedBy.push({ key: other.key, folder: other.folder, n: e.n });
      }
    }
  }
  cites.sort((a, b) => a.n - b.n || compare(a.key, b.key));
  citedBy.sort((a, b) => compare(a.key, b.key));
  return { cites, cited_by: citedBy };
}
