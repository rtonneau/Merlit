// What the page frame decides: which layout (the App window or a browser tab), and the colour of the counts.
import type { AppWindowHost } from '../appWindow.js';

/** Both have the nav bar; the App window has the counts in a status bar at the bottom, a browser tab in the nav bar. */
export type Layout = 'bar' | 'header';

/** The layout of this page. The App window is the one that has `window.ipc` (appWindow.ts). */
export function layoutOf(host: AppWindowHost = window as unknown as AppWindowHost): Layout {
  return host.ipc ? 'bar' : 'header';
}

/** Open issues, and how many of them are errors; null while unknown. */
export type IssueCount = { open: number; errors: number } | null;

/** The colour of the Issues count: red when an open issue is an error, green when none, neutral while unknown. */
export function issueTone(issues: IssueCount): 'unknown' | 'error' | 'ok' {
  if (issues == null) return 'unknown';
  return issues.errors > 0 ? 'error' : 'ok';
}

/** The tooltip of the Issues count. */
export function issueTitle(issues: IssueCount): string {
  if (issues == null) return '';
  return issues.errors > 0 ? `${String(issues.errors)} open error issue(s)` : 'no open error issue';
}
