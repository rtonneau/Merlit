// Pure helpers for the "make task" buttons (Issues and Tasks views).
// A result is `{name, outcome, reason?}`; outcome is created, exists, skipped or "issue filed".

export interface TaskResult {
  name: string;
  outcome: string;
  reason?: string;
}

export function resultLine(r: TaskResult): string {
  return `${r.name}: ${r.outcome}${r.reason ? ' (' + r.reason + ')' : ''}`;
}

export function resultLines(results: TaskResult[] | null | undefined): string[] {
  return (results || []).map(resultLine);
}

// Only a decided issue can get a task or be marked done.
export const isDecided = (issue: { status: string } | null | undefined): boolean => !!issue && issue.status === 'decided';
