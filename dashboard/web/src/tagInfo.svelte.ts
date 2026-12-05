// Tag descriptions (tags.toml) for the tooltips of tag badges: fetched from /api/tags, kept in one
// reactive map so every view shows the same text. The Tags view calls loadTagInfo() after an edit.

// The fields of GET /api/tags that the tooltips use (the response is typed locally).
interface TagInfo {
  name: string;
  description: string;
}

let descriptions = $state<Record<string, string>>({});

export async function loadTagInfo(): Promise<void> {
  try {
    const r = await fetch('/api/tags');
    if (!r.ok) return;
    const d = (await r.json()) as { tags: TagInfo[] };
    const next: Record<string, string> = {};
    for (const t of d.tags) next[t.name] = t.description;
    descriptions = next;
  } catch {
    // Offline or the server is down: no tooltips until the next load.
  }
}

// The tooltip of a tag badge: its description, or undefined (no tooltip) when it has none.
export function tagTitle(name: string): string | undefined {
  return descriptions[name] || undefined;
}
