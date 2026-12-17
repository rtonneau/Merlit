// The conversion of an EndNote document, from its preview to the open copy. The Word service converts the file
// (crates/word/src/convert.rs); nothing is written to the open document.
import { errorText } from '../shared/errors.js';
import type { WordDocument } from './document.js';
import { Refused, type Preview } from './service.js';

/** A preview with the file it was made of: what is converted is what was previewed, also when the user types on. */
export interface Previewed {
  file: Blob;
  preview: Preview;
}

export async function previewOf(doc: WordDocument, ask: (file: Blob) => Promise<Preview>): Promise<Previewed> {
  const file = await doc.file();
  return { file, preview: await ask(file) };
}

const AGAIN = 'Preview the conversion again to go on';
const works = (n: number): string => (n === 1 ? '1 new work is' : `${String(n)} new works are`);

/** Convert what was previewed: the service makes the copy and adds the new works, then the copy opens. Gives what the
 * user has to know; fails with the reason and how to go on. */
export async function convert(doc: WordDocument, { file, preview }: Previewed, make: (file: Blob, id: string) => Promise<{ document: string }>): Promise<string> {
  const added = preview.to_add.length;
  let copy: string;
  try {
    ({ document: copy } = await make(file, preview.id));
  } catch (e) {
    if (e instanceof Refused || added === 0) throw new Error(`${errorText(e)}. Nothing was added to your library. ${AGAIN}.`, { cause: e });
    // the answer was lost, not always the request
    throw new Error(`${errorText(e)}. The new works may be in your library already. ${AGAIN}: no work is added twice.`, { cause: e });
  }
  try {
    await doc.openCopy(copy);
  } catch (e) {
    const there = added === 0 ? `${AGAIN}.` : `${works(added)} in the references of your library now. ${AGAIN}: no work is added twice.`;
    throw new Error(`Word did not open the copy (${errorText(e)}). ${there}`, { cause: e });
  }
  const told = added === 0 ? '' : ` ${works(added)} in the references of your library now.`;
  return `The converted copy is open in a new window and not saved yet. This document is unchanged.${told} Go to the new window, open the Merlit pane there (the Merlit button on the Home tab, or Home > Add-ins > Merlit), choose the style and click Update.`;
}
