// Tag descriptions (tags.toml) for the tooltips of tag badges: fetched from /api/tags, kept in one
// reactive map so every view shows the same text. The Tags view calls loadTagInfo() after an edit.
const descriptions = $state({});

export async function loadTagInfo() {
  try {
    const r = await fetch('/api/tags');
    if (!r.ok) return;
    const d = await r.json();
    for (const k of Object.keys(descriptions)) delete descriptions[k];
    for (const t of d.tags) descriptions[t.name] = t.description;
  } catch {}
}

// The tooltip of a tag badge: its description, or undefined (no tooltip) when it has none.
export function tagTitle(name) {
  return descriptions[name] || undefined;
}
