// Issue queue: `issues/*.md` (not README.md), and the `.lite.md` passage an issue cites.
// Read side only; port of dashboard/src/issues.rs: keep the two in step. Format:
// issues/README.md.
//
// A `Result` is `{ok: value}` or `{err: message}`; an `Option` is the value or null.

import * as frontmatter from './frontmatter.js';
import { fileNames, isDir, readText } from './files.js';
import { scan } from './papers.js';
import {
  compare,
  isAsciiDigit,
  isControl,
  parseU32,
  splitInclusive,
  trim,
  trimEnd,
  trimStart,
  trimStartNewlines,
} from './text.js';

export const DECISION_HEADING = '## Decision';
/** Characters of text shown when a paper has no page markers. */
const START_CHARS = 3000;

/**
 * A name that is a single plain path component: no separators, no `..`, no drive prefix.
 */
export function safeName(name) {
  if (name === '' || name.startsWith('.') || /[/\\:]/.test(name)) return false;
  for (const ch of name) if (isControl(ch)) return false;
  return true;
}

/** `s.trim_end_matches('\r')` */
function trimEndCr(s) {
  let j = s.length;
  while (j > 0 && s[j - 1] === '\r') j--;
  return s.slice(0, j);
}

function splitTitle(rest) {
  const trimmed = trimStartNewlines(rest);
  const nl = trimmed.indexOf('\n');
  const firstEnd = nl < 0 ? trimmed.length : nl;
  const first = trimEndCr(trimmed.slice(0, firstEnd));
  if (first.startsWith('# ')) {
    return [trim(first.slice(2)), trimStartNewlines(trimmed.slice(firstEnd))];
  }
  return [null, trimmed];
}

/** Split the body into [text before, text after (or null)] the `## Decision` heading. */
function splitDecision(body) {
  let offset = 0;
  let fenced = false; // a line inside a code fence is not a heading
  for (const line of splitInclusive(body)) {
    const t = trimStart(line);
    if (t.startsWith('```') || t.startsWith('~~~')) {
      fenced = !fenced;
    } else if (!fenced && trimEnd(line) === DECISION_HEADING) {
      return [body.slice(0, offset), body.slice(offset + line.length)];
    }
    offset += line.length;
  }
  return [body, null];
}

function field(fm, name) {
  const v = fm.get(name);
  return typeof v === 'string' && v !== '' ? v : null;
}

export function parseIssue(id, doc) {
  const { fm, body: rest0 } = frontmatter.parse(doc);
  if (fm.size === 0) return { err: 'no frontmatter' };
  const status = field(fm, 'status');
  if (status === null) return { err: 'missing `status`' };
  const paper = field(fm, 'paper');
  if (paper === null) return { err: 'missing `paper`' };
  const raisedBy = field(fm, 'task');
  const severity = field(fm, 'severity') ?? 'error';
  const [title, rest] = splitTitle(rest0);
  const [body, decision] = splitDecision(rest);
  return {
    ok: {
      id,
      status,
      paper,
      raised_by: raisedBy,
      // the task generated for the issue is known to the server only
      task: null,
      severity,
      title: title ?? id,
      body: trim(body),
      decision: decision === null ? null : trim(decision),
    },
  };
}

/** `[id, path]` of every `issues/*.md` except README, sorted by id. */
function issueFiles(files) {
  const v = [];
  for (const name of fileNames(files, 'issues')) {
    if (!name.endsWith('.md')) continue;
    if (name.toLowerCase() === 'readme.md') continue;
    v.push([name.slice(0, -3), `issues/${name}`]);
  }
  v.sort((a, b) => compare(a[0], b[0]));
  return v;
}

/**
 * Scan `issues/*.md`; a file that cannot be parsed goes to `errors`. The body of
 * `GET /api/issues`.
 */
export function list(files) {
  const out = { issues: [], errors: [] };
  for (const [id, path] of issueFiles(files)) {
    const r = parseIssue(id, readText(files, path));
    if ('ok' in r) out.issues.push(r.ok);
    else out.errors.push({ id, error: r.err });
  }
  return out;
}

/** One issue, or null (no such file, or it does not parse). */
export function get(files, id) {
  const found = issueFiles(files).find(([i]) => i === id);
  if (!found) return null;
  const r = parseIssue(id, readText(files, found[1]));
  return 'ok' in r ? r.ok : null;
}

/** The paper folder an issue's `paper` field names (a folder name or a key). */
export function resolveFolder(files, paper) {
  if (safeName(paper) && isDir(files, `papers/${paper}`)) return paper;
  const p = scan(files).papers.find((q) => q.key === paper);
  return p ? p.folder : null;
}

/** The PDF page an issue cites: the first "PDF p. N" or "PDF pp. N, ...". */
export function citedPage(text) {
  let from = 0;
  for (;;) {
    const i = text.indexOf('PDF p', from);
    if (i < 0) return null;
    let rest = text.slice(i + 'PDF p'.length);
    from = i + 'PDF p'.length;
    if (rest.startsWith('p')) rest = rest.slice(1);
    if (!rest.startsWith('.')) continue;
    rest = trimStart(rest.slice(1));
    let digits = '';
    for (const ch of rest) {
      if (!isAsciiDigit(ch)) break;
      digits += ch;
    }
    const n = parseU32(digits);
    if (n !== null && n > 0) return n;
  }
}

const MARKER_OPEN = '<!-- page ';
const MARKER_CLOSE = ' -->';

function markerPage(line) {
  const s = trim(line);
  if (!s.startsWith(MARKER_OPEN) || !s.endsWith(MARKER_CLOSE)) return null;
  if (s.length < MARKER_OPEN.length + MARKER_CLOSE.length) return null;
  return parseU32(trim(s.slice(MARKER_OPEN.length, s.length - MARKER_CLOSE.length)));
}

/** Text of every page section: `[page, text from its marker to the next one]`. */
function sections(lite) {
  const marks = []; // [page, marker start, text start]
  let offset = 0;
  for (const line of splitInclusive(lite)) {
    const p = markerPage(line);
    if (p !== null) marks.push([p, offset, offset + line.length]);
    offset += line.length;
  }
  return marks.map((m, k) => {
    const end = k + 1 < marks.length ? marks[k + 1][1] : lite.length;
    return [m[0], trim(lite.slice(m[2], end))];
  });
}

/** The text from `<!-- page N -->` to the next marker; null when there is no such page. */
export function pageText(lite, page) {
  const s = sections(lite).find(([p]) => p === page);
  return s ? s[1] : null;
}

/** The start of the text: the first page section, or the first characters without markers. */
export function startText(lite) {
  const s = sections(lite);
  if (s.length > 0) return s[0][1];
  return Array.from(lite).slice(0, START_CHARS).join('');
}

/** The main `.lite.md` of a paper folder (its path in the map), not the `.si.lite.md`. */
export function litePath(files, folder) {
  if (!safeName(folder)) return null;
  const found = fileNames(files, `papers/${folder}`)
    .filter((n) => n.endsWith('.lite.md') && !n.endsWith('.si.lite.md'))
    .sort(compare);
  return found.length > 0 ? `papers/${folder}/${found[0]}` : null;
}

export function context(files, issue) {
  const pageCited = citedPage(`${issue.title}\n${issue.body}`);
  const folder = resolveFolder(files, issue.paper);
  const path = folder === null ? null : litePath(files, folder);
  const liteFile = path === null ? null : path.slice(path.lastIndexOf('/') + 1);
  const lite = path === null ? '' : (readText(files, path) ?? '');
  const cited = pageCited === null ? null : pageText(lite, pageCited);
  if (cited !== null) {
    return {
      folder,
      lite_file: liteFile,
      page_cited: pageCited,
      page: pageCited,
      passage: cited,
      passage_found: true,
    };
  }
  return {
    folder,
    lite_file: liteFile,
    page_cited: pageCited,
    page: 1,
    passage: startText(lite),
    passage_found: false,
  };
}

/** `GET /api/issues/<id>`: the issue and the passage it cites; null is a 404. */
export function getIssue(files, id) {
  const issue = get(files, id);
  return issue === null ? null : { issue, context: context(files, issue) };
}
