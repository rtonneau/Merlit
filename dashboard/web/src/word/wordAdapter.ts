// The document in Word. Every call of Office.js is here (Word API 1.5 and Desktop API 1.4).
import { BIBLIOGRAPHY, CITATION, isCitation, LOOKS, merged, readCitation, readSettings, SETTINGS, withUserLook, type Beside, type Changes, type DocumentState, type Place, type WordDocument } from './document.js';
import { newBibliography, rewritten } from './bibliography.js';
import type { Look } from '../generated/api.js';
import { DOCUMENT_MAX, type Run } from './service.js';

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
  fields: List<Field>;
  compareLocationWith: (other: Range) => { value: string };
  expandTo: (other: Range) => Range;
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
  getRange: (place: 'End' | 'Whole') => Range;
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
  text: string;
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
  application: { createDocument: (base64: string) => { open: () => void } };
  document: Loads & {
    body: Body;
    changeTrackingMode: string;
    settings: { add: (key: string, value: unknown) => void; getItemOrNullObject: (key: string) => Loads & { isNullObject: boolean; value: unknown } };
    contentControls: { getByTag: (tag: string) => List<Control> };
    getSelection: () => Range;
    undo: (steps: number) => void;
    undoClear: () => void;
  };
  sync: () => Promise<void>;
}
/** What Office gives to a callback. */
interface Result<T> {
  status: string;
  value: T;
  error: { message: string } | null;
}
type Callback<T> = (result: Result<T>) => void;
interface OfficeFile {
  size: number;
  sliceCount: number;
  getSliceAsync: (index: number, done: Callback<{ data: ArrayLike<number> }>) => void;
  closeAsync: (done: Callback<unknown>) => void;
}
export interface OfficeDocument {
  addHandlerAsync: (event: 'documentSelectionChanged', handler: () => void) => void;
  getFileAsync: (type: 'compressed', options: { sliceSize: number }, done: Callback<OfficeFile>) => void;
}
declare global {
  interface Window {
    Office?: {
      onReady: () => Promise<{ host: string | null }>;
      context: {
        requirements: { isSetSupported: (set: string, version: string) => boolean };
        document: OfficeDocument;
      };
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
    write: (seen, changes) => writeOrTakeBack(run, read, seen, changes),
    insert: (data, runs) => run((context) => insert(context, data, runs)),
    configure: (change) =>
      run(async (context) => {
        const { settings } = context.document;
        const now = settings.getItemOrNullObject(SETTINGS);
        now.load('value');
        await context.sync();
        settings.add(SETTINGS, { ...readSettings(now.isNullObject ? null : now.value), ...change });
        await context.sync();
      }),
    atCursor: () => run(atCursor),
    beside: () => run(beside),
    watch: (moved) => {
      office.context.document.addHandlerAsync('documentSelectionChanged', moved);
    },
    file: () => fileOf(office.context.document),
    openCopy: (file) =>
      run(async (context) => {
        context.application.createDocument(file).open();
        await context.sync();
      }),
  };
}

const answered = <T>(call: (done: Callback<T>) => void): Promise<T> =>
  new Promise((resolve, reject) => {
    call(({ status, value, error }) => {
      if (status === 'failed') reject(new Error(error?.message ?? 'Word gave no reason'));
      else resolve(value);
    });
  });

/** The whole file, which Word gives in slices. It keeps at most two open, so this one is closed whatever happens. */
export async function fileOf(document: Pick<OfficeDocument, 'getFileAsync'>): Promise<Blob> {
  // the largest slice there is
  const file = await answered<OfficeFile>((done) => { document.getFileAsync('compressed', { sliceSize: 4 * 1024 * 1024 }, done); });
  try {
    if (file.size > DOCUMENT_MAX) throw new Error(`the document is larger than ${String(DOCUMENT_MAX / 1024 / 1024)} MB`);
    const slices: Uint8Array<ArrayBuffer>[] = [];
    for (let i = 0; i < file.sliceCount; i++) {
      slices.push(new Uint8Array((await answered<{ data: ArrayLike<number> }>((done) => { file.getSliceAsync(i, done); })).data));
    }
    return new Blob(slices);
  } finally {
    await answered((done) => { file.closeAsync(done); }).catch(() => undefined);
  }
}

/** A place in the text, with the Merlit citations that stand there. */
interface Spot {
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
  const settings = document.settings.getItemOrNullObject(SETTINGS);
  settings.load('value');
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
  let places: Spot[] = ours(body.fields).map((f) => ({ at: f.result, fields: [f] }));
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
  body.load('text');
  for (const note of inNotes.size > 0 ? kinds.flatMap((notes) => notes.items) : []) note.body.load('text');
  for (const f of citations) {
    f.load('data');
    f.result.load('text');
  }
  await context.sync();
  // the text without what is marked as deleted takes Word much longer, so only where there can be such a mark
  const texts = citations.map((f) => (tracked.items.length > 0 || inNotes.has(f) ? f.result.getReviewedText('Current') : { value: f.result.text }));
  await context.sync();
  // Two citations touch when nothing but them is from the start of one to the end of the next; the marks of a field are no
  // text. Only two of one text can: Word cannot compare the text with a note.
  // Each such range takes Word long, so first the plain text tells which pairs can touch.
  const bodies = [body, ...kinds.flatMap((notes) => notes.items).map((n) => n.body)].map((b) => ({ b, fields: ours(b.fields) })).filter(({ fields }) => fields.length > 1);
  const pairs = bodies.flatMap(({ b, fields }) =>
    fields
      .slice(1)
      .map((f, i) => ({ before: fields[i], f }))
      .filter(({ before, f }) => b.text.includes(before.result.text + f.result.text))
      .map((pair) => ({ ...pair, whole: pair.before.result.expandTo(pair.f.result) })),
  );
  for (const { whole } of pairs) whole.load('text');
  await context.sync();
  const touching = pairs
    .filter(({ before, f, whole }) => whole.text === before.result.text + f.result.text && citations.indexOf(f) === citations.indexOf(before) + 1)
    .map(({ f }) => citations.indexOf(f))
    .sort((a, b) => a - b);
  // a control has marks around its text; without them it is marked as deleted
  const bibliographies = controls.items.filter((_, i) => shown[i].value !== '');
  return {
    state: {
      citations: citations.map((f, i) => ({ data: f.data, text: texts[i].value })),
      touching,
      bibliographies: bibliographies.map((c) => c.paragraphs.items.map((p) => p.text)),
      tracked: document.changeTrackingMode !== 'Off',
      settings: readSettings(settings.isNullObject ? null : settings.value),
    },
    citations,
    bibliographies,
    controls: controls.items.length,
  };
}

const same = (a: unknown, b: unknown): boolean => JSON.stringify(a) === JSON.stringify(b);

/** Word finds no field around the cursor, so the citations of its paragraph are compared with it. */
async function atCursor(context: Context): Promise<Place | null> {
  const at = context.document.getSelection();
  const near = at.paragraphs.getFirst().getRange('Whole').fields;
  near.load('items/code');
  await context.sync();
  const ours = near.items.filter((f) => isCitation(f.code));
  if (ours.length === 0) return null;
  const inside = async (fields: Field[]): Promise<Field | undefined> => {
    const places = fields.map((f) => at.compareLocationWith(f.result));
    await context.sync();
    return fields.find((_, i) => ['Equal', 'Inside', 'InsideStart', 'InsideEnd'].includes(places[i].value));
  };
  if (!(await inside(ours))) return null;
  const now = await open(context);
  const found = await inside(now.citations);
  return found ? { seen: now.state.citations, index: now.citations.indexOf(found) } : null;
}

/** The citation that the cursor is in or that has nothing between it and the cursor; of two, the one before it. */
async function beside(context: Context): Promise<Beside | null> {
  // where `insert` puts one
  const at = context.document.getSelection().getRange('End');
  const near = at.paragraphs.getFirst().getRange('Whole').fields;
  near.load('items/code');
  await context.sync();
  const ours = near.items
    .filter((f) => isCitation(f.code))
    .map((field) => ({ field, place: at.compareLocationWith(field.result), whole: at.expandTo(field.result) }));
  for (const { field, whole } of ours) {
    field.result.load('text');
    whole.load('text');
  }
  await context.sync();
  // the marks of a field are no text: from the cursor to the far end there is only the citation
  const touching = ours.filter(({ field, whole }) => whole.text === field.result.text).map((o) => ({ ...o, before: /Before$|^InsideStart$/.test(o.place.value) }));
  const found = touching.find((o) => !o.before) ?? touching.at(0);
  if (!found) return null;
  const now = await open(context);
  const places = now.citations.map((f) => found.field.result.compareLocationWith(f.result));
  await context.sync();
  const index = places.findIndex((p) => p.value === 'Equal');
  return index < 0 ? null : { seen: now.state.citations, index, before: found.before };
}

/** Write; when that fails after the first change was queued, take it back. Before that nothing was written, and the
 * last step to undo is the user's. */
export async function writeOrTakeBack(run: NonNullable<Window['Word']>['run'], read: () => Promise<DocumentState>, seen: DocumentState, changes: Changes): Promise<boolean> {
  const started = { value: false };
  try {
    return await run((context) => write(context, seen, changes, started));
  } catch (e) {
    if (started.value) await takeBack(run, read, seen, changes);
    throw e;
  }
}

async function write(context: Context, seen: DocumentState, changes: Changes, started: { value: boolean }): Promise<boolean> {
  const { document } = context;
  const now = await open(context);
  if (!same(now.state, seen)) return false;
  const below = changes.added && (await paragraphOfCursor(context));
  const citations = changes.citations.flatMap((c, i) => (c ? [{ field: now.citations[i], ...c }] : []));
  const change = changes.bibliography;
  const old = change ? now.bibliographies : [];
  const xml = old.map((control) => control.getOoxml());
  const anywhere = below?.getOoxml();
  // behind each bibliography: null at the very end of the document
  const behind = [...old.flatMap((control) => control.paragraphs.items.slice(-1)), ...(below ? [below] : [])].map((last) => ({ last, next: last.getNextOrNullObject() }));
  for (const { next } of behind) next.load('isNullObject');
  for (const { field, runs } of citations) if (runs) field.result.font.load(FONT);
  await context.sync();
  // computed before the first write, since it can fail
  const texts = change ? old.map((control, i) => ({ control, count: change.lines.length, text: rewritten(xml[i].value, seen.bibliographies[i], change) })) : [];
  const added = changes.added && anywhere && { count: changes.added.lines.length, text: newBibliography(anywhere.value, changes.added.lines, changes.added.hanging) };

  // From here to the `sync` is one batch, which Word takes as one step to undo. Not tracked: when the user rejected a
  // change, the text would no longer be that of the data, and deleted entries would stay in the bibliography.
  const mode = document.changeTrackingMode;
  started.value = true;
  document.changeTrackingMode = 'Off';
  for (const { field, data, runs, look } of citations) {
    field.data = runs ? withUserLook(data, putRuns(field.result, runs, field.result.font, look)) : data;
  }
  for (const i of changes.gone ?? []) now.citations[i].delete();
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
  if (changes.settings) document.settings.add(SETTINGS, changes.settings);
  const controls = document.contentControls.getByTag(BIBLIOGRAPHY);
  controls.load('items');
  await context.sync();
  if (controls.items.length !== now.controls + (added ? 1 : 0) || texts.some((t) => t.control.paragraphs.items.length !== t.count)) {
    throw new Error('Word did not take the bibliography as Merlit wrote it');
  }
  return true;
}

/** Undo a write that failed half-way. Word undoes the text and the bibliography in one step, but not always the notes:
 * their citations get their old text back. */
async function takeBack(run: NonNullable<Window['Word']>['run'], read: () => Promise<DocumentState>, seen: DocumentState, changes: Changes): Promise<void> {
  const { tracked, settings } = seen;
  const asSeen = (now: DocumentState): boolean => same({ ...now, tracked, settings }, seen);
  try {
    let now = await read();
    // when nothing was written, the last step is one of the user
    if (!asSeen(now)) {
      await run(async (context) => {
        const { document } = context;
        document.undo(1);
        await context.sync();
        // when the user went on undoing after that, Word mixed up the notes or ended
        document.undoClear();
        await context.sync();
        const { state, citations } = await open(context);
        const left = state.citations.length === seen.citations.length ? citations.filter((_, i) => !same(state.citations[i], seen.citations[i])) : [];
        for (const f of left) f.result.font.load(FONT);
        await context.sync();
        document.changeTrackingMode = 'Off';
        for (const f of left) {
          const at = citations.indexOf(f);
          const { data, text } = seen.citations[at];
          const old = readCitation(data);
          const look = old.state === 'read' ? (old.citation.look ?? []) : [];
          // only what the failed write's style added goes; the rest of the look is the user's
          const change = changes.citations[at];
          const wrote = change?.runs ? readCitation(change.data) : null;
          const added = wrote?.state === 'read' ? (wrote.citation.look ?? []).filter((l) => !wrote.citation.user_look?.includes(l)) : [];
          putRuns(f.result, [{ text, ...Object.fromEntries(look.map((l) => [l, true])) }], f.result.font, added);
          f.data = data;
        }
        if (!tracked) return;
        document.changeTrackingMode = 'TrackAll';
      });
      now = await read();
    }
    // undoing takes back the text only
    if (now.tracked !== tracked || !same(now.settings, settings)) {
      await run(async (context) => {
        if (tracked) context.document.changeTrackingMode = 'TrackAll';
        context.document.settings.add(SETTINGS, settings);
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

/** [`LOOKS`], as Word names them. */
const LOOK = ['italic', 'bold', 'superscript', 'smallCaps'] as const;
const FONT = LOOK.join(',');

/** Replace the text of `target` by `runs`. `font`: how the text looks now, loaded; null where it is mixed. What all of
 * it has is the user's and stays, beside what a run asks for, but for `look`, which the style gave it. Gives what is
 * the user's. */
function putRuns(target: Range, runs: Run[], font: Font, look: Look[]): Look[] {
  const kept = LOOK.map((name, n) => font[name] === true && !look.includes(LOOKS[n]));
  // A run takes over the look of the one before it. Only what differs is set: each call takes Word some milliseconds.
  let now = LOOK.map((name) => font[name]);
  runs.forEach((run, i) => {
    const put = target.insertText(run.text, i === 0 ? 'Replace' : 'End');
    const wanted = LOOKS.map((name, n) => kept[n] || run[name] === true);
    wanted.forEach((value, n) => {
      if (now[n] !== value) put.font[LOOK[n]] = value;
    });
    now = wanted;
  });
  return LOOKS.filter((_, n) => kept[n]);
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
    field.data = withUserLook(data, putRuns(field.result, runs, font, []));
    field.select('End');
    await context.sync();
  } catch (e) {
    field.delete();
    await context.sync();
    throw e;
  }
}
