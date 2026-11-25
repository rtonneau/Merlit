// Small string helpers that behave like the Rust std methods the server uses
// (`str::trim`, `char::is_whitespace`, ...), because JS differs on a few
// characters (U+FEFF, U+0085) and on UTF-16 versus UTF-8 order. Pure: no DOM, no fetch.

// Unicode White_Space, as in Rust `char::is_whitespace` (not U+FEFF, which JS `\s` has).
const WHITESPACE = new Set([
  0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x20, 0x85, 0xa0, 0x1680, 0x2028, 0x2029, 0x202f, 0x205f, 0x3000,
]);

export function isWhitespaceCode(code) {
  return WHITESPACE.has(code) || (code >= 0x2000 && code <= 0x200a);
}

/** `ch` is one character (one code point). */
export function isWhitespace(ch) {
  return isWhitespaceCode(ch.codePointAt(0));
}

export function trimStart(s) {
  let i = 0;
  while (i < s.length && isWhitespaceCode(s.charCodeAt(i))) i++;
  return s.slice(i);
}

export function trimEnd(s) {
  let j = s.length;
  while (j > 0 && isWhitespaceCode(s.charCodeAt(j - 1))) j--;
  return s.slice(0, j);
}

export function trim(s) {
  return trimStart(trimEnd(s));
}

/** `s.trim_start_matches(['\r', '\n'])` */
export function trimStartNewlines(s) {
  let i = 0;
  while (i < s.length && (s[i] === '\r' || s[i] === '\n')) i++;
  return s.slice(i);
}

/** `s.trim_end_matches(['\r', '\n'])` */
export function trimEndNewlines(s) {
  let j = s.length;
  while (j > 0 && (s[j - 1] === '\r' || s[j - 1] === '\n')) j--;
  return s.slice(0, j);
}

/** `s.split_inclusive('\n')`: every line keeps its `\n`; no empty last piece. */
export function splitInclusive(s) {
  const out = [];
  let from = 0;
  while (from < s.length) {
    const i = s.indexOf('\n', from);
    const end = i < 0 ? s.length : i + 1;
    out.push(s.slice(from, end));
    from = end;
  }
  return out;
}

/** `s.lines()`: split at `\n`, drop one `\r` before it; no empty last piece. */
export function lines(s) {
  return splitInclusive(s).map((l) => {
    if (l.endsWith('\n')) l = l.slice(0, -1);
    return l.endsWith('\r') ? l.slice(0, -1) : l;
  });
}

const ALPHABETIC = /^\p{Alphabetic}$/u;
const ALPHANUMERIC = /^[\p{Alphabetic}\p{N}]$/u;
const CONTROL = /^\p{Cc}$/u;

export const isAlphabetic = (ch) => ALPHABETIC.test(ch);
export const isAlphanumeric = (ch) => ALPHANUMERIC.test(ch);
export const isControl = (ch) => CONTROL.test(ch);
export const isAsciiAlphabetic = (ch) => /^[A-Za-z]$/.test(ch);
export const isAsciiDigit = (ch) => /^[0-9]$/.test(ch);

/** `char::is_ascii_whitespace`: space, \t, \n, \f, \r (not \v). */
export function isAsciiWhitespaceCode(code) {
  return code === 0x20 || code === 0x09 || code === 0x0a || code === 0x0c || code === 0x0d;
}

/** The code point starting at UTF-16 index `i`, as a string. */
export function charAt(s, i) {
  return String.fromCodePoint(s.codePointAt(i));
}

/** The code point ending just before UTF-16 index `i`, or undefined. */
export function charBefore(s, i) {
  if (i <= 0) return undefined;
  const lo = s.charCodeAt(i - 1);
  if (lo >= 0xdc00 && lo <= 0xdfff && i >= 2) {
    const hi = s.charCodeAt(i - 2);
    if (hi >= 0xd800 && hi <= 0xdbff) return s.slice(i - 2, i);
  }
  return s[i - 1];
}

/** `s.parse::<u32>()`: digits with an optional `+`, at most 4294967295; else null. */
export function parseU32(s) {
  if (!/^\+?[0-9]+$/.test(s)) return null;
  const n = Number(s);
  return n <= 4294967295 ? n : null;
}

/** `s.parse::<i32>()`: digits with an optional sign; else null. */
export function parseI32(s) {
  if (!/^[+-]?[0-9]+$/.test(s)) return null;
  const n = Number(s);
  if (n < -2147483648 || n > 2147483647) return null;
  return n === 0 ? 0 : n; // no -0
}

/** Order of Rust `String`: by code point (UTF-8 byte order), not UTF-16 unit. */
export function compare(a, b) {
  let i = 0;
  let j = 0;
  while (i < a.length && j < b.length) {
    const x = a.codePointAt(i);
    const y = b.codePointAt(j);
    if (x !== y) return x < y ? -1 : 1;
    i += x > 0xffff ? 2 : 1;
    j += y > 0xffff ? 2 : 1;
  }
  if (i < a.length) return 1;
  if (j < b.length) return -1;
  return 0;
}

/** Number of UTF-8 bytes of `s.slice(0, end)`. */
export function utf8Length(s, end = s.length) {
  let n = 0;
  for (let i = 0; i < end; i++) {
    const c = s.charCodeAt(i);
    if (c < 0x80) n += 1;
    else if (c < 0x800) n += 2;
    else if (c >= 0xd800 && c <= 0xdbff && i + 1 < end) {
      n += 4;
      i++;
    } else n += 3;
  }
  return n;
}

/** `s.split_whitespace()`: the non-empty pieces between runs of Rust white space. */
export function splitWhitespace(s) {
  const out = [];
  let start = -1;
  for (let i = 0; i < s.length; i++) {
    if (isWhitespaceCode(s.charCodeAt(i))) {
      if (start >= 0) out.push(s.slice(start, i));
      start = -1;
    } else if (start < 0) start = i;
  }
  if (start >= 0) out.push(s.slice(start));
  return out;
}

/** `s.chars().count()`: the number of code points. */
export function charCount(s) {
  let n = 0;
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length) {
      const d = s.charCodeAt(i + 1);
      if (d >= 0xdc00 && d <= 0xdfff) i++;
    }
    n++;
  }
  return n;
}
