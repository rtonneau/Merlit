// The card editor's tag list: the first tag is the paper's Primary tag (ADR 0007), the others
// follow in sorted order. Every function returns a new list.

const sortRest = (tags, primary) => [primary, ...tags.filter((t) => t !== primary).sort()];

/** Tick (`on`) or untick a tag. A new tag goes among the sorted others (it is primary only when the
 * list was empty); unticking the primary makes the first of the sorted others primary. */
export function toggleTag(tags, t, on) {
  if (on) {
    if (tags.includes(t)) return [...tags];
    return tags.length ? sortRest([...tags, t], tags[0]) : [t];
  }
  const rest = tags.filter((x) => x !== t);
  if (!rest.length) return [];
  return tags[0] === t ? sortRest(rest, [...rest].sort()[0]) : sortRest(rest, rest[0]);
}

/** Make a ticked tag the Primary tag; the others stay sorted after it. */
export function makePrimary(tags, t) {
  return tags.includes(t) ? sortRest(tags, t) : [...tags];
}
