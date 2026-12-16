// What the Log view decides: which entries show, the text that Copy puts on the clipboard, and the count of new errors
// on the tab. Plain functions; the view and the App do the fetching.
import type { LogEntry } from '../generated/api.js';

/** The view reads the Log again this often while it is open. */
export const POLL_MS = 3000;

export interface LogFilter {
  /** Only the errors: entries of kind error, and actions that were refused or failed. */
  errorsOnly: boolean;
  /** The buttons and boxes that sent nothing show only when on. */
  details: boolean;
  /** Matched anywhere in a line, whatever the case; blank matches all. */
  query: string;
}

/** An error entry, or an action that was refused or failed. */
export function isError(e: LogEntry): boolean {
  return e.kind === 'error' || e.outcome === 'refused' || e.outcome === 'failed';
}

/** What the Source column says. */
export const sourceText = (e: LogEntry): string => (e.source === 'agent' ? 'Agent' : 'You');

/** What the Result column says: the outcome of an action, `error` for an error, nothing for a detail. */
export function resultText(e: LogEntry): string {
  if (e.kind === 'error') return 'error';
  return e.outcome ?? '';
}

/** `2026-12-16T10:20:30+01:00` as `2026-12-16 10:20:30`. */
export const timeText = (t: string): string => t.slice(0, 19).replace('T', ' ');

/** The count of an error that came again: `3 times, last 2026-12-16 10:20:30`; empty for one. */
export function countText(e: LogEntry): string {
  return e.count > 1 ? `${String(e.count)} times, last ${timeText(e.last)}` : '';
}

/** The entries to show, in the order given (newest first). */
export function visible(entries: LogEntry[], f: LogFilter): LogEntry[] {
  const q = f.query.trim().toLowerCase();
  return entries.filter((e) => {
    if (e.kind === 'detail' && !f.details) return false;
    if (f.errorsOnly && !isError(e)) return false;
    return q === '' || lineOf(e).toLowerCase().includes(q);
  });
}

/** One entry as a line of tab-separated fields: time, action, source, result, reason, count. */
export function lineOf(e: LogEntry): string {
  return [timeText(e.time), e.name, sourceText(e), resultText(e), e.reason, countText(e)].join('\t');
}

/** What Copy puts on the clipboard: the lines shown, one per entry. */
export function copyText(entries: LogEntry[]): string {
  return entries.map(lineOf).join('\n');
}

/** The newest id of the entries, 0 when there is none. */
export const newestId = (entries: LogEntry[]): number => entries.reduce((m, e) => Math.max(m, e.id), 0);

/**
 * The errors with an id above `seen`. Ids only rise, so a Log trimmed of its old entries still counts right; a mark above
 * the newest id belongs to an older Log, and every error is new.
 */
export function newErrors(entries: LogEntry[], seen: number): number {
  const from = seen > newestId(entries) ? 0 : seen;
  return entries.filter((e) => e.id > from && isError(e)).length;
}

const SEEN = 'logSeen';
const DETAILS = 'logDetails';

/** Kept in the browser as the side bar's state is; storage can be blocked, then it lasts for this page only. */
let seenNow = 0;
let detailsNow = false;

/** The id of the newest entry the Log view has shown. */
export function seenId(): number {
  try {
    const n = Number(localStorage.getItem(SEEN));
    return Number.isInteger(n) && n > 0 ? n : seenNow;
  } catch {
    return seenNow;
  }
}

export function rememberSeen(id: number): void {
  seenNow = id;
  try {
    localStorage.setItem(SEEN, String(id));
  } catch {
    // as above
  }
}

export function detailsShown(): boolean {
  try {
    return localStorage.getItem(DETAILS) === 'on';
  } catch {
    return detailsNow;
  }
}

export function rememberDetails(on: boolean): void {
  detailsNow = on;
  try {
    localStorage.setItem(DETAILS, on ? 'on' : 'off');
  } catch {
    // as above
  }
}
