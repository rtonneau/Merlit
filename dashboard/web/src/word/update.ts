// Bring the whole document up to date: the citations in document order, and the bibliography. All of it is computed
// before anything is written, and only what changed is written.
import { readCitation, STYLE, textOf, written, type Changes, type DocumentState, type Format, type Lines, type WordDocument } from './document.js';

export interface Updated {
  /** Something in the document was not up to date. */
  changed: boolean;
  /** What the user has to know of it. */
  notes: string[];
}

/** Update the document; `add`: also make a bibliography at the cursor. Fails with the reason, with nothing written. */
export async function updateDocument(doc: WordDocument, format: Format, add = false): Promise<Updated> {
  for (let tries = 0; tries < 3; tries++) {
    const seen = await doc.read();
    const { changes, problems } = await plan(seen, format, add);
    const changed = changes.citations.some((c) => c !== null) || changes.bibliography !== null || changes.added !== null;
    if (!changed) return { changed, notes: problems };
    if (await doc.write(seen, changes)) {
      const tracked = seen.tracked ? ['Track changes is on. What Merlit updated is not marked as a change.'] : [];
      return { changed, notes: [...problems, ...tracked] };
    }
  }
  throw new Error('the document kept changing meanwhile. Try again.');
}

async function plan(seen: DocumentState, format: Format, add: boolean): Promise<{ changes: Changes; problems: string[] }> {
  if (add && seen.bibliographies.length > 0) throw new Error('This document already has a bibliography. Delete it first to put it elsewhere.');
  // a citation that is marked as deleted is no longer cited
  const cited = seen.citations.map((c) => ({ ...c, read: readCitation(c.data) })).filter((c) => c.text !== '');
  if (cited.some((c) => c.read.state === 'newer')) {
    throw new Error('A newer version of Merlit wrote a citation of this document, so this one cannot number them all nor list their works. Update Merlit.');
  }
  const readable = cited.flatMap((c) => (c.read.state === 'read' ? [c.read.citation] : []));
  if (readable.length < cited.length) {
    throw new Error('Merlit cannot read the data of a citation of this document, so it cannot number them all nor list their works. Delete that citation and insert it again.');
  }
  if (add && readable.length === 0) throw new Error('There is no citation in this document yet.');
  const made = readable.length > 0 ? await format(STYLE, readable.map(({ items }) => ({ items }))) : null;

  let next = 0;
  const citations = seen.citations.map((c) => {
    if (!made || c.text === '') return null;
    const old = readable[next];
    const { data, text, runs } = written(old, made, next++);
    // shortcut: a text changed by hand stays, until the user is asked about it (ticket 11)
    if (c.text !== old.text && c.text !== text) return null;
    return c.text === text && c.data === data ? null : { data, runs: c.text === text ? null : runs };
  });
  const lines: Lines = made?.bibliography.map((e) => e.runs) ?? [];
  if (add && lines.length === 0) throw new Error('The style of this document has no bibliography.');
  // a bibliography always has a paragraph
  if (lines.length === 0) lines.push([{ text: '' }]);
  const texts = JSON.stringify(lines.map(textOf));
  const old = seen.bibliographies.some((b) => JSON.stringify(b) !== texts);
  return {
    changes: { citations, bibliography: old ? lines : null, added: add ? { lines, hanging: made?.hanging_indent === true } : null },
    problems: made?.problems ?? [],
  };
}
