// The Mobile Dashboard's `/api/...`: the Dashboard server's routes answered from the Snapshot.
//
// A request (method, path, query) goes in, `{status, headers, body}` comes out, with the status
// codes, JSON bodies and content types of the Rust server (dashboard/src/main.rs). No
// service-worker global is used here, so the Node tests run it as it is; `sw.js` only turns a
// fetch event into a call to `createService(...).handle` and the result into a `Response`.
//
//   respond(state, method, target)   one answer, synchronous, over a loaded `state`
//   createService(snapshot)          loads the Snapshot lazily, rebuilds when its commit changes
//
// Read routes: the ones of the read core (papers, page, text, search, tags, authors, issues) plus
// the assets of a paper and `/api/health`. Every other method, and the routes that write or
// launch something (card metadata, Open with, rulings, tag and author edits, author Fetch and
// Accept, Tasks, Ingest, PDFs), answer 403: the Mobile Dashboard is read-only. `GET /api/settings`, `/api/tasks` and `/api/viewers` answer empty
// stubs so the shared views that call them on load do not fail.

import * as authors from './core/authors.js';
import * as issues from './core/issues.js';
import * as papers from './core/papers.js';
import * as search from './core/search.js';
import * as tags from './core/tags.js';
import { parseU32 } from './core/text.js';

export const READ_ONLY_MESSAGE = 'read-only on the Mobile Dashboard';

/** The message the page posts to the service worker after a Sync switched the Snapshot. */
export const SNAPSHOT_CHANGED = 'snapshot-changed';

const encoder = new TextEncoder();

/** Content types by extension, as the server's `mime_guess` gives them (plus `.bib`, which it lacks). */
const CONTENT_TYPES = {
  jpeg: 'image/jpeg',
  jpg: 'image/jpeg',
  png: 'image/png',
  gif: 'image/gif',
  webp: 'image/webp',
  svg: 'image/svg+xml',
  md: 'text/markdown',
  bib: 'text/x-bibtex',
  json: 'application/json',
  csv: 'text/csv',
  txt: 'text/plain',
};

/** The content type of a file name, `application/octet-stream` when unknown. */
export function contentType(name) {
  const dot = name.lastIndexOf('.');
  const ext = dot < 0 ? '' : name.slice(dot + 1).toLowerCase();
  return Object.prototype.hasOwnProperty.call(CONTENT_TYPES, ext) ? CONTENT_TYPES[ext] : 'application/octet-stream';
}

function jsonResponse(status, value) {
  return { status, headers: { 'content-type': 'application/json' }, body: JSON.stringify(value) };
}

const errorResponse = (status, message) => jsonResponse(status, { error: message });

const decode = (s) => {
  try {
    return decodeURIComponent(s);
  } catch {
    return s; // an invalid escape stays as written (the server's percent-decoder does the same)
  }
};

/**
 * Split a request target (`/api/x?a=1`, or a full URL) into `{segments, query}`. The parts are
 * split first and decoded after, and not parsed through `URL` (which collapses `%2e%2e`).
 * `query` is a list of `[key, value]`, `+` read as a space.
 */
export function parseTarget(target) {
  let rest = target.replace(/^[a-z][a-z0-9+.-]*:\/\/[^/?#]*/i, '');
  const hash = rest.indexOf('#');
  if (hash >= 0) rest = rest.slice(0, hash);
  const q = rest.indexOf('?');
  const path = q < 0 ? rest : rest.slice(0, q);
  const query = [];
  if (q >= 0) {
    for (const pair of rest.slice(q + 1).split('&')) {
      if (pair === '') continue;
      const eq = pair.indexOf('=');
      const k = eq < 0 ? pair : pair.slice(0, eq);
      const v = eq < 0 ? '' : pair.slice(eq + 1);
      query.push([decode(k.replace(/\+/g, ' ')), decode(v.replace(/\+/g, ' '))]);
    }
  }
  return { segments: path.split('/').slice(1).map(decode), query };
}

/** True when the target is under `/api/`. */
export function isApiRequest(target) {
  const { segments } = parseTarget(target);
  return segments[0] === 'api' && segments.length > 1;
}

/**
 * Read the query parameters of one route as serde would: `spec` maps a name to
 * `{required, parse}`; a bad or repeated value, or a missing required one, gives `{error}`.
 */
function params(query, spec) {
  const out = {};
  for (const [k, v] of query) {
    if (!Object.prototype.hasOwnProperty.call(spec, k)) continue;
    if (k in out) return { error: `duplicate field \`${k}\`` };
    const value = spec[k].parse(v);
    if (value === null) return { error: `invalid value for \`${k}\`: ${v}` };
    out[k] = value;
  }
  for (const [k, s] of Object.entries(spec)) {
    if (s.required && !(k in out)) return { error: `missing field \`${k}\`` };
  }
  return { values: out };
}

const BOOL = { parse: (v) => (v === 'true' ? true : v === 'false' ? false : null) };
const U32 = { parse: parseU32 };
const TEXT = { parse: (v) => v };

const badRequest = (message) => errorResponse(400, `Failed to deserialize query string: ${message}`);

const stubs = {
  settings: { machine: 'mobile', file: '', settings: {}, problems: {}, default_pdfcraft: '' },
  tasks: { tasks: [], errors: [], selection: [] },
  viewers: { viewers: [], last: '' },
};

/** `<papers>/<folder>/<action>`: the actions that write, or launch a program. */
const BLOCKED_PAPER_ACTIONS = new Set(['meta', 'open', 'pdfcraft', 'reveal']);

const readOnly = () => errorResponse(403, READ_ONLY_MESSAGE);

/**
 * Answer one request over a loaded state `{files, manifest, index}` (`index` is a function
 * returning the search index, built on first use). `manifest` may be null: no Snapshot yet.
 */
export function respond(state, method, target) {
  const verb = method.toUpperCase();
  const { segments: s, query } = parseTarget(target);
  if (s[0] !== 'api' || s.length < 2) return errorResponse(404, 'not found');

  // Anything that is not a read is refused, whatever the route.
  if (verb !== 'GET' && verb !== 'HEAD') return readOnly();

  const { files } = state;
  const area = s[1];

  // Routes that write or launch, answered 403 even for a GET (their editors do not exist here).
  if (area === 'papers' && s.length === 4 && BLOCKED_PAPER_ACTIONS.has(s[3])) return readOnly();
  if (area === 'issues' && s.length === 4 && s[3] === 'ruling') return readOnly();
  if (area === 'tasks' && s.length > 2) return readOnly();
  // `/api/tags/<name>`, `/api/authors/<name>`, `/api/authors/fetch` and `/accept` only write.
  if ((area === 'tags' || area === 'authors') && s.length > 2) return readOnly();
  if (area === 'ingest' || area === 'pdf') return readOnly();

  if (area === 'health' && s.length === 2) {
    const m = state.manifest;
    return jsonResponse(200, {
      status: 'ok',
      mode: 'mobile',
      commit: m?.commit ?? null,
      synced_at: m?.syncedAt ?? null,
    });
  }
  if (area === 'settings' && s.length === 2) return jsonResponse(200, stubs.settings);
  if (area === 'tasks' && s.length === 2) return jsonResponse(200, stubs.tasks);
  if (area === 'viewers' && s.length === 2) return jsonResponse(200, stubs.viewers);

  if (area === 'papers') {
    if (s.length === 2) return jsonResponse(200, papers.scan(files));
    if (s.length === 3) {
      const body = papers.getPaper(files, s[2]);
      if (body === null) return errorResponse(404, 'no such paper');
      return jsonResponse('error' in body ? 422 : 200, body);
    }
    if (s.length === 4 && s[3] === 'page') {
      const p = params(query, { page: { required: true, ...U32 }, si: BOOL });
      if (p.error) return badRequest(p.error);
      const body = papers.getPaperPage(files, s[2], p.values.si ?? false, p.values.page);
      return body === null ? errorResponse(404, `no text for page ${p.values.page}`) : jsonResponse(200, body);
    }
    if (s.length === 4 && s[3] === 'text') {
      const p = params(query, { si: BOOL });
      if (p.error) return badRequest(p.error);
      const body = papers.getPaperText(files, s[2], p.values.si ?? false);
      return body === null ? errorResponse(404, 'no such text') : jsonResponse(200, body);
    }
    if (s.length === 5 && s[3] === 'assets') return asset(files, s[2], s[4]);
  }

  if (area === 'search' && s.length === 2) {
    const p = params(query, { q: TEXT, limit: U32 });
    if (p.error) return badRequest(p.error);
    const limit = Math.min(p.values.limit ?? search.SEARCH_LIMIT, search.SEARCH_LIMIT_MAX);
    return jsonResponse(200, search.search(state.index(), p.values.q ?? '', limit));
  }

  if (area === 'tags' && s.length === 2) return jsonResponse(200, tags.getTags(files));
  if (area === 'authors' && s.length === 2) return jsonResponse(200, authors.getAuthors(files));

  if (area === 'issues' && s.length === 2) return jsonResponse(200, issues.list(files));
  if (area === 'issues' && s.length === 3) {
    const body = issues.getIssue(files, s[2]);
    return body === null ? errorResponse(404, 'no such issue') : jsonResponse(200, body);
  }

  return errorResponse(404, 'not found');
}

function asset(files, folder, file) {
  const path = papers.assetPath(files, folder, file);
  if (path === null) return errorResponse(404, 'no such asset');
  const data = files[path];
  return {
    status: 200,
    headers: { 'content-type': contentType(file) },
    body: typeof data === 'string' ? encoder.encode(data) : data,
  };
}

/**
 * The service over a Snapshot (`createSnapshot(storage)`): a worker may be woken with nothing in
 * memory, so the Snapshot is loaded from the storage at the first request and again whenever
 * `refresh()` finds a new commit. Loads never overlap: a `refresh` during a load runs after it.
 *
 *   handle(method, target)  -> Promise<{status, headers, body}>
 *   refresh()               -> Promise<boolean>   true when the state was rebuilt
 */
export function createService(snapshot) {
  let state = null; // {files, manifest, index}
  let loading = Promise.resolve();

  const sameSnapshot = (a, b) => (a?.commit ?? null) === (b?.commit ?? null) && (a?.syncedAt ?? null) === (b?.syncedAt ?? null);

  async function load() {
    // The files and the manifest are two reads: when a Sync switches between them, read again.
    for (let attempt = 0; ; attempt++) {
      const before = await snapshot.manifest();
      const files = await snapshot.files();
      const after = await snapshot.manifest();
      if (attempt >= 3 || sameSnapshot(before, after)) {
        let index = null;
        state = {
          files,
          manifest: after,
          index: () => (index ??= search.buildIndex(files)),
        };
        return;
      }
    }
  }

  /** Run `fn` after every load started before. */
  const queue = (fn) => {
    const run = loading.then(fn);
    loading = run.catch(() => {});
    return run;
  };

  const refresh = () =>
    queue(async () => {
      const m = await snapshot.manifest();
      if (state !== null && sameSnapshot(state.manifest, m)) return false;
      await load();
      return true;
    });

  return {
    refresh,
    async handle(method, target) {
      try {
        if (state === null) await refresh();
        return respond(state, method, target);
      } catch (e) {
        return errorResponse(503, `The Snapshot cannot be read: ${e instanceof Error ? e.message : String(e)}`);
      }
    },
  };
}
