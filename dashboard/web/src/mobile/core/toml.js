// A TOML reader for `tags.toml` and `authors.toml`: the part of TOML 1.1 that the server's
// `toml` crate (0.9, spec 1.1.0, `preserve_order`) reads for these files. Pure: no DOM, no fetch.
//
// `parse(text)` gives `{ok: table}` or `{err: message}`. A table is a `Map` in file order (the
// crate's `preserve_order`); a string is a JS string, a boolean a JS boolean, an array a JS array,
// and the other values (integer, float, date-time) are `{type, raw}` objects, so a caller can tell
// a string from what is not one, which is all the two files need.
//
// Read: comments, `[table]` and `[[array of tables]]` headers, bare, quoted and dotted keys,
// basic and literal strings (one-line and multi-line, the TOML 1.1 escapes `\e` and `\xHH`
// included), integers, floats, booleans, arrays, inline tables (multi-line with a trailing
// comma, as TOML 1.1 allows), and offset, local date-times, dates and times. A leading BOM is
// skipped, as the crate's lexer does. Errors: a duplicate key, a table defined twice, a key
// over a value that is not a table, an inline table extended afterwards, a control character
// in a string or comment, a bad escape, an integer out of the i64 range.
//
// Not checked as strictly as the crate (a file the crate refuses may read here): the ranges of
// date-time fields (month 13 reads), and a few rules on mixing `[table]` headers with dotted
// keys across tables. The two files are written by tools/base/authors.py and the Dashboard
// editors, which use none of these.

const tableKinds = new WeakMap(); // Map -> 'explicit' | 'implicit' | 'dotted' | 'inline'
const arraysOfTables = new WeakSet();

class TomlError extends Error {}

const isTable = (v) => v instanceof Map;

function newTable(kind) {
  const t = new Map();
  tableKinds.set(t, kind);
  return t;
}

const BARE_KEY = /[A-Za-z0-9_-]/;
const HEX = /^[0-9A-Fa-f]+$/;

/** A control character not allowed in a string or comment: U+0000 to U+001F but tab, and U+007F. */
const isBadControl = (code) => (code < 0x20 && code !== 0x09) || code === 0x7f;

export function parse(input) {
  try {
    return { ok: new Parser(input).document() };
  } catch (e) {
    if (e instanceof TomlError) return { err: e.message };
    throw e;
  }
}

class Parser {
  constructor(input) {
    this.s = input.startsWith('﻿') ? input.slice(1) : input;
    this.i = 0;
  }

  fail(message) {
    throw new TomlError(`${message} at offset ${this.i}`);
  }

  peek(k = 0) {
    return this.s[this.i + k];
  }

  eof() {
    return this.i >= this.s.length;
  }

  /** Spaces and tabs. */
  ws() {
    while (this.peek() === ' ' || this.peek() === '\t') this.i++;
  }

  /** A comment up to (not including) the end of the line. */
  comment() {
    if (this.peek() !== '#') return;
    this.i++;
    while (!this.eof() && this.peek() !== '\n') {
      if (this.peek() === '\r' && this.peek(1) === '\n') return;
      if (isBadControl(this.s.charCodeAt(this.i))) this.fail('control character in a comment');
      this.i++;
    }
  }

  /** A newline (LF or CRLF); false when there is none here. */
  newline() {
    if (this.peek() === '\n') {
      this.i++;
      return true;
    }
    if (this.peek() === '\r' && this.peek(1) === '\n') {
      this.i += 2;
      return true;
    }
    return false;
  }

  /** The rest of a line after a header or a key/value: spaces, a comment, then a newline or the end. */
  endOfLine() {
    this.ws();
    this.comment();
    if (!this.eof() && !this.newline()) this.fail('expected the end of the line');
  }

  /** White space, newlines and comments (inside arrays and inline tables). */
  wsCommentNewline() {
    for (;;) {
      this.ws();
      this.comment();
      if (!this.newline()) return;
    }
  }

  document() {
    const root = newTable('explicit');
    let current = root;
    while (!this.eof()) {
      this.ws();
      if (this.newline()) continue;
      if (this.peek() === '#') {
        this.comment();
        if (!this.eof() && !this.newline()) this.fail('expected the end of the line');
        continue;
      }
      if (this.eof()) break;
      if (this.peek() === '[') {
        current = this.header(root);
      } else {
        this.keyValue(current, false);
      }
      this.endOfLine();
    }
    return root;
  }

  header(root) {
    const array = this.peek(1) === '[';
    this.i += array ? 2 : 1;
    this.ws();
    const keys = this.key();
    this.ws();
    if (array) {
      if (this.peek() !== ']' || this.peek(1) !== ']') this.fail('expected ]]');
      this.i += 2;
    } else {
      if (this.peek() !== ']') this.fail('expected ]');
      this.i++;
    }
    let t = root;
    for (const k of keys.slice(0, -1)) t = this.descendForHeader(t, k);
    const last = keys[keys.length - 1];
    if (array) {
      if (!t.has(last)) {
        const arr = [];
        arraysOfTables.add(arr);
        t.set(last, arr);
      }
      const arr = t.get(last);
      if (!Array.isArray(arr) || !arraysOfTables.has(arr)) this.fail(`duplicate key \`${last}\``);
      const table = newTable('explicit');
      arr.push(table);
      return table;
    }
    if (!t.has(last)) {
      const table = newTable('explicit');
      t.set(last, table);
      return table;
    }
    const existing = t.get(last);
    if (!isTable(existing) || tableKinds.get(existing) !== 'implicit') this.fail(`duplicate key \`${last}\``);
    tableKinds.set(existing, 'explicit');
    return existing;
  }

  /** One step of a header's key path: an existing table (the last of an array of tables), or a new implicit one. */
  descendForHeader(t, k) {
    if (!t.has(k)) {
      const table = newTable('implicit');
      t.set(k, table);
      return table;
    }
    const v = t.get(k);
    if (Array.isArray(v) && arraysOfTables.has(v)) return v[v.length - 1];
    if (isTable(v) && tableKinds.get(v) !== 'inline') return v;
    return this.fail(`duplicate key \`${k}\``);
  }

  /** `key = value` into `table`; `inline` when inside an inline table. */
  keyValue(table, inline) {
    const keys = this.key();
    this.ws();
    if (this.peek() !== '=') this.fail('expected =');
    this.i++;
    this.ws();
    const value = this.value();
    let t = table;
    for (const k of keys.slice(0, -1)) {
      if (!t.has(k)) {
        const sub = newTable(inline ? 'inline-dotted' : 'dotted');
        t.set(k, sub);
        t = sub;
        continue;
      }
      const v = t.get(k);
      const kind = isTable(v) ? tableKinds.get(v) : null;
      if (kind === 'dotted' || kind === 'inline-dotted') t = v;
      else this.fail(`duplicate key \`${k}\``);
    }
    const last = keys[keys.length - 1];
    if (t.has(last)) this.fail(`duplicate key \`${last}\``);
    t.set(last, value);
  }

  /** A key: one or more simple keys joined by dots. */
  key() {
    const keys = [this.simpleKey()];
    for (;;) {
      const save = this.i;
      this.ws();
      if (this.peek() !== '.') {
        this.i = save;
        return keys;
      }
      this.i++;
      this.ws();
      keys.push(this.simpleKey());
    }
  }

  simpleKey() {
    const c = this.peek();
    if (c === '"') {
      if (this.s.startsWith('"""', this.i)) this.fail('a key cannot be a multi-line string');
      return this.basicString();
    }
    if (c === "'") {
      if (this.s.startsWith("'''", this.i)) this.fail('a key cannot be a multi-line string');
      return this.literalString();
    }
    const start = this.i;
    while (!this.eof() && BARE_KEY.test(this.peek())) this.i++;
    if (this.i === start) this.fail('expected a key');
    return this.s.slice(start, this.i);
  }

  value() {
    const c = this.peek();
    if (c === '"') return this.s.startsWith('"""', this.i) ? this.multiLineBasic() : this.basicString();
    if (c === "'") return this.s.startsWith("'''", this.i) ? this.multiLineLiteral() : this.literalString();
    if (c === '[') return this.array();
    if (c === '{') return this.inlineTable();
    if (this.s.startsWith('true', this.i) && !BARE_KEY.test(this.peek(4) ?? '')) {
      this.i += 4;
      return true;
    }
    if (this.s.startsWith('false', this.i) && !BARE_KEY.test(this.peek(5) ?? '')) {
      this.i += 5;
      return false;
    }
    return this.scalar();
  }

  array() {
    this.i++; // [
    const out = [];
    for (;;) {
      this.wsCommentNewline();
      if (this.peek() === ']') {
        this.i++;
        return out;
      }
      out.push(this.value());
      this.wsCommentNewline();
      if (this.peek() === ',') {
        this.i++;
        continue;
      }
      if (this.peek() === ']') {
        this.i++;
        return out;
      }
      this.fail('expected , or ] in an array');
    }
  }

  /** `{ k = v, ... }`: newlines, comments and a trailing comma allowed (TOML 1.1). */
  inlineTable() {
    this.i++; // {
    const t = newTable('inline');
    for (;;) {
      this.wsCommentNewline();
      if (this.peek() === '}') {
        this.i++;
        break;
      }
      this.keyValue(t, true);
      this.wsCommentNewline();
      if (this.peek() === ',') {
        this.i++;
        continue;
      }
      if (this.peek() === '}') {
        this.i++;
        break;
      }
      this.fail('expected , or } in an inline table');
    }
    freeze(t);
    return t;
  }

  /** An escape after `\` in a basic string. */
  escape() {
    const c = this.peek();
    this.i++;
    const simple = { b: '\b', t: '\t', n: '\n', f: '\f', r: '\r', e: '\x1b', '"': '"', '\\': '\\' };
    if (c !== undefined && Object.prototype.hasOwnProperty.call(simple, c)) return simple[c];
    const len = c === 'x' ? 2 : c === 'u' ? 4 : c === 'U' ? 8 : 0;
    if (len === 0) this.fail(`invalid escape \\${c ?? ''}`);
    const hex = this.s.slice(this.i, this.i + len);
    if (hex.length !== len || !HEX.test(hex)) this.fail('invalid unicode escape');
    this.i += len;
    const code = parseInt(hex, 16);
    if (code > 0x10ffff || (code >= 0xd800 && code <= 0xdfff)) this.fail('invalid unicode scalar value');
    return String.fromCodePoint(code);
  }

  basicString() {
    this.i++; // "
    let out = '';
    for (;;) {
      if (this.eof()) this.fail('unterminated string');
      const c = this.peek();
      if (c === '"') {
        this.i++;
        return out;
      }
      if (c === '\\') {
        this.i++;
        out += this.escape();
        continue;
      }
      const code = this.s.charCodeAt(this.i);
      if (code === 0x0a || isBadControl(code)) this.fail('control character in a string');
      out += c;
      this.i++;
    }
  }

  literalString() {
    this.i++; // '
    const start = this.i;
    for (;;) {
      if (this.eof()) this.fail('unterminated string');
      if (this.peek() === "'") {
        const out = this.s.slice(start, this.i);
        this.i++;
        return out;
      }
      const code = this.s.charCodeAt(this.i);
      if (code === 0x0a || isBadControl(code)) this.fail('control character in a string');
      this.i++;
    }
  }

  /** Skip the newline right after an opening `"""` or `'''`. */
  skipFirstNewline() {
    this.newline();
  }

  /** The closing delimiter `q` x3 of a multi-line string, with up to two quotes before it in the content. */
  closing(q) {
    if (!this.s.startsWith(q + q + q, this.i)) return -1;
    let n = 3;
    while (n < 5 && this.peek(n) === q) n++;
    return n - 3; // quotes that belong to the content
  }

  multiLineBasic() {
    this.i += 3;
    this.skipFirstNewline();
    let out = '';
    for (;;) {
      if (this.eof()) this.fail('unterminated string');
      const extra = this.closing('"');
      if (extra >= 0) {
        out += '"'.repeat(extra);
        this.i += 3 + extra;
        return out;
      }
      const c = this.peek();
      if (c === '\\') {
        // a line-ending backslash trims the newline and the white space after it
        let j = this.i + 1;
        while (this.s[j] === ' ' || this.s[j] === '\t') j++;
        if (this.s[j] === '\n' || (this.s[j] === '\r' && this.s[j + 1] === '\n')) {
          this.i = j;
          for (;;) {
            this.ws();
            if (!this.newline()) break;
          }
          continue;
        }
        this.i++;
        out += this.escape();
        continue;
      }
      if (this.newline()) {
        out += '\n';
        continue;
      }
      const code = this.s.charCodeAt(this.i);
      if (isBadControl(code)) this.fail('control character in a string');
      out += c;
      this.i++;
    }
  }

  multiLineLiteral() {
    this.i += 3;
    this.skipFirstNewline();
    let out = '';
    for (;;) {
      if (this.eof()) this.fail('unterminated string');
      const extra = this.closing("'");
      if (extra >= 0) {
        out += "'".repeat(extra);
        this.i += 3 + extra;
        return out;
      }
      if (this.newline()) {
        out += '\n';
        continue;
      }
      const code = this.s.charCodeAt(this.i);
      if (isBadControl(code)) this.fail('control character in a string');
      out += this.peek();
      this.i++;
    }
  }

  /** A number or a date-time: one token, classified. */
  scalar() {
    const start = this.i;
    while (!this.eof() && /[0-9A-Za-z_+\-.:]/.test(this.peek())) this.i++;
    let raw = this.s.slice(start, this.i);
    // a date and a time separated by one space
    if (/^\d{4}-\d{2}-\d{2}$/.test(raw) && this.peek() === ' ' && /^\d{2}:/.test(this.s.slice(this.i + 1, this.i + 4))) {
      this.i++;
      while (!this.eof() && /[0-9A-Za-z_+\-.:]/.test(this.peek())) this.i++;
      raw = this.s.slice(start, this.i);
    }
    if (raw === '') this.fail('expected a value');
    const dec = /^[+-]?(0|[1-9](_?[0-9])*)$/;
    const prefixed = /^0(x[0-9A-Fa-f](_?[0-9A-Fa-f])*|o[0-7](_?[0-7])*|b[01](_?[01])*)$/;
    if (dec.test(raw) || prefixed.test(raw)) {
      const digits = raw.replace(/_/g, '');
      let n;
      if (prefixed.test(raw)) n = BigInt(digits);
      else n = BigInt(digits.replace(/^\+/, ''));
      if (n > 9223372036854775807n || n < -9223372036854775808n) this.fail('integer out of range');
      return { type: 'integer', raw };
    }
    const float = /^[+-]?(0|[1-9](_?[0-9])*)(\.[0-9](_?[0-9])*)?([eE][+-]?[0-9](_?[0-9])*)?$/;
    if ((float.test(raw) && /[.eE]/.test(raw)) || /^[+-]?(inf|nan)$/.test(raw)) return { type: 'float', raw };
    const time = '(\\d{2}):(\\d{2})(?::(\\d{2})(?:\\.\\d+)?)?';
    const dateTime = new RegExp(`^(\\d{4})-(\\d{2})-(\\d{2})(?:[Tt ]${time}(?:[Zz]|[+-](\\d{2}):(\\d{2}))?)?$`);
    const d = dateTime.exec(raw);
    if (d && validDate(+d[1], +d[2], +d[3]) && validTime(d[4], d[5], d[6]) && validOffset(d[7], d[8])) {
      return { type: 'datetime', raw };
    }
    const t = new RegExp(`^${time}$`).exec(raw);
    if (t && validTime(t[1], t[2], t[3])) return { type: 'datetime', raw };
    return this.fail(`invalid value \`${raw}\``);
  }
}

// The ranges toml_datetime checks: month, day of that month (leap years), hour, minute, second
// (up to 60), and an offset of at most 23:59.
function validDate(year, month, day) {
  if (month < 1 || month > 12) return false;
  const leap = year % 4 === 0 && (year % 100 !== 0 || year % 400 === 0);
  const max = month === 2 ? (leap ? 29 : 28) : [4, 6, 9, 11].includes(month) ? 30 : 31;
  return day >= 1 && day <= max;
}

function validTime(h, m, s) {
  if (h === undefined) return true;
  return +h <= 23 && +m <= 59 && (s === undefined || +s <= 60);
}

const validOffset = (h, m) => h === undefined || (+h <= 23 && +m <= 59);

/** An inline table and the tables its dotted keys made cannot be extended afterwards. */
function freeze(t) {
  tableKinds.set(t, 'inline');
  for (const v of t.values()) if (isTable(v) && tableKinds.get(v) === 'inline-dotted') freeze(v);
}

export { isTable };
