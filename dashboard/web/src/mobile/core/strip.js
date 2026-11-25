// Markup stripping for search. Port of dashboard/src/strip.rs: keep the two in step.
//
// Turns the text of a `.lite.md`, `card.md` or note into plain text and keeps, for
// every character of the plain text, the span of the original text it came from (the
// offset map). Handled:
//
// - math spans `\( .. \)`, `\[ .. \]`, `$$ .. $$` and `$ .. $` lose their delimiters,
//   white space inside is collapsed and trimmed, `\mathrm{X}` becomes `X`, `_{..}` and
//   `^{..}` keep their content, `\frac{a}{b}` becomes `a/b`, and common symbol
//   commands (`\mu`, `\times`, `\rightarrow`, Greek letters, ...) become Unicode;
// - Markdown emphasis (`*`, `` ` ``, emphasis `_`), heading and quote markers, images
//   and `<!-- .. -->` comments (the page markers) are removed.
//
// Anything the stripper does not know is dropped (an unknown `\command`) or kept
// as is (any other character): it never fails.
//
// One difference from the Rust code: spans are UTF-16 indices into the JS string, not
// UTF-8 byte offsets (`utf8Length` in text.js converts when a byte offset is needed).
// Every structural character is ASCII, so the two walk the text the same way.

import {
  charAt,
  charBefore,
  isAlphabetic,
  isAlphanumeric,
  isAsciiAlphabetic,
  isAsciiWhitespaceCode,
  isWhitespace,
} from './text.js';

/**
 * Plain text plus, per character, the span `[start, end]` in the original.
 * @typedef {{chars: string[], spans: [number, number][], math: [number, number][]}} Stripped
 * `chars` are single code points; `math` holds the span (delimiters included) of every
 * math span of the original, in order.
 */

class Out {
  constructor() {
    this.chars = [];
    this.spans = [];
    this.math = [];
    /** Index in `chars` where the current math span starts (no leading space there). */
    this.floor = 0;
  }

  push(c, s, e) {
    this.chars.push(c);
    this.spans.push([s, e]);
  }

  /** A space inside math: never first, never twice in a row. */
  pushSpace(s, e) {
    if (this.chars.length > this.floor && this.chars[this.chars.length - 1] !== ' ') {
      this.push(' ', s, e);
    }
  }

  trimEndFromFloor() {
    while (this.chars.length > this.floor && this.chars[this.chars.length - 1] === ' ') {
      this.chars.pop();
      this.spans.pop();
    }
  }
}

/** Strip the markup of `src`. @returns {Stripped} */
export function strip(src) {
  const out = new Out();
  let i = 0;
  while (i < src.length) {
    const c = charAt(src, i);
    const n = c.length;
    const lineStart = i === 0 || src[i - 1] === '\n';

    if (src.startsWith('<!--', i)) {
      const p = src.indexOf('-->', i + 4);
      if (p >= 0) {
        i = p + 3;
        continue;
      }
    }
    if (src.startsWith('![', i)) {
      const len = imageLen(src, i);
      if (len !== null) {
        i += len;
        continue;
      }
    }
    const span = mathSpan(src, i);
    if (span !== null) {
      const [cs, ce, end] = span;
      out.floor = out.chars.length;
      out.math.push([i, end]);
      math(src, cs, ce, out);
      out.trimEndFromFloor();
      const emitted = out.chars.length - out.floor;
      const glue =
        emitted > 0 &&
        emitted <= 3 &&
        out.chars.slice(out.floor).every((x) => !/^[A-Za-z0-9]$/.test(x));
      out.floor = 0;
      i = end;
      // `2 \( \mu \) m`: the OCR separates a symbol from its unit; glue them.
      if (glue) {
        let k = i;
        while (k < src.length && (src[k] === ' ' || src[k] === '\t')) k++;
        if (k > i && k < src.length) {
          const ch = charAt(src, k);
          const after = k + ch.length < src.length ? charAt(src, k + ch.length) : null;
          if (isAlphabetic(ch) && (after === null || !isAlphanumeric(after))) i = k;
        }
      }
      continue;
    }

    switch (c) {
      case '*':
      case '`':
        break;
      case '_': {
        const prev = charBefore(src, i);
        const next = i + n < src.length ? charAt(src, i + n) : undefined;
        const opening =
          (prev === undefined || !isAlphanumeric(prev)) &&
          next !== undefined &&
          !isWhitespace(next) &&
          next !== '_';
        const closing =
          prev !== undefined &&
          !isWhitespace(prev) &&
          prev !== '_' &&
          (next === undefined || !isAlphanumeric(next));
        if (!(opening || closing)) out.push(c, i, i + n);
        break;
      }
      case '#':
        if (lineStart) {
          // heading marker: a run of `#` followed by a space
          let run = 0;
          while (src[i + run] === '#') run++;
          if (src[i + run] === ' ') {
            i += run;
            continue;
          }
        }
        out.push(c, i, i + n);
        break;
      case '>':
        if (!lineStart) out.push(c, i, i + n);
        break;
      default:
        out.push(c, i, i + n);
    }
    i += n;
  }
  return { chars: out.chars, spans: out.spans, math: out.math };
}

/** The plain text of a `Stripped`. */
export function text(stripped) {
  return stripped.chars.join('');
}

/** Length of a Markdown image `![alt](url)` at `at`, if it is one (else null). */
function imageLen(src, at) {
  const nl = src.indexOf('\n', at);
  const line = src.slice(at, nl < 0 ? src.length : nl);
  const close = line.indexOf('](');
  if (close < 0) return null;
  const end = line.indexOf(')', close + 2);
  if (end < 0) return null;
  return end + 1;
}

/**
 * The math span starting at `i` of `src`: `[content start, content end, end of span]`, or
 * null.
 */
function mathSpan(src, i) {
  if (src.startsWith('\\(', i)) {
    const p = src.indexOf('\\)', i + 2);
    return p < 0 ? null : [i + 2, p, p + 2];
  }
  if (src.startsWith('\\[', i)) {
    const p = src.indexOf('\\]', i + 2);
    return p < 0 ? null : [i + 2, p, p + 2];
  }
  if (src.startsWith('$$', i)) {
    const p = src.indexOf('$$', i + 2);
    return p < 0 ? null : [i + 2, p, p + 2];
  }
  if (src[i] === '$') {
    // inline: the next `$` of the same paragraph
    const bodyStart = i + 1;
    const blank = src.indexOf('\n\n', bodyStart);
    const paraEnd = blank < 0 ? src.length : blank;
    const p = src.indexOf('$', bodyStart);
    if (p < 0 || p >= paraEnd) return null;
    if (p === bodyStart) return null;
    return [bodyStart, p, p + 1];
  }
  return null;
}

/**
 * Content of the `{..}` group at or after `pos` (white space skipped):
 * `[content start, content end, position after the closing brace]`, or null.
 */
function group(s, pos, hi) {
  let i = pos;
  while (i < hi && isAsciiWhitespaceCode(s.charCodeAt(i))) i++;
  if (i >= hi || s[i] !== '{') return null;
  const start = i + 1;
  let depth = 1;
  i = start;
  while (i < hi) {
    const ch = s[i];
    if (ch === '\\') i++; // an escaped brace does not count
    else if (ch === '{') depth++;
    else if (ch === '}') {
      depth--;
      if (depth === 0) return [start, i, i + 1];
    }
    i++;
  }
  return null;
}

/** Strip the math source `s[lo..hi]` into `out`. */
function math(s, lo, hi, out) {
  let i = lo;
  while (i < hi) {
    const c = charAt(s, i);
    const n = c.length;
    if (c === '\\') {
      i = command(s, i, hi, out);
    } else if (c === '{' || c === '}' || c === '^' || c === '_') {
      i += n;
    } else if (c === '&' || c === '~' || isWhitespace(c)) {
      out.pushSpace(i, i + n);
      i += n;
    } else {
      out.push(c, i, i + n);
      i += n;
    }
  }
}

/** Handle the command at `s[i]` (a backslash); returns the position after it. */
function command(s, i, hi, out) {
  const after = i + 1;
  if (after >= hi) return hi;
  const d = charAt(s, after);
  if (!isAsciiAlphabetic(d)) {
    const end = after + d.length;
    switch (d) {
      case '\\':
      case ',':
      case ';':
      case ':':
      case ' ':
      case '\n':
      case '\t':
        out.pushSpace(i, end);
        break;
      case '!':
        break;
      case '|':
        out.push('‖', i, end);
        break;
      default:
        out.push(d, i, end);
    }
    return end;
  }
  let end = after;
  while (end < hi && isAsciiAlphabetic(s[end])) end++;
  const name = s.slice(after, end);
  switch (name) {
    case 'frac':
    case 'dfrac':
    case 'tfrac': {
      const a = group(s, end, hi);
      if (a) {
        const b = group(s, a[2], hi);
        if (b) {
          math(s, a[0], a[1], out);
          out.push('/', i, end);
          math(s, b[0], b[1], out);
          return b[2];
        }
      }
      return end;
    }
    case 'stackrel':
    case 'overset':
    case 'underset': {
      const a = group(s, end, hi);
      if (a) {
        const b = group(s, a[2], hi);
        if (b) {
          // base first, then the label
          math(s, b[0], b[1], out);
          out.pushSpace(i, end);
          math(s, a[0], a[1], out);
          return b[2];
        }
      }
      return end;
    }
    case 'tag': {
      const a = group(s, end, hi);
      if (a) {
        out.pushSpace(i, end);
        out.push('(', i, end);
        math(s, a[0], a[1], out);
        out.push(')', i, end);
        return a[2];
      }
      return end;
    }
    case 'begin':
    case 'end': {
      const a = group(s, end, hi);
      if (a) {
        const env = s.slice(a[0], a[1]);
        if (name === 'begin' && (env === 'array' || env === 'tabular' || env === 'alignedat')) {
          const q = group(s, a[2], hi);
          if (q) return q[2];
        }
        return a[2];
      }
      return end;
    }
    case 'hspace':
    case 'vspace':
    case 'phantom':
    case 'hphantom':
    case 'vphantom':
    case 'label': {
      const a = group(s, end, hi);
      return a ? a[2] : end;
    }
    case 'left':
    case 'right':
    case 'bigl':
    case 'bigr':
    case 'big':
    case 'Big':
    case 'bigg':
    case 'Bigg':
    case 'bigm':
    case 'Bigl':
    case 'Bigr':
      return end < hi && s[end] === '.' ? end + 1 : end;
    case 'sqrt':
      out.push('√', i, end);
      return end;
    case 'xrightarrow':
    case 'xlongrightarrow':
      out.push('→', i, end);
      return end;
    case 'xleftarrow':
    case 'xlongleftarrow':
      out.push('←', i, end);
      return end;
    case 'quad':
    case 'qquad':
      out.pushSpace(i, end);
      return end;
    case 'ln':
    case 'log':
    case 'exp':
    case 'min':
    case 'max':
    case 'lim':
    case 'sin':
    case 'cos':
    case 'tan':
    case 'sinh':
    case 'cosh':
    case 'tanh':
    case 'det':
    case 'arg':
      for (const ch of name) out.push(ch, i, end);
      return end;
    default: {
      const sym = symbol(name);
      if (sym !== null) for (const ch of sym) out.push(ch, i, end);
      // text wrappers (`\mathrm`, `\text`, ...) and unknown commands: dropped,
      // the braced content that follows is handled by the caller
      return end;
    }
  }
}

/** Unicode for a symbol command; `\mu` is U+00B5 (micro sign), like the keyboard `µ`. */
const SYMBOLS = new Map([
  ['alpha', 'α'],
  ['beta', 'β'],
  ['gamma', 'γ'],
  ['delta', 'δ'],
  ['epsilon', 'ε'],
  ['varepsilon', 'ε'],
  ['zeta', 'ζ'],
  ['eta', 'η'],
  ['theta', 'θ'],
  ['vartheta', 'θ'],
  ['iota', 'ι'],
  ['kappa', 'κ'],
  ['lambda', 'λ'],
  ['mu', 'µ'],
  ['nu', 'ν'],
  ['xi', 'ξ'],
  ['pi', 'π'],
  ['rho', 'ρ'],
  ['varrho', 'ρ'],
  ['sigma', 'σ'],
  ['tau', 'τ'],
  ['upsilon', 'υ'],
  ['phi', 'φ'],
  ['varphi', 'φ'],
  ['chi', 'χ'],
  ['psi', 'ψ'],
  ['omega', 'ω'],
  ['Gamma', 'Γ'],
  ['Delta', 'Δ'],
  ['Theta', 'Θ'],
  ['Lambda', 'Λ'],
  ['Xi', 'Ξ'],
  ['Pi', 'Π'],
  ['Sigma', 'Σ'],
  ['Upsilon', 'Υ'],
  ['Phi', 'Φ'],
  ['Psi', 'Ψ'],
  ['Omega', 'Ω'],
  ['times', '×'],
  ['cdot', '·'],
  ['bullet', '•'],
  ['pm', '±'],
  ['mp', '∓'],
  ['div', '÷'],
  ['rightarrow', '→'],
  ['to', '→'],
  ['longrightarrow', '→'],
  ['leftarrow', '←'],
  ['longleftarrow', '←'],
  ['leftrightarrow', '↔'],
  ['longleftrightarrow', '↔'],
  ['Rightarrow', '⇒'],
  ['Leftarrow', '⇐'],
  ['rightleftharpoons', '⇌'],
  ['sim', '~'],
  ['approx', '≈'],
  ['equiv', '≡'],
  ['propto', '∝'],
  ['leq', '≤'],
  ['le', '≤'],
  ['geq', '≥'],
  ['ge', '≥'],
  ['neq', '≠'],
  ['ne', '≠'],
  ['ll', '≪'],
  ['gg', '≫'],
  ['circ', '°'],
  ['degree', '°'],
  ['infty', '∞'],
  ['ldots', '…'],
  ['dots', '…'],
  ['cdots', '…'],
  ['int', '∫'],
  ['sum', '∑'],
  ['prod', '∏'],
  ['partial', '∂'],
  ['nabla', '∇'],
  ['in', '∈'],
  ['prime', '′'],
  ['dagger', '†'],
  ['ddagger', '‡'],
  ['emptyset', '∅'],
  ['varnothing', '∅'],
  ['AA', 'Å'],
  ['angstrom', 'Å'],
  ['hbar', 'ħ'],
  ['ell', 'ℓ'],
  ['oplus', '⊕'],
  ['ast', '∗'],
  ['star', '⋆'],
]);

function symbol(name) {
  return SYMBOLS.get(name) ?? null;
}
