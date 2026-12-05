// The Mobile Dashboard's `/api/...`: the Dashboard server's routes answered from the Snapshot.
//
// A request (method, path, query) goes in, `{status, headers, body}` comes out, with the status
// codes, JSON bodies and content types of the Rust server (dashboard/src/main.rs). No
// service-worker global is used here, so the Node tests run it as it is; `worker/sw.ts` only turns a
// fetch event into a call to `createService(...).handle` and the result into a `Response`.
//
//   respond(state, method, target)   one answer, synchronous, over a loaded `state`
//   createService(snapshot)          loads the Snapshot lazily, rebuilds when its commit changes
//
// Read routes: the ones of the read core (papers, paper, page, text, search, tags, authors, issues)
// plus the assets of a paper and `/api/health`. Every other method, and the routes that write or
// launch something (card metadata, Open with, rulings, tag and author edits, author Fetch and
// Accept, Tasks, Ingest, PDFs), answer 403: the Mobile Dashboard is read-only. `GET /api/settings`, `/api/tasks` and `/api/viewers` answer empty
// stubs so the shared views that call them on load do not fail.
//
// Every read route of the core (papers, paper, page, text, search, tags, authors, issues: `usesCore`)
// is answered by a `ReadCore`, the wasm build of crates/core (worker/wasm.ts): a `Core` built from
// the Snapshot's files by the `CoreLoader` given to `createService`, one per loaded Snapshot, built
// at the first request that needs it, freed when a Sync replaces the Snapshot. Its search index is
// built at the first search and kept for the next ones, so a new Snapshot (a new Core) rebuilds it.
// When the core cannot be built (the wasm missing or refusing to load) those routes answer 503
// `{error}` naming the cause, never a wrong or empty body; the other routes are not affected.

import type { FileMap, Manifest, Snapshot } from '../snapshot/index.js';
import type { Core } from '../worker/wasm.js';
import { isControl, parseU32, parseUsizeClamped } from './text.js';

/** One answer: the status, the headers and the body (text for JSON, bytes for an asset). */
export interface ApiResponse {
  status: number;
  headers: Record<string, string>;
  body: string | Uint8Array<ArrayBuffer>;
}

/** The part of the wasm `Core` the service calls: grows as domains move over. */
export type ReadCore = Pick<Core, 'papers' | 'paper' | 'page' | 'text' | 'search' | 'tags' | 'authors' | 'issues' | 'issue' | 'free'>;

/** Builds the read core over the files of a Snapshot (worker/wasm.ts `loadCore` + `coreFromFiles`). */
export type CoreLoader = (files: FileMap) => Promise<ReadCore>;

/**
 * A loaded Snapshot: its files, its manifest (null: none yet) and the wasm read core (null until
 * the first request of a route that needs it built it).
 */
export interface ServiceState {
  files: FileMap;
  manifest: Manifest | null;
  core: ReadCore | null;
}

/** The service over a Snapshot. */
export interface Service {
  /** Rebuild the state when the Snapshot changed; true when it was rebuilt. */
  refresh: () => Promise<boolean>;
  handle: (method: string, target: string) => Promise<ApiResponse>;
}

export const READ_ONLY_MESSAGE = 'read-only on the Mobile Dashboard';

/** The message the page posts to the service worker after a Sync switched the Snapshot. */
export const SNAPSHOT_CHANGED = 'snapshot-changed';

const encoder = new TextEncoder();

/** Content types by extension, as the server's `mime_guess` gives them (plus `.bib`, which it lacks). */
const CONTENT_TYPES: Record<string, string> = {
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
export function contentType(name: string): string {
  const dot = name.lastIndexOf('.');
  const ext = dot < 0 ? '' : name.slice(dot + 1).toLowerCase();
  return Object.prototype.hasOwnProperty.call(CONTENT_TYPES, ext) ? CONTENT_TYPES[ext] : 'application/octet-stream';
}

function jsonResponse(status: number, value: unknown): ApiResponse {
  return { status, headers: { 'content-type': 'application/json' }, body: JSON.stringify(value) };
}

const errorResponse = (status: number, message: string): ApiResponse => jsonResponse(status, { error: message });

const decode = (s: string): string => {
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
export function parseTarget(target: string): { segments: string[]; query: [string, string][] } {
  let rest = target.replace(/^[a-z][a-z0-9+.-]*:\/\/[^/?#]*/i, '');
  const hash = rest.indexOf('#');
  if (hash >= 0) rest = rest.slice(0, hash);
  const q = rest.indexOf('?');
  const path = q < 0 ? rest : rest.slice(0, q);
  const query: [string, string][] = [];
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
export function isApiRequest(target: string): boolean {
  const { segments } = parseTarget(target);
  return segments[0] === 'api' && segments.length > 1;
}

/** One query parameter of a route: `parse` gives the value, or null when it is invalid. */
interface ParamSpec<T = unknown> {
  required?: boolean;
  parse: (v: string) => T | null;
}

/** The values `params` read for a spec: each is there only when the query had it. */
type ParamValues<S extends Record<string, ParamSpec>> = {
  [K in keyof S]?: S[K] extends ParamSpec<infer T> ? T : never;
};

/**
 * Read the query parameters of one route as serde would: `spec` maps a name to
 * `{required, parse}`; a bad or repeated value, or a missing required one, gives `{error}`.
 */
function params<S extends Record<string, ParamSpec>>(
  query: [string, string][],
  spec: S,
): { error: string } | { values: ParamValues<S> } {
  const out: Record<string, unknown> = {};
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
  return { values: out as ParamValues<S> };
}

const BOOL: ParamSpec<boolean> = { parse: (v) => (v === 'true' ? true : v === 'false' ? false : null) };
const U32: ParamSpec<number> = { parse: parseU32 };
const TEXT: ParamSpec<string> = { parse: (v) => v };

const badRequest = (message: string): ApiResponse => errorResponse(400, `Failed to deserialize query string: ${message}`);

const stubs = {
  settings: { machine: 'mobile', file: '', settings: {}, problems: {}, default_pdfcraft: '' },
  tasks: { tasks: [], errors: [], selection: [] },
  viewers: { viewers: [], last: '' },
};

/** `<papers>/<folder>/<action>`: the actions that write, or launch a program. */
const BLOCKED_PAPER_ACTIONS = new Set(['meta', 'open', 'pdfcraft', 'reveal']);

const readOnly = (): ApiResponse => errorResponse(403, READ_ONLY_MESSAGE);

/** The `/api/<area>` lists answered by the wasm core besides papers and issues (`/api/<area>`). */
const CORE_AREAS = new Set(['tags', 'authors', 'search']);

/** The query of `/api/search`. */
/** `limit` of `/api/search` is a `usize` on the server: values above u32 are valid there. */
const SEARCH_PARAMS = { q: TEXT, limit: { parse: parseUsizeClamped } satisfies ParamSpec<number> };

/** The query of `/api/papers/<folder>/page`. */
const PAGE_PARAMS = { page: { required: true, ...U32 }, si: BOOL };
/** The query of `/api/papers/<folder>/text`. */
const TEXT_PARAMS = { si: BOOL };

/**
 * True when answering this request needs the wasm core (`ensureCore` before `respond`): a read of
 * a list, a paper, its page or its text, a search, or an issue, with a query that parses (a bad one is a
 * 400 from `respond`, with or without the core).
 */
export function usesCore(method: string, target: string): boolean {
  const verb = method.toUpperCase();
  if (verb !== 'GET' && verb !== 'HEAD') return false;
  const { segments: s, query } = parseTarget(target);
  if (s[0] !== 'api') return false;
  if (s.length === 2) {
    if (s[1] === 'search') return 'values' in params(query, SEARCH_PARAMS);
    return CORE_AREAS.has(s[1]) || s[1] === 'papers' || s[1] === 'issues';
  }
  if (s.length === 3) return s[1] === 'papers' || s[1] === 'issues';
  if (s[1] === 'papers' && s.length === 4 && s[3] === 'page') return 'values' in params(query, PAGE_PARAMS);
  if (s[1] === 'papers' && s.length === 4 && s[3] === 'text') return 'values' in params(query, TEXT_PARAMS);
  return false;
}

/**
 * An answer from a call of the wasm core: 200 JSON, or 404 `{error: missing}` when the core found
 * nothing (undefined); `status` may pick another code for a body (the 422 of an unreadable card).
 * A missing core or a failed call is a 5xx `{error}`.
 */
function fromCore<T>(
  state: ServiceState,
  call: (core: ReadCore) => T | undefined,
  missing = 'not found',
  status: (body: T) => number = () => 200,
): ApiResponse {
  if (state.core === null) return errorResponse(503, 'The read core (wasm) is not loaded');
  try {
    const body = call(state.core);
    return body === undefined ? errorResponse(404, missing) : jsonResponse(status(body), body);
  } catch (e) {
    return errorResponse(500, `The read core (wasm) failed: ${e instanceof Error ? e.message : String(e)}`);
  }
}

/**
 * Answer one request over a loaded state `{files, manifest, core}`. `manifest` may be null: no Snapshot yet.
 */
export function respond(state: ServiceState, method: string, target: string): ApiResponse {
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
    if (s.length === 2) return fromCore(state, (c) => c.papers());
    if (s.length === 3) return fromCore(state, (c) => c.paper(s[2]), 'no such paper', (b) => ('error' in b ? 422 : 200));
    if (s.length === 4 && s[3] === 'page') {
      const p = params(query, PAGE_PARAMS);
      if ('error' in p) return badRequest(p.error);
      const page = p.values.page as number; // required: present when there is no error
      return fromCore(state, (c) => c.page(s[2], p.values.si ?? false, page), `no text for page ${String(page)}`);
    }
    if (s.length === 4 && s[3] === 'text') {
      const p = params(query, TEXT_PARAMS);
      if ('error' in p) return badRequest(p.error);
      return fromCore(state, (c) => c.text(s[2], p.values.si ?? false), 'no such text');
    }
    if (s.length === 5 && s[3] === 'assets') return asset(files, s[2], s[4]);
  }

  if (area === 'search' && s.length === 2) {
    const p = params(query, SEARCH_PARAMS);
    if ('error' in p) return badRequest(p.error);
    // `limit` is a valid u32 here (parseUsizeClamped): the core defaults it to 50 and caps it at 500
    return fromCore(state, (c) => c.search(p.values.q ?? '', p.values.limit));
  }

  if (area === 'tags' && s.length === 2) return fromCore(state, (c) => c.tags());
  if (area === 'authors' && s.length === 2) return fromCore(state, (c) => c.authors());

  if (area === 'issues' && s.length === 2) return fromCore(state, (c) => c.issues());
  if (area === 'issues' && s.length === 3) return fromCore(state, (c) => c.issue(s[2]), 'no such issue');

  return errorResponse(404, 'not found');
}

/**
 * A name that is a single plain path component: no separators, no `..`, no drive prefix, no
 * control character (the Core crate's `issues::safe_name`).
 */
export function safeName(name: string): boolean {
  if (name === '' || name.startsWith('.') || /[/\\:]/.test(name)) return false;
  for (const ch of name) if (isControl(ch)) return false;
  return true;
}

/** A file directly under `papers/<folder>/assets/`: its path in the map; null when either name is not plain or it is not there. */
export function assetPath(files: FileMap, folder: string, file: string): string | null {
  if (!safeName(folder) || !safeName(file)) return null;
  const path = `papers/${folder}/assets/${file}`;
  return Object.prototype.hasOwnProperty.call(files, path) ? path : null;
}

function asset(files: FileMap, folder: string, file: string): ApiResponse {
  const path = assetPath(files, folder, file);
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
 * `loadCore` builds the wasm read core of a loaded state, when a request first needs it.
 *
 *   handle(method, target)  -> Promise<{status, headers, body}>
 *   refresh()               -> Promise<boolean>   true when the state was rebuilt
 */
export function createService(snapshot: Snapshot, loadCore: CoreLoader): Service {
  let state: ServiceState | null = null;
  let loading: Promise<unknown> = Promise.resolve();

  const sameSnapshot = (a: Manifest | null, b: Manifest | null): boolean => (a?.commit ?? null) === (b?.commit ?? null) && (a?.syncedAt ?? null) === (b?.syncedAt ?? null);

  async function load(): Promise<void> {
    // The files and the manifest are two reads: when a Sync switches between them, read again.
    for (let attempt = 0; ; attempt++) {
      const before = await snapshot.manifest();
      const files = await snapshot.files();
      const after = await snapshot.manifest();
      if (attempt >= 3 || sameSnapshot(before, after)) {
        const old = state;
        state = {
          files,
          manifest: after,
          core: null,
        };
        old?.core?.free(); // the new state builds its own at its first core request
        return;
      }
    }
  }

  /** Run `fn` after every load started before. */
  const queue = <T>(fn: () => Promise<T>): Promise<T> => {
    const run = loading.then(fn);
    loading = run.catch(() => {});
    return run;
  };

  const refresh = (): Promise<boolean> =>
    queue(async () => {
      const m = await snapshot.manifest();
      if (state !== null && sameSnapshot(state.manifest, m)) return false;
      await load();
      return true;
    });

  /** The core builds in flight, by state: a request that arrives during a build waits for the same one. */
  const building = new WeakMap<ServiceState, Promise<void>>();

  /** Build the wasm core of `st` once; a failed build is forgotten, so the next request retries. */
  function ensureCore(st: ServiceState): Promise<void> {
    if (st.core !== null) return Promise.resolve();
    let build = building.get(st);
    if (build === undefined) {
      build = loadCore(st.files).then(
        (core) => {
          building.delete(st);
          if (state === st) st.core = core;
          else core.free(); // a Sync replaced the state while the core was built: it is not needed
        },
        (e: unknown) => {
          building.delete(st);
          throw e;
        },
      );
      building.set(st, build);
    }
    return build;
  }

  async function handle(method: string, target: string): Promise<ApiResponse> {
    let st: ServiceState;
    try {
      if (state === null) await refresh();
      st = state as ServiceState; // set by `refresh` above, or it threw
    } catch (e) {
      return errorResponse(503, `The Snapshot cannot be read: ${e instanceof Error ? e.message : String(e)}`);
    }
    if (usesCore(method, target)) {
      try {
        await ensureCore(st);
      } catch (e) {
        return errorResponse(503, `The read core (wasm) cannot be loaded: ${e instanceof Error ? e.message : String(e)}`);
      }
      // a Sync replaced the state during the build: answer from the new one, which builds its own core
      if (state !== st) return handle(method, target);
    }
    try {
      return respond(st, method, target);
    } catch (e) {
      return errorResponse(503, `The Snapshot cannot be read: ${e instanceof Error ? e.message : String(e)}`);
    }
  }

  return { refresh, handle };
}
