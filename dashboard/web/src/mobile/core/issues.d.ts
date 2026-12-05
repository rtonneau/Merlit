// Types of issues.js: the issue queue and the passage an issue cites (port of dashboard/src/issues.rs, read side).

import type { FileMap } from './files.js';
import type { Result } from './papers.js';

export interface Issue {
  id: string;
  status: string;
  paper: string;
  raised_by: string | null;
  /** The task generated for the issue is known to the server only. */
  task: null;
  severity: string;
  title: string;
  body: string;
  decision: string | null;
}

/** The `.lite.md` passage an issue cites. */
export interface IssueContext {
  folder: string | null;
  lite_file: string | null;
  page_cited: number | null;
  page: number;
  passage: string;
  passage_found: boolean;
}

export const DECISION_HEADING: string;
/** A name that is a single plain path component: no separators, no `..`, no drive prefix. */
export function safeName(name: string): boolean;
export function parseIssue(id: string, doc: string): Result<Issue>;
/** `GET /api/issues` */
export function list(files: FileMap): { issues: Issue[]; errors: { id: string; error: string }[] };
/** One issue, or null (no such file, or it does not parse). */
export function get(files: FileMap, id: string): Issue | null;
/** The paper folder an issue's `paper` field names (a folder name or a key). */
export function resolveFolder(files: FileMap, paper: string): string | null;
/** The PDF page an issue cites: the first "PDF p. N" or "PDF pp. N, ...". */
export function citedPage(text: string): number | null;
/** The text from `<!-- page N -->` to the next marker; null when there is no such page. */
export function pageText(lite: string, page: number): string | null;
/** The start of the text: the first page section, or the first characters without markers. */
export function startText(lite: string): string;
/** The main `.lite.md` of a paper folder (its path in the map), not the `.si.lite.md`. */
export function litePath(files: FileMap, folder: string): string | null;
export function context(files: FileMap, issue: Issue): IssueContext;
/** `GET /api/issues/<id>`: the issue and the passage it cites; null is a 404. */
export function getIssue(files: FileMap, id: string): { issue: Issue; context: IssueContext } | null;
