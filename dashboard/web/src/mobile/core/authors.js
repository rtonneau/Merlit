// Authors of the base, from the cards, `library.bib` and `authors.toml`. Read side only; port of
// dashboard/src/authors.rs (`normalise`, `card_authors`, `list`, `load`): keep the two in step.
//
// - a name is the card's "Surname I." form, trimmed and with inner white space collapsed;
//   variants are never merged;
// - its full name is the bib author "Surname, Given" at the same position, when that author's
//   surname equals the card's (diacritics, case and non-alphanumerics ignored);
// - when papers give different full names for one name, the longest (in characters) wins, then
//   the first in code point order;
// - authors.toml adds the details (its full_name wins over the bib); an entry no card lists is
//   kept with `used: false`. A missing or malformed authors.toml counts as empty.

import * as frontmatter from './frontmatter.js';
import { dirNames, readText } from './files.js';
import { charCount, compare, isAlphabetic, isAlphanumeric, isWhitespace, splitWhitespace, trim } from './text.js';
import * as toml from './toml.js';

/** A card author as the database stores it: trimmed, inner white space collapsed. */
export function normalise(name) {
  return splitWhitespace(name).join(' ');
}

/** Diacritics removed from the letters the base is likely to meet (authors.rs `BASES`). */
const BASES = [
  ['àáâãäåāăąǎ', 'a'],
  ['çćĉċč', 'c'],
  ['ďđ', 'd'],
  ['èéêëēĕėęě', 'e'],
  ['ĝğġģ', 'g'],
  ['ĥħ', 'h'],
  ['ìíîïĩīĭįıǐ', 'i'],
  ['ĵ', 'j'],
  ['ķ', 'k'],
  ['ĺļľŀł', 'l'],
  ['ñńņňŉ', 'n'],
  ['òóôõöøōŏőǒ', 'o'],
  ['ŕŗř', 'r'],
  ['śŝşš', 's'],
  ['ţťŧ', 't'],
  ['ùúûüũūŭůűųǔ', 'u'],
  ['ŵ', 'w'],
  ['ýÿŷ', 'y'],
  ['źżž', 'z'],
  ['ß', 'ss'],
  ['æ', 'ae'],
  ['œ', 'oe'],
];

/** Surname for comparing: diacritics, case, braces, spaces and punctuation ignored. */
export function fold(text) {
  let out = '';
  for (const c of text) {
    // `char::to_lowercase` of one character: no context, as `toLowerCase` of a lone character
    for (const l of c.toLowerCase()) {
      const base = BASES.find(([set]) => set.includes(l));
      if (base) out += base[1];
      else if (isAlphanumeric(l)) out += l;
    }
  }
  return out;
}

/**
 * `J.`, `J`, `J.-P.`, `J-P`, `JP.`-style tokens: one letter (with an optional dot and an
 * optional `-` second initial), or two or more `X.` pairs.
 */
export function isInitials(token) {
  const c = Array.from(token);
  const letter = (i) => c[i] !== undefined && isAlphabetic(c[i]);
  const dot = (i) => c[i] === '.';
  if (letter(0)) {
    let i = 1;
    if (dot(i)) i++;
    if (c[i] === '-' && letter(i + 1)) {
      i += 2;
      if (dot(i)) i++;
    }
    if (i === c.length) return true;
  }
  if (c.length < 4 || c.length % 2 !== 0) return false;
  for (let k = 0; k < c.length; k += 2) if (!(isAlphabetic(c[k]) && c[k + 1] === '.')) return false;
  return true;
}

/** 'da Silva G.' -> 'da Silva': the card name without its trailing initials. */
export function cardSurname(name) {
  const parts = splitWhitespace(name);
  while (parts.length > 1 && isInitials(parts[parts.length - 1])) parts.pop();
  return parts.join(' ');
}

/** [[surname, 'Surname, Given' as in the bib]] of a bib author value, delimiters and braces removed. */
export function bibAuthors(raw) {
  let v = trim(raw);
  if (v.startsWith('{') || v.startsWith('"')) v = v.slice(1);
  if (v.endsWith('}') || v.endsWith('"')) v = v.slice(0, -1);
  const parts = [[]];
  for (const w of splitWhitespace(v)) {
    if (w === 'and') parts.push([]);
    else parts[parts.length - 1].push(w);
  }
  const out = [];
  for (const words of parts) {
    const part = normalise(words.join(' ').replace(/[{}]/g, ''));
    if (part === '' || part === 'others') continue;
    const comma = part.indexOf(',');
    const surname = comma >= 0 ? part.slice(0, comma) : part.slice(part.lastIndexOf(' ') + 1);
    out.push([surname, part]);
  }
  return out;
}

const isWord = (c) => c !== undefined && (isAlphanumeric(c) || c === '_');
const isWs = (c) => c !== undefined && isWhitespace(c);

/** `Map{bib key -> raw author value}` of a BibTeX text (only the `author` field is kept). */
export function bibAuthorFields(text) {
  const s = Array.from(text); // characters, as the Rust `Vec<char>`
  const len = s.length;
  const skipWs = (i) => {
    while (i < len && isWs(s[i])) i++;
    return i;
  };
  const entries = new Map();
  let pos = 0;
  for (;;) {
    let at = -1;
    for (let k = pos; k < len; k++) {
      if (s[k] === '@') {
        at = k;
        break;
      }
    }
    if (at < 0) break;
    // @type { key ,
    let i = at + 1;
    const t0 = i;
    while (i < len && isWord(s[i])) i++;
    if (i === t0) {
      pos = at + 1;
      continue;
    }
    i = skipWs(i);
    if (s[i] !== '{') {
      pos = at + 1;
      continue;
    }
    i = skipWs(i + 1);
    const k0 = i;
    while (i < len && s[i] !== ',' && !isWs(s[i])) i++;
    const key = s.slice(k0, i).join('');
    i = skipWs(i);
    if (key === '' || s[i] !== ',') {
      pos = at + 1;
      continue;
    }
    i++;
    let author = null;
    for (;;) {
      i = skipWs(i);
      while (s[i] === ',') i = skipWs(i + 1);
      if (i >= len || s[i] === '}') {
        i++;
        break;
      }
      // field name = value
      const n0 = i;
      let j = i;
      while (j < len && (isWord(s[j]) || s[j] === '-')) j++;
      const after = skipWs(j);
      if (j === n0 || s[after] !== '=') {
        i++;
        continue;
      }
      const name = s.slice(n0, j).join('').toLowerCase();
      i = skipWs(after + 1);
      let raw;
      if (s[i] === '{') {
        let depth = 0;
        j = i;
        for (;;) {
          if (j >= len) break;
          const esc = j > 0 && s[j - 1] === '\\';
          if (s[j] === '{' && !esc) depth++;
          else if (s[j] === '}' && !esc) {
            depth--;
            if (depth === 0) {
              j++;
              break;
            }
          }
          j++;
        }
        raw = s.slice(i, Math.min(j, len)).join('');
        i = j;
      } else if (s[i] === '"') {
        j = i + 1;
        while (j < len && !(s[j] === '"' && s[j - 1] !== '\\')) j++;
        raw = s.slice(i, Math.min(j + 1, len)).join('');
        i = j + 1;
      } else {
        j = i;
        while (j < len && s[j] !== ',' && s[j] !== '}') j++;
        raw = trim(s.slice(i, j).join(''));
        i = j;
      }
      if (name === 'author') author = raw;
    }
    if (author !== null) entries.set(key, author);
    pos = Math.max(i, at + 1);
  }
  return entries;
}

/**
 * `[key, folder, [[name, full name or null]]]` for every card whose `authors` is a list, sorted
 * by key (then folder).
 */
export function cardAuthors(files) {
  const bibText = readText(files, 'library.bib');
  const bib = bibText === null ? new Map() : bibAuthorFields(bibText);
  const out = [];
  for (const folder of dirNames(files, 'papers')) {
    const card = readText(files, `papers/${folder}/card.md`);
    if (card === null) continue;
    const { fm } = frontmatter.parse(card);
    const key = fm.get('key');
    if (typeof key !== 'string') continue;
    const names = fm.get('authors');
    if (!Array.isArray(names)) continue;
    const fromBib = bib.has(key) ? bibAuthors(bib.get(key)) : [];
    const rows = names.map((n, i) => {
      const name = normalise(n);
      const b = fromBib[i];
      const full = b !== undefined && fold(b[0]) === fold(cardSurname(name)) ? b[1] : null;
      return [name, full];
    });
    out.push([key, folder, rows]);
  }
  out.sort((a, b) => compare(a[0], b[0]) || compare(a[1], b[1]));
  return out;
}

// ---- authors.toml: the author details ----

export const FIELDS = ['full_name', 'orcid', 'orcid_source', 'affiliation', 'affiliation_source', 'email'];

/**
 * authors.rs `parse`: `{ok: Map{name -> entry}}` (an entry is `{field: text}` with every field,
 * "" when absent; empty entries dropped), or `{err}` on malformed TOML, a value that is not a
 * table, an unknown field or a field that is not a string.
 */
export function parseDetails(text) {
  const doc = toml.parse(text);
  if ('err' in doc) return { err: `not valid TOML (${doc.err})` };
  const out = new Map();
  for (const [name, value] of doc.ok) {
    if (!toml.isTable(value)) return { err: `'${name}' must be a table (write ["${name}"])` };
    const entry = Object.fromEntries(FIELDS.map((f) => [f, '']));
    for (const [f, v] of value) {
      if (!FIELDS.includes(f)) return { err: `'${name}': unknown field ${f} (allowed: ${FIELDS.join(', ')})` };
      if (typeof v !== 'string') return { err: `'${name}': ${f} must be a string` };
      entry[f] = v;
    }
    if (FIELDS.some((f) => entry[f] !== '')) out.set(name, entry);
  }
  return { ok: out };
}

/** The entries of authors.toml; empty when the file is missing or malformed. */
export function loadDetails(files) {
  const text = readText(files, 'authors.toml');
  if (text === null) return new Map();
  const r = parseDetails(text);
  return 'ok' in r ? r.ok : new Map();
}

const some = (s) => (s === '' ? null : s);

function newInfo(name, used) {
  return {
    name,
    full_name: null,
    orcid: null,
    orcid_source: null,
    affiliation: null,
    affiliation_source: null,
    email: null,
    used,
    count: 0,
    papers: [],
  };
}

/**
 * Every author of the base, sorted by name (code point order): the names the cards list, with
 * the details of authors.toml, then the entries of authors.toml no card lists. A paper that
 * lists a name twice counts once. This is the `authors` array of `GET /api/authors`.
 */
export function list(files) {
  const byName = new Map();
  for (const [key, folder, names] of cardAuthors(files)) {
    for (const [name, full] of names) {
      if (!byName.has(name)) byName.set(name, newInfo(name, true));
      const a = byName.get(name);
      if (full !== null) {
        const c = a.full_name;
        const better =
          c === null || charCount(full) > charCount(c) || (charCount(full) === charCount(c) && compare(full, c) < 0);
        if (better) a.full_name = full;
      }
      if (!a.papers.some((p) => p.key === key)) a.papers.push({ key, folder });
    }
  }
  for (const [name, e] of loadDetails(files)) {
    if (!byName.has(name)) byName.set(name, newInfo(name, false));
    const a = byName.get(name);
    if (e.full_name !== '') a.full_name = e.full_name;
    a.orcid = some(e.orcid);
    a.orcid_source = some(e.orcid_source);
    a.affiliation = some(e.affiliation);
    a.affiliation_source = some(e.affiliation_source);
    a.email = some(e.email);
  }
  return [...byName.keys()].sort(compare).map((n) => {
    const a = byName.get(n);
    a.count = a.papers.length;
    return a;
  });
}

/** `GET /api/authors` */
export function getAuthors(files) {
  return { authors: list(files) };
}
