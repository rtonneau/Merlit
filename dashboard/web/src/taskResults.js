// Pure helpers for the "make task" buttons (Issues and Tasks views).
// A result is `{name, outcome, reason?}`; outcome is created, exists, skipped or "issue filed".

export function resultLine(r) {
  return `${r.name}: ${r.outcome}${r.reason ? ' (' + r.reason + ')' : ''}`;
}

export function resultLines(results) {
  return (results || []).map(resultLine);
}

// Only a decided issue can get a task or be marked done.
export const isDecided = (issue) => !!issue && issue.status === 'decided';
