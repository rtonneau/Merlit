// The document in Word. Every call of Office.js is here (Word API 1.5 and Desktop API 1.4).
import { BIBLIOGRAPHY, CITATION, isCitation, merged, type Changes, type DocumentState, type WordDocument } from './document.js';
import { newBibliography, rewritten } from './bibliography.js';
import type { Run } from './service.js';

// The part of Office.js that is used. A property can be read after `load` and `sync`.
interface Loads {
  load: (names: string) => void;
}
interface Font extends Loads {
  italic: boolean | null;
  bold: boolean | null;
  superscript: boolean | null;
  smallCaps: boolean | null;
}
interface Range extends Loads {
  text: string;
  font: Font;
  parentBody: Body;
  parentContentControlOrNullObject: Control;
  paragraphs: { getFirst: () => Paragraph };
  compareLocationWith: (other: Range) => { value: string };
  getOoxml: () => { value: string };
  getRange: (place: 'End') => Range;
  /** The text without what is marked as deleted. */
  getReviewedText: (version: 'Current') => { value: string };
  insertField: (place: 'End', type: 'Quote', text: string, removeFormatting: boolean) => Field;
  insertText: (text: string, place: 'Replace' | 'End') => Range;
}
interface Paragraph {
  text: string;
  styleBuiltIn: string;
  delete: () => void;
  getNextOrNullObject: () => Paragraph & Loads & { isNullObject: boolean };
  getOoxml: () => { value: string };
  getRange: (place: 'End') => Range;
  insertContentControl: () => Control;
  insertParagraph: (text: string, place: 'After') => Paragraph;
}
interface Control extends Loads {
  isNullObject: boolean;
  tag: string;
  title: string;
  placeholderText: string;
  paragraphs: List<Paragraph> & { getLast: () => Paragraph };
  getOoxml: () => { value: string };
  getReviewedText: (version: 'Current') => { value: string };
  insertOoxml: (xml: string, place: 'Replace') => void;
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
  getTrackedChanges: () => List<unknown>;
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
  document: Loads & {
    body: Body;
    changeTrackingMode: string;
    contentControls: { getByTag: (tag: string) => List<Control> };
    getSelection: () => Range;
    undo: (steps: number) => void;
  };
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
  if (!has('WordApi', '1.5') || !has('WordApiDesktop', '1.4')) throw new Error('This version of Word is too old for the Merlit pane. Update Word.');
  const run = word.run;
  const read = (): Promise<DocumentState> => run(async (context) => (await open(context)).state);
  return {
    read,
    write: async (seen, changes) => {
      try {
        return await run((context) => write(context, seen, changes));
      } catch (e) {
        await takeBack(run, read, seen);
        throw e;
      }
    },
    insert: (data, runs) => run((context) => insert(context, data, runs)),
  };
}

/** A place in the text, with the Merlit citations that stand there. */
interface Place {
  at: Range;
  fields: Field[];
}

/** What the document holds of Merlit, and where. */
interface Open {
  state: DocumentState;
  citations: Field[];
  bibliographies: Control[];
  /** The bibliographies, with those marked as deleted. */
  controls: number;
}

async function open(context: Context): Promise<Open> {
  const { document } = context;
  const { body } = document;
  const kinds = [body.footnotes, body.endnotes];
  const controls = document.contentControls.getByTag(BIBLIOGRAPHY);
  document.load('changeTrackingMode');
  controls.load('items');
  body.fields.load('items/code');
  for (const notes of kinds) notes.load('items');
  await context.sync();
  for (const note of kinds.flatMap((notes) => notes.items)) note.body.fields.load('items/code');
  const shown = controls.items.map((c) => c.getReviewedText('Current'));
  for (const c of controls.items) c.paragraphs.load('items/text');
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
  const citations = places.flatMap((p) => p.fields);
  const inNotes = new Set(kinds.flatMap((notes) => notes.items).flatMap((n) => n.body.fields.items));
  const tracked = body.getTrackedChanges();
  tracked.load('items/type');
  for (const f of citations) {
    f.load('data');
    f.result.load('text');
  }
  await context.sync();
  // the text without what is marked as deleted takes Word much longer, so only where there can be such a mark
  const texts = citations.map((f) => (tracked.items.length > 0 || inNotes.has(f) ? f.result.getReviewedText('Current') : { value: f.result.text }));
  await context.sync();
  // a control has marks around its text; without them it is marked as deleted
  const bibliographies = controls.items.filter((_, i) => shown[i].value !== '');
  return {
    state: {
      citations: citations.map((f, i) => ({ data: f.data, text: texts[i].value })),
      bibliographies: bibliographies.map((c) => c.paragraphs.items.map((p) => p.text)),
      tracked: document.changeTrackingMode !== 'Off',
    },
    citations,
    bibliographies,
    controls: controls.items.length,
  };
}

const same = (a: DocumentState, b: DocumentState): boolean => JSON.stringify(a) === JSON.stringify(b);

async function write(context: Context, seen: DocumentState, changes: Changes): Promise<boolean> {
  const { document } = context;
  const now = await open(context);
  if (!same(now.state, seen)) return false;
  const below = changes.added && (await paragraphOfCursor(context));
  const citations = changes.citations.flatMap((c, i) => (c ? [{ field: now.citations[i], ...c }] : []));
  const lines = changes.bibliography ?? [];
  const old = changes.bibliography ? now.bibliographies : [];
  const xml = old.map((control) => control.getOoxml());
  const anywhere = below?.getOoxml();
  // behind each bibliography: null at the very end of the document
  const behind = [...old.flatMap((control) => control.paragraphs.items.slice(-1)), ...(below ? [below] : [])].map((last) => ({ last, next: last.getNextOrNullObject() }));
  for (const { next } of behind) next.load('isNullObject');
  for (const { field, runs } of citations) if (runs) field.result.font.load(FONT);
  await context.sync();
  // computed before the first write, since it can fail
  const texts = old.map((control, i) => ({ control, count: lines.length, text: rewritten(xml[i].value, seen.bibliographies[i], lines) }));
  const added = changes.added && anywhere && { count: changes.added.lines.length, text: newBibliography(anywhere.value, changes.added.lines, changes.added.hanging) };

  // From here to the `sync` is one batch, which Word takes as one step to undo. Not tracked: when the user rejected a
  // change, the text would no longer be that of the data, and deleted entries would stay in the bibliography.
  const mode = document.changeTrackingMode;
  document.changeTrackingMode = 'Off';
  for (const { field, data, runs } of citations) {
    if (runs) putRuns(field.result, runs, field.result.font);
    field.data = data;
  }
  // there, a control goes with the paragraph that is deleted below
  for (const { last, next } of behind) if (next.isNullObject) last.insertParagraph('', 'After').styleBuiltIn = 'Normal';
  if (added && below) {
    const control = below.insertParagraph('', 'After').insertContentControl();
    control.tag = BIBLIOGRAPHY;
    control.title = 'Merlit bibliography';
    control.placeholderText = 'The works cited in this document are listed here.';
    texts.push({ control, ...added });
  }
  for (const { control, text } of texts) {
    control.insertOoxml(text, 'Replace');
    // the empty one behind the text
    control.paragraphs.getLast().delete();
    control.paragraphs.load('items');
  }
  document.changeTrackingMode = mode;
  const controls = document.contentControls.getByTag(BIBLIOGRAPHY);
  controls.load('items');
  await context.sync();
  if (controls.items.length !== now.controls + (added ? 1 : 0) || texts.some((t) => t.control.paragraphs.items.length !== t.count)) {
    throw new Error('Word did not take the bibliography as Merlit wrote it');
  }
  return true;
}

/** Undo a write that failed half-way. */
async function takeBack(run: NonNullable<Window['Word']>['run'], read: () => Promise<DocumentState>, seen: DocumentState): Promise<void> {
  const asSeen = (now: DocumentState): boolean => same({ ...now, tracked: seen.tracked }, seen);
  try {
    let now = await read();
    // when nothing was written, the last step is one of the user
    if (!asSeen(now)) {
      await run(async (context) => {
        context.document.undo(1);
        await context.sync();
      });
      now = await read();
    }
    if (now.tracked !== seen.tracked) {
      await run(async (context) => {
        context.document.changeTrackingMode = 'TrackAll';
        await context.sync();
      });
    }
    if (asSeen(now)) return;
  } catch {
    // told below
  }
  throw new Error('Word stopped in the middle of the update, and Merlit could not take it back. Use Undo in Word, or close the document without saving.');
}

/** The paragraph of the cursor, when a bibliography can stand below it. */
async function paragraphOfCursor(context: Context): Promise<Paragraph> {
  const at = context.document.getSelection().getRange('End');
  const paragraph = at.paragraphs.getFirst();
  const body = at.parentBody;
  body.load('type');
  body.fields.load('items');
  await context.sync();
  if (['Header', 'Footer', 'Shape', 'Footnote', 'Endnote', 'NoteItem'].includes(body.type)) throw new Error('Put the cursor in the text of the document, not in a note, a header, a footer or a text box.');
  const end = paragraph.getRange('End');
  const places = body.fields.items.map((f) => end.compareLocationWith(f.result));
  await context.sync();
  if (places.some((p) => ['Inside', 'InsideStart'].includes(p.value))) throw new Error('The cursor is inside a field, such as a table of contents. Put it elsewhere.');
  return paragraph;
}

const LOOK = ['italic', 'bold', 'superscript', 'smallCaps'] as const;
const FONT = LOOK.join(',');

/** Replace the text of `target` by `runs`. `look`: how the text looks now, loaded; null where it is mixed. What all of
 * it has is the user's and stays, beside what a run asks for. */
function putRuns(target: Range, runs: Run[], look: Font): void {
  const kept = LOOK.map((name) => look[name] === true);
  // A run takes over the look of the one before it. Only what differs is set: each call takes Word some milliseconds.
  let now = LOOK.map((name) => look[name]);
  runs.forEach((run, i) => {
    const put = target.insertText(run.text, i === 0 ? 'Replace' : 'End');
    const wanted = [run.italic, run.bold, run.superscript, run.small_caps].map((value, n) => kept[n] || value === true);
    wanted.forEach((value, n) => {
      if (now[n] !== value) put.font[LOOK[n]] = value;
    });
    now = wanted;
  });
}

async function insert(context: Context, data: string, runs: Run[]): Promise<void> {
  // the end of the selection: no selected text is replaced
  let at = context.document.getSelection().getRange('End');
  const body = at.parentBody;
  body.load('type');
  body.fields.load('items/code');
  const { font } = at;
  font.load(FONT);
  const inside = at.parentContentControlOrNullObject;
  inside.load('tag');
  await context.sync();
  if (!inside.isNullObject && inside.tag === BIBLIOGRAPHY) throw new Error('The cursor is in the bibliography. Put it in the text.');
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
  // Word gives a new ADDIN field no place for a result: the text would land behind the field. So the field starts as
  // one that shows a text, and becomes ours.
  const field = at.insertField('End', 'Quote', '"Merlit"', false);
  await context.sync();
  try {
    field.code = ` ADDIN ${CITATION} `;
    field.data = data;
    putRuns(field.result, runs, font);
    field.select('End');
    await context.sync();
  } catch (e) {
    field.delete();
    await context.sync();
    throw e;
  }
}
