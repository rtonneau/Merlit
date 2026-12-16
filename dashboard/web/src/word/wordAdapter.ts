// The document in Word. Every call of Office.js is here (Word API 1.5, desktop Word).
import { CITATION, isCitation, merged, type WordDocument } from './document.js';
import type { Run } from './service.js';

// The part of Office.js that is used. A property can be read after `load` and `sync`.
interface Loads {
  load: (names: string) => void;
}
interface Font extends Loads {
  italic: boolean;
  bold: boolean;
  superscript: boolean;
  smallCaps: boolean;
}
interface Range {
  font: Font;
  parentBody: Body;
  compareLocationWith: (other: Range) => { value: string };
  getRange: (place: 'End') => Range;
  insertField: (place: 'End', type: 'Quote', text: string, removeFormatting: boolean) => Field;
  insertText: (text: string, place: 'Replace' | 'End') => Range;
}
interface Field extends Loads {
  code: string;
  data: string;
  result: Range;
  /** Put the cursor before or behind the whole field. */
  select: (place: 'Start' | 'End') => void;
  delete: () => void;
}
interface List<T> extends Loads {
  items: T[];
}
interface Body extends Loads {
  type: string;
  fields: List<Field>;
  footnotes: List<Note>;
  endnotes: List<Note>;
}
interface Note {
  body: Body;
  reference: Range;
}
interface Context {
  document: { body: Body; getSelection: () => Range };
  sync: () => Promise<void>;
}
declare global {
  interface Window {
    Office?: {
      onReady: () => Promise<{ host: string | null }>;
      context: { requirements: { isSetSupported: (set: string, version: string) => boolean } };
    };
    Word?: { run: <T>(batch: (context: Context) => Promise<T>) => Promise<T> };
  }
}

/** The document of this pane. Fails with the reason when the pane is not in a Word that can do it. */
export async function openDocument(): Promise<WordDocument> {
  const office = window.Office;
  if (!office) throw new Error('Word could not load its add-in library from Microsoft. Check the internet connection and open the pane again.');
  const { host } = await office.onReady();
  const word = window.Word;
  if (host !== 'Word' || !word) throw new Error('Open this pane in Word to insert citations.');
  const has = office.context.requirements.isSetSupported;
  if (!has('WordApi', '1.5')) throw new Error('This version of Word is too old for the Merlit pane. Update Word.');
  const smallCaps = has('WordApiDesktop', '1.3');
  return {
    citations: () => word.run(citations),
    insert: (data, runs) => word.run((context) => insert(context, data, runs, smallCaps)),
  };
}

/** A place in the text, with the Merlit citations that stand there. */
interface Place {
  at: Range;
  fields: Field[];
}

async function citations(context: Context): Promise<string[]> {
  const { body } = context.document;
  const kinds = [body.footnotes, body.endnotes];
  body.fields.load('items/code');
  for (const notes of kinds) notes.load('items');
  await context.sync();
  for (const note of kinds.flatMap((notes) => notes.items)) note.body.fields.load('items/code');
  await context.sync();
  const ours = (fields: List<Field>): Field[] => fields.items.filter((f) => isCitation(f.code));
  let places: Place[] = ours(body.fields).map((f) => ({ at: f.result, fields: [f] }));
  for (const notes of kinds) {
    const more = notes.items.map((n) => ({ at: n.reference, fields: ours(n.body.fields) })).filter((p) => p.fields.length > 0);
    places = await merged(places, more, async (pairs) => {
      const found = pairs.map(([a, b]) => a.at.compareLocationWith(b.at));
      await context.sync();
      return found.map((f) => f.value.endsWith('Before'));
    });
  }
  const fields = places.flatMap((p) => p.fields);
  for (const f of fields) f.load('data');
  await context.sync();
  return fields.map((f) => f.data);
}

async function insert(context: Context, data: string, runs: Run[], smallCaps: boolean): Promise<void> {
  // the end of the selection: no selected text is replaced
  let at = context.document.getSelection().getRange('End');
  const body = at.parentBody;
  body.load('type');
  body.fields.load('items/code');
  const { font } = at;
  font.load('italic,bold,superscript');
  await context.sync();
  if (['Header', 'Footer', 'Shape'].includes(body.type)) {
    throw new Error('Put the cursor in the text or in a footnote: a citation in a header, a footer or a text box has no place in the order of the document.');
  }
  const places = body.fields.items.map((f) => ({ field: f, cursor: at.compareLocationWith(f.result) }));
  await context.sync();
  // inside the result of another field it would change the citation of another tool, or go with its next update
  if (places.some((p) => p.cursor.value === 'Inside')) {
    throw new Error('The cursor is inside another citation or field. Put it before or after that one.');
  }
  // at the edge of a result the cursor looks to be outside of the field, but is in it; the first one is the outermost
  const edge = places.find((p) => ['Equal', 'InsideStart', 'InsideEnd'].includes(p.cursor.value));
  if (edge) {
    edge.field.select(edge.cursor.value === 'InsideStart' ? 'Start' : 'End');
    at = context.document.getSelection().getRange('End');
  }
  const { italic, bold, superscript } = font;
  // Word gives a new ADDIN field no place for a result: the text would land behind the field. So the field starts as
  // one that shows a text, and becomes ours.
  const field = at.insertField('End', 'Quote', '"Merlit"', false);
  await context.sync();
  try {
    field.code = ` ADDIN ${CITATION} `;
    field.data = data;
    const formatted = runs.some((r) => [r.italic, r.bold, r.superscript, r.small_caps].includes(true));
    runs.forEach((run, i) => {
      const written = field.result.insertText(run.text, i === 0 ? 'Replace' : 'End').font;
      if (!formatted) return;
      // a run takes the formatting of the one before it, so each gets its own, on top of the paragraph's
      written.italic = italic || run.italic === true;
      written.bold = bold || run.bold === true;
      written.superscript = superscript || run.superscript === true;
      if (smallCaps && runs.some((r) => r.small_caps)) written.smallCaps = run.small_caps === true;
    });
    field.select('End');
    await context.sync();
  } catch (e) {
    field.delete();
    await context.sync();
    throw e;
  }
}
