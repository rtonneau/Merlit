// The paragraphs of a bibliography, as Word's XML. Word takes a bibliography written at once in half a second, where
// three hundred entries written one by one take it some ten, and more each time.
import { lookOf, textOf, type Changes, type Lines } from './document.js';
import type { Look } from '../generated/api.js';
import type { Run } from './service.js';

/** A line of a bibliography without its number, which stands before a tab. */
export const unnumbered = (line: string): string => line.slice(line.indexOf('\t') + 1);

/** The old and the new number of a line of which nothing else changes; null: more of it changes. */
export function renumbered(old: string, next: string): [string, string] | null {
  const [a, b] = [old, next].map((line) => line.slice(0, Math.max(line.indexOf('\t'), 0)));
  return a && b && unnumbered(old) === unnumbered(next) ? [a, b] : null;
}

/** For each new line of a bibliography, the old paragraph that becomes it; null: a new paragraph. The others are to be
 * deleted. A paragraph keeps its work where it can, so that the user's formatting stays and little is written. The
 * first line always has an old paragraph, since Word puts a new one in front of it before the bibliography. */
export function paragraphsFor(old: string[], next: string[]): (number | null)[] {
  const [a, b] = [old.map(unnumbered), next.map(unnumbered)];
  // the longest common subsequence: `common[i][j]` is its length from `a[i]` and `b[j]` on
  const common = Array.from({ length: a.length + 1 }, () => new Array<number>(b.length + 1).fill(0));
  for (let i = a.length - 1; i >= 0; i--) {
    for (let j = b.length - 1; j >= 0; j--) common[i][j] = a[i] === b[j] ? common[i + 1][j + 1] + 1 : Math.max(common[i + 1][j], common[i][j + 1]);
  }
  const out: (number | null)[] = [];
  let [i, j] = [0, 0];
  while (j < b.length) {
    if (i < a.length && a[i] === b[j]) {
      out.push(i++);
      j++;
      continue;
    }
    // up to the next common line, old paragraphs become new lines one by one
    const [from, to] = [i, j];
    while (i < a.length && j < b.length && a[i] !== b[j]) {
      if (common[i + 1][j] >= common[i][j + 1]) i++;
      else j++;
    }
    if (i === a.length || j === b.length) [i, j] = [a.length, b.length];
    for (let n = 0; n < j - to; n++) out.push(from + n < i ? from + n : null);
  }
  const first = out.findIndex((n) => n !== null);
  if (first > 0) [out[0], out[first]] = [out[first], null];
  return out;
}

const W = 'http://schemas.openxmlformats.org/wordprocessingml/2006/main';
const PKG = 'http://schemas.microsoft.com/office/2006/xmlPackage';

/** The XML of a bibliography as `xml`, its XML now, becomes the one of `change`. `old`: the text of its paragraphs. */
export function rewritten(xml: string, old: string[], change: NonNullable<Changes['bibliography']>): string {
  const { lines, anew, hanging } = change;
  const looks = new Map(change.looks);
  return withParagraphs(xml, (body) => {
    const content = body.getElementsByTagNameNS(W, 'sdtContent').item(0) ?? body;
    const paragraphs = Array.from(content.children).filter((e) => e.namespaceURI === W && e.localName === 'p');
    if (paragraphs.length !== old.length) throw new Error('the bibliography holds something else than paragraphs, such as a table. Delete it and insert it again.');
    // an empty one shows a hint, in a form of its own
    paragraphs.forEach((p, i) => {
      if (old[i] === '') p.replaceChildren(...Array.from(p.children).filter((e) => e.localName === 'pPr'));
    });
    const from = paragraphsFor(old, lines.map(textOf));
    // the paragraph before, and what the style made of its whole text
    let [like] = paragraphs;
    let look = looks.get(old[0]) ?? [];
    const made = lines.map((runs, i) => {
      const at = from[i];
      if (at !== null) {
        like = paragraphs[at];
        look = looks.get(old[at]) ?? [];
        const number = anew ? null : renumbered(old[at], textOf(runs));
        if (number) renumber(like, number);
        if (number || (!anew && old[at] === textOf(runs))) return like;
      }
      like = paragraphOf(like, runs, at === null, look);
      look = lookOf(runs);
      return like;
    });
    if (hanging !== null) for (const p of made) indent(p, hanging);
    return made;
  });
}

const INDENT = { left: '720', hanging: '720' };
/** What has to stand behind the indent in the properties of a paragraph. */
const AFTER = ['contextualSpacing', 'mirrorIndents', 'suppressOverlap', 'jc', 'textDirection', 'textAlignment', 'textboxTightWrap', 'outlineLvl', 'divId', 'cnfStyle', 'rPr', 'sectPr', 'pPrChange'];

/** Give a paragraph our indent, or take it away. One that the user gave it stays. */
function indent(paragraph: Element, hanging: boolean): void {
  const child = (of: Element, names: string[]): Element | undefined => Array.from(of.children).find((e) => names.includes(e.localName));
  const form = child(paragraph, ['pPr']) ?? paragraph.insertBefore(make(paragraph, 'pPr'), paragraph.firstChild);
  const now = child(form, ['ind']);
  if (hanging && !now) form.insertBefore(make(paragraph, 'ind', INDENT), child(form, AFTER) ?? null);
  if (hanging || !now) return;
  const value = (name: string): string | null => now.getAttributeNS(W, name);
  if ((value('left') ?? value('start')) === INDENT.left && value('hanging') === INDENT.hanging) now.remove();
}

/** The XML of a new bibliography; `xml`: that of any place in the document, for its styles. */
export function newBibliography(xml: string, lines: Lines, hanging: boolean): string {
  return withParagraphs(xml, (body) => {
    const like = make(body, 'p');
    if (hanging) like.appendChild(make(body, 'pPr')).appendChild(make(body, 'ind', INDENT));
    return lines.map((runs) => paragraphOf(like, runs, true, []));
  });
}

/** Word's XML `xml` with these paragraphs as its whole text, and an empty one behind them: Word puts the last one into
 * the paragraph that is there, which keeps its own form, so that one is to be deleted afterwards. */
function withParagraphs(xml: string, paragraphs: (body: Element) => Element[]): string {
  const doc = new DOMParser().parseFromString(xml, 'application/xml');
  const part = Array.from(doc.getElementsByTagNameNS(PKG, 'part')).find((p) => p.getAttributeNS(PKG, 'name') === '/word/document.xml');
  const body = part?.getElementsByTagNameNS(W, 'body').item(0);
  if (!body) throw new Error('Word gave the text of the bibliography in a form that Merlit cannot read');
  const made = paragraphs(body);
  const section = Array.from(body.children).filter((e) => e.localName === 'sectPr');
  body.replaceChildren(...made, make(body, 'p'), ...section);
  return new XMLSerializer().serializeToString(doc);
}

function make(near: Element, name: string, values: Record<string, string> = {}): Element {
  const made = near.ownerDocument.createElementNS(W, `w:${name}`);
  for (const [key, value] of Object.entries(values)) made.setAttributeNS(W, `w:${key}`, value);
  return made;
}

/** Put another number in front of a paragraph. */
function renumber(paragraph: Element, [old, next]: [string, string]): void {
  let left = old.length;
  let put = next;
  for (const t of Array.from(paragraph.getElementsByTagNameNS(W, 't'))) {
    const text = t.textContent;
    const cut = Math.min(left, text.length);
    t.textContent = put + text.slice(cut);
    put = '';
    left -= cut;
    if (left === 0) return;
  }
}

const FORMS = [
  ['bold', ['b', 'bCs']],
  ['italic', ['i', 'iCs']],
  ['small_caps', ['smallCaps']],
  ['superscript', ['vertAlign']],
] as const;
/** What has to stand behind `vertAlign`. */
const LAST = ['rtl', 'cs', 'em', 'lang', 'eastAsianLayout', 'specVanish', 'oMath'];

/** A paragraph of `runs` in the form of `like`. What all of the text of `like` has is the user's and stays, beside what
 * a run asks for, but for `look`, which the style gave it; `other`: the paragraph is another one. */
function paragraphOf(like: Element, runs: Run[], other: boolean, look: Look[]): Element {
  const paragraph = like.cloneNode(false) as Element;
  // the ids of a paragraph are its own
  if (other) for (const { name } of Array.from(paragraph.attributes)) if (/:(paraId|textId)$/.test(name)) paragraph.removeAttribute(name);
  const form = Array.from(like.children).find((e) => e.localName === 'pPr');
  if (form) paragraph.appendChild(form.cloneNode(true));
  const texts = Array.from(like.getElementsByTagNameNS(W, 'r')).filter((r) => r.getElementsByTagNameNS(W, 't').length > 0);
  const looks = texts.map((r) => Array.from(r.children).find((e) => e.localName === 'rPr'));
  const base = (looks[0]?.cloneNode(true) as Element | undefined) ?? make(like, 'rPr');
  for (const [name, names] of FORMS) {
    if (!look.includes(name) && looks.every((l) => l && Array.from(l.children).some((e) => e.localName === names[0]))) continue;
    for (const e of Array.from(base.children)) if ((names as readonly string[]).includes(e.localName)) e.remove();
  }
  for (const run of runs) {
    const own = base.cloneNode(true) as Element;
    const has = (names: readonly string[]): Element[] => Array.from(own.children).filter((e) => names.includes(e.localName));
    // the order of these is fixed: the font, bold, italic, small capitals, ..., superscript
    let after = has(['rStyle', 'rFonts']).at(-1);
    for (const [name, names] of FORMS) {
      if (run[name] && has(names).length === 0) {
        if (name === 'superscript') own.insertBefore(make(like, 'vertAlign', { val: 'superscript' }), has(LAST).at(0) ?? null);
        else own.insertBefore(make(like, names[0]), after ? after.nextSibling : own.firstChild);
      }
      after = has(names).at(-1) ?? after;
    }
    const made = make(like, 'r');
    if (own.hasChildNodes()) made.appendChild(own);
    // XML cannot hold control characters
    // eslint-disable-next-line no-control-regex
    run.text.replace(/[\x00-\x08\x0b-\x1f]/g, '').split('\t').forEach((text, i) => {
      if (i > 0) made.appendChild(make(like, 'tab'));
      if (!text) return;
      const t = made.appendChild(make(like, 't'));
      t.setAttribute('xml:space', 'preserve');
      t.textContent = text;
    });
    paragraph.appendChild(made);
  }
  return paragraph;
}
