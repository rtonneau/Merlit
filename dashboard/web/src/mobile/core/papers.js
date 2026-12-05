// Library listing: one entry per `papers/*/card.md`, read from the card
// frontmatter (not INDEX.md). Read-only. Port of dashboard/src/papers.rs (the read side):
// keep the two in step.
//
// A `Result` is `{ok: value}` or `{err: message}`; an `Option` is the value or null.

import * as citations from './citations.js';
import * as frontmatter from './frontmatter.js';
import { dirNames, isFile, readText } from './files.js';
import { litePath, pageText, safeName } from './issues.js';
import { compare, lines, parseI32, parseU32, splitWhitespace, trim } from './text.js';

/** A card author as the database stores it: trimmed, inner white space collapsed (authors.rs `normalise`). */
const normalise = (name) => splitWhitespace(name).join(' ');

function text(fm, name) {
  const v = fm.get(name);
  return typeof v === 'string' && v !== '' ? v : null;
}

/** Build a `Paper` from a card's text, or say why it cannot be. */
export function parseCard(folder, doc) {
  const { fm } = frontmatter.parse(doc);
  if (fm.size === 0) return { err: 'no frontmatter' };
  const key = text(fm, 'key');
  if (key === null) return { err: 'missing `key`' };
  const title = text(fm, 'title');
  if (title === null) return { err: 'missing `title`' };
  let year = null;
  if (fm.has('year')) {
    const y = fm.get('year');
    if (typeof y === 'string') {
      year = parseI32(y);
      if (year === null) return { err: `bad \`year\`: ${y}` };
    } else {
      return { err: 'bad `year`: a list' };
    }
  }
  const t = fm.get('tags');
  let tags = [];
  if (Array.isArray(t)) tags = [...t];
  else if (typeof t === 'string' && t !== '') tags = [t];
  const a = fm.get('authors');
  const authors = Array.isArray(a) ? a.map(normalise) : [];
  return {
    ok: { folder, key, title, year, tags, authors, added: text(fm, 'added') },
  };
}

/**
 * Scan `papers/*\/card.md`. A card that cannot be parsed goes to `errors`; the scan never
 * fails. This is the body of `GET /api/papers`.
 */
export function scan(files) {
  const lib = { papers: [], errors: [] };
  const dirs = dirNames(files, 'papers').sort(compare);
  for (const folder of dirs) {
    const card = readText(files, `papers/${folder}/card.md`);
    if (card === null) continue;
    const r = parseCard(folder, card);
    if ('ok' in r) lib.papers.push(r.ok);
    else lib.errors.push({ folder, error: r.err });
  }
  return lib;
}

function markerPages(t) {
  const pages = [];
  for (const l of lines(t)) {
    const s = trim(l);
    if (!s.startsWith('<!-- page ') || !s.endsWith(' -->')) continue;
    if (s.length < '<!-- page '.length + ' -->'.length) continue;
    const n = parseU32(s.slice('<!-- page '.length, s.length - ' -->'.length));
    if (n !== null) pages.push(n);
  }
  return pages;
}

/** The supplement text of a folder (its repo-relative path), when it exists. */
export function siPath(files, folder) {
  if (!safeName(folder)) return null;
  const p = `papers/${folder}/${folder}.si.lite.md`;
  return isFile(files, p) ? p : null;
}

const baseName = (p) => (p === null ? null : p.slice(p.lastIndexOf('/') + 1));

/**
 * One paper for the paper view: its card, the page indexes of its texts, its bibliography and
 * its citations inside the base (`citations.js`).
 * Null when the folder is not a plain name or has no card; `{err}` when the card cannot be
 * read; else `{ok: Detail}`.
 */
export function detail(files, folder) {
  if (!safeName(folder)) return null;
  const card = readText(files, `papers/${folder}/card.md`);
  if (card === null) return null;
  const parsed = parseCard(folder, card);
  if ('err' in parsed) return { err: parsed.err };
  const { body } = frontmatter.parse(card);
  const lite = litePath(files, folder);
  const si = siPath(files, folder);
  const pages = (p) => (p === null ? [] : markerPages(readText(files, p) ?? ''));
  return {
    ok: {
      paper: parsed.ok,
      card: trim(body),
      lite_file: baseName(lite),
      pages: pages(lite),
      si_file: baseName(si),
      si_pages: pages(si),
      references: readText(files, `papers/${folder}/assets/references.md`),
      citations: citations.forPaper(files, citations.basePapers(files), folder),
    },
  };
}

/** The text of one page of the main text (or of the supplement); null when missing. */
export function page(files, folder, si, pageNo) {
  const path = si ? siPath(files, folder) : litePath(files, folder);
  if (path === null) return null;
  return pageText(readText(files, path), pageNo);
}

/** The whole main text (or supplement) of a paper: `[file name, body]`; null when missing. */
export function fullText(files, folder, si) {
  const path = si ? siPath(files, folder) : litePath(files, folder);
  if (path === null) return null;
  return [baseName(path), readText(files, path)];
}

/**
 * A file directly under `papers/<folder>/assets/` (a figure): its path in the map; null when
 * either name is not a plain file name or the file is not in the map.
 */
export function assetPath(files, folder, file) {
  if (!safeName(folder) || !safeName(file)) return null;
  const path = `papers/${folder}/assets/${file}`;
  return isFile(files, path) ? path : null;
}

// Bodies of the endpoints, as the axum handlers build them; null is a 404.

/** `GET /api/papers/<folder>`: the Detail, or `{error}` for an unreadable card (a 422). */
export function getPaper(files, folder) {
  const d = detail(files, folder);
  if (d === null) return null;
  if ('err' in d) return { error: `cannot read the card: ${d.err}` };
  return d.ok;
}

/** `GET /api/papers/<folder>/page?page=N[&si=true]` */
export function getPaperPage(files, folder, si, pageNo) {
  const text = page(files, folder, si, pageNo);
  return text === null ? null : { page: pageNo, si, text };
}

/** `GET /api/papers/<folder>/text[?si=true]` */
export function getPaperText(files, folder, si) {
  const t = fullText(files, folder, si);
  return t === null ? null : { si, file: t[0], text: t[1] };
}

