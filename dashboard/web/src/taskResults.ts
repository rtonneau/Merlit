// Pure helpers for the "make task" buttons (Issues and Tasks views).
// A result is `{name, outcome, reason?}`; outcome is created, exists, skipped or "issue filed".

import type { Generated } from './generated/api.js';

export function resultLine(r: Generated): string {
  return `${r.name}: ${r.outcome}${r.reason ? ' (' + r.reason + ')' : ''}`;
}

export function resultLines(results: Generated[] | null | undefined): string[] {
  return (results || []).map(resultLine);
}

// Only a decided issue can get a task or be marked done.
export const isDecided = (issue: { status: string } | null | undefined): boolean => !!issue && issue.status === 'decided';

// ---- Batch review: the per-file diff of a Change set ----

export interface DiffLine {
  kind: 'same' | 'add' | 'del';
  text: string;
}

// Beyond this many lines on each side of what changed, the lines are shown as removed then added: a
// line-by-line match of two long texts is not worth its cost.
const MATCH_LIMIT = 2000;

const linesOf = (text: string | null): string[] => {
  if (!text) return [];
  const lines = text.split('\n');
  if (lines[lines.length - 1] === '') lines.pop();
  return lines;
};

// The lines of `after` against `before`: what they share, what went (del) and what came (add). A
// missing side (an added or a removed file) is no lines.
export function diffLines(before: string | null, after: string | null): DiffLine[] {
  const a = linesOf(before);
  const b = linesOf(after);
  let head = 0;
  while (head < a.length && head < b.length && a[head] === b[head]) head++;
  let tail = 0;
  while (tail < a.length - head && tail < b.length - head && a[a.length - 1 - tail] === b[b.length - 1 - tail]) tail++;
  const midA = a.slice(head, a.length - tail);
  const midB = b.slice(head, b.length - tail);
  const out: DiffLine[] = a.slice(0, head).map((text) => ({ kind: 'same', text }));
  if (midA.length > MATCH_LIMIT || midB.length > MATCH_LIMIT) {
    out.push(...midA.map((text): DiffLine => ({ kind: 'del', text })), ...midB.map((text): DiffLine => ({ kind: 'add', text })));
  } else {
    // longest common subsequence of the two middles
    const lcs = Array.from({ length: midA.length + 1 }, () => new Array<number>(midB.length + 1).fill(0));
    for (let i = midA.length - 1; i >= 0; i--) {
      for (let j = midB.length - 1; j >= 0; j--) {
        lcs[i][j] = midA[i] === midB[j] ? lcs[i + 1][j + 1] + 1 : Math.max(lcs[i + 1][j], lcs[i][j + 1]);
      }
    }
    let i = 0;
    let j = 0;
    while (i < midA.length || j < midB.length) {
      if (i < midA.length && j < midB.length && midA[i] === midB[j]) {
        out.push({ kind: 'same', text: midA[i] });
        i++;
        j++;
      } else if (i < midA.length && (j === midB.length || lcs[i + 1][j] >= lcs[i][j + 1])) {
        out.push({ kind: 'del', text: midA[i++] });
      } else {
        out.push({ kind: 'add', text: midB[j++] });
      }
    }
  }
  out.push(...a.slice(a.length - tail).map((text): DiffLine => ({ kind: 'same', text })));
  return out;
}

// `1.2 kB`, `37 B`.
export function sizeText(bytes: number | null | undefined): string {
  if (bytes == null) return '-';
  if (bytes < 1000) return `${String(bytes)} B`;
  if (bytes < 1_000_000) return `${(bytes / 1000).toFixed(1)} kB`;
  return `${(bytes / 1_000_000).toFixed(1)} MB`;
}

// The line a Change set's file shows beside its path: what happened to it and how big it is.
export function fileNote(f: { kind: string; generated: boolean; before_bytes: number | null; after_bytes: number | null }): string {
  const size =
    f.kind === 'added' ? sizeText(f.after_bytes) : f.kind === 'removed' ? sizeText(f.before_bytes) : `${sizeText(f.before_bytes)} to ${sizeText(f.after_bytes)}`;
  return `${f.kind}, ${size}${f.generated ? '; regenerated on accept' : ''}`;
}
