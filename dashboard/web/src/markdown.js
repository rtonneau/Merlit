// Markdown of a paper's .lite.md text: marked (raw HTML shown as text, never injected), math
// rendered with KaTeX, figures (`assets/...`) served by /api/papers/<folder>/assets/<file>.
import { Marked } from 'marked';
import katex from 'katex';

const esc = (t) => t.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

// Malformed OCR LaTeX shows as KaTeX's red source text instead of failing the page.
const tex = (src, display) => katex.renderToString(src, { displayMode: display, throwOnError: false, strict: false });

const blockMath = {
  name: 'blockMath',
  level: 'block',
  start: (src) => src.match(/^\$\$/m)?.index,
  tokenizer(src) {
    const m = /^\$\$([\s\S]+?)\$\$[ \t]*(?:\n|$)/.exec(src);
    if (m) return { type: 'blockMath', raw: m[0], text: m[1].trim() };
  },
  renderer: (tok) => `<div class="math-block">${tex(tok.text, true)}</div>\n`,
};

const inlineMath = {
  name: 'inlineMath',
  level: 'inline',
  start: (src) => src.indexOf('$') >= 0 ? src.indexOf('$') : undefined,
  tokenizer(src) {
    const m = /^\$\$((?:\\.|[^\\$])+?)\$\$/.exec(src) || /^\$((?:\\.|[^\\$\n])+?)\$/.exec(src);
    if (m) return { type: 'inlineMath', raw: m[0], text: m[1].trim(), display: m[0].startsWith('$$') };
  },
  renderer: (tok) => tex(tok.text, tok.display),
};

/** A Marked instance for one paper: relative `assets/` image links point at the assets route. */
export function textMarked(folder) {
  const base = `/api/papers/${encodeURIComponent(folder)}/assets/`;
  return new Marked({
    gfm: true,
    extensions: [blockMath, inlineMath],
    renderer: { html: (tok) => esc(tok.text) },
    walkTokens(tok) {
      if (tok.type === 'image' && /^(\.\/)?assets\/[^/\\]+$/.test(tok.href)) {
        tok.href = base + encodeURIComponent(tok.href.replace(/^(\.\/)?assets\//, ''));
      }
    },
  });
}

const MARKER = /^<!-- page (\d+) -->[ \t]*$/;

/** Split a .lite.md at its page markers: [{ page, body }], text before the first marker kept in the first block. */
export function splitPages(text) {
  const pages = [];
  let cur = null;
  let lead = [];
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
