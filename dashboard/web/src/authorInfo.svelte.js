// Author details (authors.toml) for the tooltips of author names: fetched from /api/authors, kept in
// one reactive map so every view shows the same text. The Authors view calls loadAuthorInfo() after a write.
const details = $state({});

export async function loadAuthorInfo() {
  try {
    const r = await fetch('/api/authors');
    if (!r.ok) return;
    const d = await r.json();
    for (const k of Object.keys(details)) delete details[k];
    for (const a of d.authors) details[a.name] = a;
  } catch {}
}

// The tooltip of an author name: full name, affiliation and ORCID, or the fallback when none is known.
export function authorTitle(name, fallback) {
  const a = details[name];
  const lines = a ? [a.full_name, a.affiliation, a.orcid && 'ORCID ' + a.orcid].filter(Boolean) : [];
  return lines.length ? lines.join('\n') : fallback;
}
