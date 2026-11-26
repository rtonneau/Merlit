// The header Publish button: its label, whether it can be clicked, and its tooltip,
// from GET /api/publish ({ branch, files, ahead, busy }) or null while unknown.

export function publishButton(p, running = false) {
  if (running) return { label: 'Publishing…', disabled: true, title: 'committing and pushing to origin/main' };
  if (!p) return { label: 'Publish (?)', disabled: true, title: 'publish status unknown' };
  const label = `Publish (${p.files})` + (p.ahead > 0 ? ` ↑${p.ahead}` : '');
  let title;
  if (p.branch !== 'main') title = `Publish works on main only; the checkout is on ${p.branch}`;
  else if (p.busy) title = 'an Ingest run or a Batch is live; publish when it ends';
  else if (p.files === 0 && p.ahead === 0) title = 'nothing to publish';
  else
    title =
      (p.files > 0 ? `commit ${p.files} changed base file(s)` : 'nothing new to commit') +
      (p.ahead > 0 ? `, push ${p.ahead} local commit(s)` : '') +
      ' to origin/main';
  const disabled = p.branch !== 'main' || p.busy || (p.files === 0 && p.ahead === 0);
  return { label, disabled, title };
}
