// Minimal frontmatter parser: flat `key: value` lines and inline `[a, b]`
// lists, as in tasks/README.md. No nesting, no multi-line values.
// Port of dashboard/src/frontmatter.rs: keep the two in step.
//
// A value is a string (Rust `Value::Text`) or an array of strings (`Value::List`);
// the frontmatter is a `Map` (insertion order is not significant).

import { trim, trimStart, trimEnd, trimEndNewlines, splitInclusive } from './text.js';

/**
 * Split `---` delimited frontmatter from a document. Returns the parsed
 * fields and the remaining body; no frontmatter gives an empty map.
 * @returns {{fm: Map<string, string|string[]>, body: string}}
 */
export function parse(doc) {
  const map = new Map();
  const text = doc.startsWith('﻿') ? doc.slice(1) : doc;
  let rest;
  if (text.startsWith('---\r\n')) rest = text.slice(5);
  else if (text.startsWith('---\n')) rest = text.slice(4);
  else return { fm: map, body: text };
  let offset = 0;
  for (const line of splitInclusive(rest)) {
    offset += line.length;
    const l = trimEndNewlines(line);
    if (trimEnd(l) === '---') return { fm: map, body: rest.slice(offset) };
    if (trim(l) === '' || trimStart(l).startsWith('#')) continue;
    const colon = l.indexOf(':');
    if (colon >= 0) map.set(trim(l.slice(0, colon)), parseValue(trim(l.slice(colon + 1))));
  }
  // No closing delimiter: not frontmatter.
  return { fm: new Map(), body: text };
}

function unquote(s) {
  s = trim(s);
  for (const q of ['"', "'"]) {
    if (s.length >= 2 && s.startsWith(q) && s.endsWith(q)) return s.slice(1, -1);
  }
  return s;
}

/** Drop a trailing ` # comment` (outside quotes). */
function stripComment(v) {
  v = trim(v);
  for (const q of ['"', "'"]) {
    if (v.startsWith(q)) {
      const rest = v.slice(1);
      const end = rest.indexOf(q);
      if (end >= 0) {
        const after = rest.slice(end + 1);
        if (trim(after) === '' || trimStart(after).startsWith('#')) return v.slice(0, end + 2);
      }
    }
  }
  const i = v.indexOf(' #');
  return i >= 0 ? trimEnd(v.slice(0, i)) : v;
}

function parseValue(v) {
  v = stripComment(v);
  if (v.startsWith('[') && v.endsWith(']')) {
    return v
      .slice(1, -1)
      .split(',')
      .map(unquote)
      .filter((s) => s !== '');
  }
  return unquote(v);
}
