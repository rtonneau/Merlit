// Markdown of a paper's .lite.md text: marked (raw HTML shown as text, never injected), math
// rendered with KaTeX, figures (`assets/...`) served by /api/papers/<folder>/assets/<file>.
import { Marked, type MarkedExtension, type Token, type Tokens, type TokenizerExtension } from 'marked';
import katex from 'katex';

const esc = (t: string): string => t.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

// Malformed OCR LaTeX shows as KaTeX's red source text instead of failing the page.
const tex = (src: string, display: boolean): string =>
  katex.renderToString(src, { displayMode: display, throwOnError: false, strict: false });

// The fields the math tokens carry (marked types extension tokens as Tokens.Generic).
interface MathToken {
  text: string;
  display?: boolean;
}

const blockMath: TokenizerExtension = {
  name: 'blockMath',
  level: 'block',
  start: (src) => src.match(/^\$\$/m)?.index,
  tokenizer(src) {
    const m = /^\$\$([\s\S]+?)\$\$[ \t]*(?:\n|$)/.exec(src);
    if (m) return { type: 'blockMath', raw: m[0], text: m[1].trim() };
    return undefined;
  },
};

const blockMathRenderer = (tok: Tokens.Generic): string => {
  const t = tok as unknown as MathToken;
  return `<div class="math-block">${tex(t.text, true)}</div>\n`;
};

const inlineMath: TokenizerExtension = {
  name: 'inlineMath',
  level: 'inline',
  start: (src) => (src.indexOf('$') >= 0 ? src.indexOf('$') : undefined),
  tokenizer(src) {
    const m = /^\$\$((?:\\.|[^\\$])+?)\$\$/.exec(src) || /^\$((?:\\.|[^\\$\n])+?)\$/.exec(src);
    if (m) return { type: 'inlineMath', raw: m[0], text: m[1].trim(), display: m[0].startsWith('$$') };
    return undefined;
  },
};

const inlineMathRenderer = (tok: Tokens.Generic): string => {
  const t = tok as unknown as MathToken;
  return tex(t.text, t.display === true);
};

const ASSET_HREF = /^(\.\/)?assets\/[^/\\]+$/;

/** A Marked instance for one paper: relative `assets/` image links point at the assets route. */
export function textMarked(folder: string): Marked {
  const base = `/api/papers/${encodeURIComponent(folder)}/assets/`;
  const options: MarkedExtension = {
    gfm: true,
    extensions: [
      { ...blockMath, renderer: blockMathRenderer },
      { ...inlineMath, renderer: inlineMathRenderer },
    ] as MarkedExtension['extensions'],
    renderer: { html: (tok) => esc(tok.text) },
    walkTokens(tok: Token) {
      if (tok.type === 'image') {
        const img = tok as Tokens.Image;
        if (ASSET_HREF.test(img.href)) {
          img.href = base + encodeURIComponent(img.href.replace(/^(\.\/)?assets\//, ''));
        }
      }
    },
  };
  return new Marked(options);
}

const MARKER = /^<!-- page (\d+) -->[ \t]*$/;

/** Split a .lite.md at its page markers: [{ page, body }], text before the first marker kept in the first block. */
export function splitPages(text: string): { page: number; body: string }[] {
  const pages: { page: number; lines: string[] }[] = [];
  let cur: { page: number; lines: string[] } | null = null;
  const lead: string[] = [];
  for (const line of text.split(/\r?\n/)) {
    const m = MARKER.exec(line.trim());
    if (m) {
      cur = { page: Number(m[1]), lines: cur ? [] : lead };
      pages.push(cur);
    } else (cur ? cur.lines : lead).push(line);
  }
  if (!pages.length && lead.join('').trim()) pages.push({ page: 1, lines: lead });
  return pages.map((p) => ({ page: p.page, body: p.lines.join('\n') }));
}
