// Author details (authors.toml) for the tooltips of author names: fetched from /api/authors, kept in
// one reactive map so every view shows the same text. The Authors view calls loadAuthorInfo() after a write.

// The fields of GET /api/authors that the tooltips use (the response is typed locally).
export interface AuthorInfo {
  name: string;
  full_name?: string | null;
  affiliation?: string | null;
  orcid?: string | null;
}

let details = $state<Partial<Record<string, AuthorInfo>>>({});

export async function loadAuthorInfo(): Promise<void> {
  try {
    const r = await fetch('/api/authors');
    if (!r.ok) return;
    const d = (await r.json()) as { authors: AuthorInfo[] };
    const next: Partial<Record<string, AuthorInfo>> = {};
    for (const a of d.authors) next[a.name] = a;
    details = next;
  } catch {
    // Offline or the server is down: the tooltips fall back to the plain names.
  }
}

// The tooltip of an author name: full name, affiliation and ORCID, or the fallback when none is known.
export function authorTitle(name: string, fallback: string): string {
  const a = details[name];
  const lines = a ? [a.full_name, a.affiliation, a.orcid && 'ORCID ' + a.orcid].filter(Boolean) : [];
  return lines.length ? lines.join('\n') : fallback;
}
