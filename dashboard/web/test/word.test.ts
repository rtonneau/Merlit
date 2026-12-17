import { test } from 'vitest';
import assert from 'node:assert/strict';
import { chosenFrom, CITATION, insertCitation, isCitation, itemOf, joined, lookOf, merged, missingText, notices, readCitation, readSettings, VERSION, withUserLook, type Chosen } from '../src/word/document.js';
import { paragraphsFor, renumbered } from '../src/word/bibliography.js';
import { updateDocument, type Options } from '../src/word/update.js';
import { convert, previewOf } from '../src/word/conversion.js';
import { fileOf, writeOrTakeBack } from '../src/word/wordAdapter.js';
import { FakeDocument, type FakeField, type Piece } from '../src/word/fakeDocument.js';
import { DOCUMENT_MAX, Refused, type Formatted, type Hit, type Preview, type Run } from '../src/word/service.js';
import type { DocumentCitation, DocumentWork } from '../src/generated/api.js';

const hit = (key: string, missing: string[] = []): Hit => ({ key, source: 'paper', kind: 'article', authors: null, title: null, year: null, container: null, missing });
const chosen = (key: string, more: Partial<Chosen> = {}): Chosen => ({ hit: hit(key), page: '', prefix: '', suffix: '', hideAuthor: false, ...more });

/** The service: writes the keys; the base has `Old` under the key `New`. */
function format(_style: string, citations: { items: DocumentWork[] }[]): Promise<Formatted> {
  const keys = citations.map((c) => c.items.map((i) => (i.key === 'Old' ? 'New' : i.key)));
  return Promise.resolve({
    citations: keys.map((k) => ({ keys: k, runs: [{ text: `(${k.join('; ')}` }, { text: ')', italic: true }] })),
    works: [...new Set(keys.flat())].reverse().map((k) => ({ key: k, kind: 'article', fields: { title: `About ${k}` }, shown: hit(k) })),
    bibliography: [],
    hanging_indent: false,
    problems: [],
  });
}

const other: FakeField = { code: ' ADDIN EN.CITE <EndNote/>', data: '{"version":1}', text: '[7]' };
const newer: FakeField = { code: ` ADDIN ${CITATION} `, data: '{"version":2,"works":"elsewhere"}', text: '(Later)' };

// scenario: word-citations/Several works in one citation
test('several works become one citation, with their details and what the user typed', async () => {
  const doc = new FakeDocument(['See ', '.']);
  doc.cursor.at = 1;
  await insertCitation(doc, format, [chosen('A', { page: ' 3 ', prefix: 'see' }), chosen('Old', { suffix: 'and others', hideAuthor: true })]);
  assert.equal(doc.body.length, 3);
  const field = doc.body[1] as FakeField;
  assert.ok(isCitation(field.code) && field.text === '(A; New)');
  assert.deepEqual(JSON.parse(field.data), {
    version: 1,
    text: '(A; New)',
    items: [
      { key: 'A', page: '3', prefix: 'see', hide_author: false, work: { kind: 'article', fields: { title: 'About A' } } },
      { key: 'New', suffix: 'and others', hide_author: true, work: { kind: 'article', fields: { title: 'About New' } } },
    ],
  });
  assert.equal(readCitation(field.data).state, 'read');
});

// scenario: word-citations/Citation in a footnote
test('a citation goes into the footnote of the cursor and counts where the footnote is', async () => {
  const note: Piece[] = ['Note '];
  const doc = new FakeDocument(['One ', { note }, ' two ']);
  await insertCitation(doc, format, [chosen('Last')]);
  doc.cursor = { pieces: note, at: 1 };
  await insertCitation(doc, format, [chosen('InNote')]);
  assert.equal((note[1] as FakeField).text, '(InNote)');
  const keys = (await doc.read()).citations.map((c) => (JSON.parse(c.data) as { items: DocumentWork[] }).items[0]?.key);
  assert.deepEqual(keys, ['InNote', 'Last']);
});

// scenario: word-citations/Missing detail is shown
test('a missing detail is named and the work is still inserted', async () => {
  const work = { ...chosen('Gap'), hit: hit('Gap', ['journal', 'year']) };
  assert.match(missingText(work.hit) ?? '', /journal, year/);
  assert.equal(missingText(hit('A')), null);
  const doc = new FakeDocument([]);
  await insertCitation(doc, format, [work]);
  assert.equal((await doc.read()).citations.length, 1);
});

test('data of a newer Merlit and citations of other tools are left as they are', async () => {
  const doc = new FakeDocument([{ ...other }, { ...newer }]);
  await insertCitation(doc, format, [chosen('A')]);
  assert.deepEqual(doc.body.slice(0, 2), [other, newer]);
  await doc.configure({ style: 'apa' });
  const state = await doc.read();
  assert.equal(state.citations.length, 2, 'the citation of the other tool is not one of ours');
  assert.deepEqual(state.citations.map((c) => readCitation(c.data).state), ['newer', 'read']);
  const [notice, ...rest] = notices(state);
  assert.ok(notice.includes('newer version of Merlit') && rest.length === 0);
  assert.deepEqual(notices({ ...state, citations: state.citations.slice(1) }), []);
});

test('only our own fields are citations', () => {
  for (const code of [` ADDIN ${CITATION} `, `ADDIN ${CITATION}`, ` addin  ${CITATION} x`]) assert.ok(isCitation(code), code);
  for (const code of ['', 'ADDIN', ' ADDIN EN.CITE ', ` ADDIN ${CITATION}S `, ` REF ${CITATION}`, ` ADDIN ZOTERO_ITEM ${CITATION}`]) assert.ok(!isCitation(code), code);
});

test('data that is not whole is not read, and told', () => {
  const work = { kind: 'misc', fields: { title: 'T' } };
  const data = (item: unknown, version: unknown = VERSION): string => JSON.stringify({ version, text: 'x', items: [item] });
  assert.equal(readCitation(data({ key: 'A', work })).state, 'read');
  const broken = [
    '',
    'null',
    '[]',
    '{}',
    '{"version":1,"text":"x","items":[]}',
    data({ key: 'A' }),
    data({ key: 1, work }),
    data({ key: 'A', work, page: 3 }),
    data({ key: 'A', work: { kind: 'misc', fields: { title: 1 } } }),
    data({ key: 'A', work }, 0),
    data({ key: 'A', work }, '1'),
  ];
  for (const d of broken) assert.equal(readCitation(d).state, 'unreadable', d);
  assert.match(notices({ citations: broken.map((b) => ({ data: b, text: 'x' })), touching: [], bibliographies: [], tracked: false, settings: readSettings(null) })[0], /cannot read/);
});

test('nothing is written when formatting fails or writes nothing', async () => {
  const doc = new FakeDocument(['x']);
  await assert.rejects(insertCitation(doc, () => Promise.reject(new Error('no style')), [chosen('A')]), /no style/);
  const empty = (): Promise<Formatted> => Promise.resolve({ citations: [{ runs: [], keys: ['A'] }], works: [], bibliography: [], hanging_indent: false, problems: [] });
  await assert.rejects(insertCitation(doc, empty, [chosen('A')]), /no text/);
  assert.deepEqual(doc.body, ['x']);
});

// ---- Updating ----

/** A numeric style over a base that has only `titles`: other works keep the details of the document. */
function numbered(titles: Partial<Record<string, string>> = {}) {
  return (_style: string, citations: { items: DocumentWork[] }[]): Promise<Formatted> => {
    const works = new Map<string, string>();
    for (const { key, work } of citations.flatMap((c) => c.items)) if (!works.has(key)) works.set(key, titles[key] ?? work?.fields.title ?? `About ${key}`);
    const number = (key: string): string => `[${String([...works.keys()].indexOf(key) + 1)}]`;
    return Promise.resolve({
      citations: citations.map(({ items }) => ({ keys: items.map((i) => i.key), runs: [{ text: items.map((i) => number(i.key)).join('') }] })),
      bibliography: [...works].map(([key, title]) => ({ key, runs: [{ text: `${number(key)}\t` }, { text: title, italic: true }] })),
      works: [...works].map(([key, title]) => ({ key, kind: 'article', fields: { title }, shown: hit(key) })),
      hanging_indent: true,
      problems: [],
    });
  };
}

/** Paragraphs citing A, B and, in a note, C, up to date, with the bibliography at the end. */
async function made(): Promise<FakeDocument> {
  const doc = new FakeDocument([]);
  for (const key of ['A', 'B']) await insertCitation(doc, numbered(), [chosen(key)]).then(() => (doc.cursor.at = doc.body.length));
  const note: Piece[] = [];
  doc.body.push({ note });
  doc.cursor = { pieces: note, at: 0 };
  await insertCitation(doc, numbered(), [chosen('C')]);
  doc.cursor = { pieces: doc.body, at: doc.body.length };
  await updateDocument(doc, numbered(), { add: true });
  doc.writes = [];
  return doc;
}
const texts = async (doc: FakeDocument): Promise<string> => (await doc.read()).citations.map((c) => c.text).join('');
const lists = async (doc: FakeDocument): Promise<string[][]> => (await doc.read()).bibliographies;

// scenario: word-citations/Moved citations are renumbered
test('moved and deleted citations are renumbered and only what changed is written', async () => {
  const doc = await made();
  assert.equal(await texts(doc), '[1][2][3]');
  assert.deepEqual(await lists(doc), [['[1]\tAbout A', '[2]\tAbout B', '[3]\tAbout C']]);
  assert.deepEqual(await updateDocument(doc, numbered()), { changed: false, notes: [], asked: [], unknown: [] });
  assert.equal(doc.writes.length, 0, 'nothing to write');

  doc.body.unshift(...doc.body.splice(2, 1)); // the note goes first
  assert.equal((await updateDocument(doc, numbered())).changed, true);
  assert.equal(await texts(doc), '[1][2][3]');
  assert.deepEqual(await lists(doc), [['[1]\tAbout C', '[2]\tAbout A', '[3]\tAbout B']]);

  doc.body.splice(0, 1);
  doc.writes = [];
  doc.body.splice(1, 0, { ...(doc.body[0] as FakeField) }); // the user copies A
  await updateDocument(doc, numbered());
  assert.equal(await texts(doc), '[1][1][2]');
  assert.deepEqual(await lists(doc), [['[1]\tAbout A', '[2]\tAbout B']]);
  assert.ok(doc.writes[0]?.citations.every((c) => c?.runs));
  await insertCitation(doc, numbered(), [chosen('B')]); // at the end, as [1]
  doc.writes = [];
  await updateDocument(doc, numbered());
  assert.deepEqual(doc.writes[0]?.citations.map((c) => c !== null), [false, false, false, true]);
  assert.equal(doc.writes[0]?.bibliography, null);

  const empty = new FakeDocument([{ bibliography: ['[1]\tAbout A'] }]);
  await updateDocument(empty, numbered());
  assert.deepEqual(await lists(empty), [['']], 'no citation is left');
});

// scenario: word-citations/Changed details reach the document
// scenario: reference-list/Ingested paper takes over
test('new details reach the data and the bibliography, and the text of the citation stays', async () => {
  const doc = await made();
  await updateDocument(doc, numbered({ B: 'The paper' }));
  assert.deepEqual(doc.writes[0]?.citations.map((c) => c && c.runs), [null, null, null]);
  assert.equal(doc.writes[0]?.citations.filter((c) => c).length, 1);
  assert.match((await doc.read()).citations[1]?.data ?? '', /"title":"The paper"/);
  assert.deepEqual(await lists(doc), [['[1]\tAbout A', '[2]\tThe paper', '[3]\tAbout C']]);
});

// scenario: word-citations/Failed update changes nothing
test('a failed update writes nothing', async () => {
  const doc = await made();
  doc.body.reverse();
  const before = structuredClone(doc.body);
  await assert.rejects(updateDocument(doc, () => Promise.reject(new Error('no style'))), /no style/);
  const gap: typeof format = async (s, c) => {
    const all = await numbered()(s, c);
    return { ...all, citations: all.citations.map((x, i) => (i === 2 ? { ...x, runs: [] } : x)) };
  };
  await assert.rejects(updateDocument(doc, gap), /no text for the citation of A/);
  assert.deepEqual([doc.body, doc.writes], [before, []]);
});

test('with a citation that cannot be read nothing is renumbered, and the reason is told', async () => {
  for (const [data, why] of [['{"version":2}', /newer version/], ['{', /cannot read the data/]] as const) {
    const doc = await made();
    doc.body.reverse();
    doc.body.push({ ...newer, data });
    const before = structuredClone(doc.body);
    await assert.rejects(updateDocument(doc, numbered()), why);
    assert.deepEqual(doc.body, before);
    (doc.body.at(-1) as FakeField).text = ''; // marked as deleted: no longer in the way
    await updateDocument(doc, numbered());
    assert.equal(await texts(doc), '[1][2][3]');
  }
});

// scenario: word-citations/Hand-edited citation is not overwritten silently
test('a text changed by hand stays and is asked about, and its works count', async () => {
  const doc = await made();
  (doc.body[0] as FakeField).text = '[1, my words]';
  doc.body.splice(1, 1);
  const { asked } = await updateDocument(doc, numbered());
  assert.deepEqual(asked.map(({ text, next, count }) => [text, next, count]), [['[1, my words]', '[1]', 1]]);
  assert.equal(await texts(doc), '[1, my words][2]');
  assert.deepEqual(await lists(doc), [['[1]\tAbout A', '[2]\tAbout C']]);
  assert.match(notices(await doc.read()).join(), /changed by hand: 1 citation .*Update asks/);
});

test('a kept text is not asked about again and not renumbered, until it is changed again or saved in the pane', async () => {
  const doc = await made();
  const [a, b] = [doc.body[0] as FakeField, doc.body[1] as FakeField];
  a.text = 'my A';
  b.text = 'my B';
  const ids = (await updateDocument(doc, numbered())).asked.map((e) => e.id);
  assert.equal(ids.length, 2);
  // one answer each
  const left = await updateDocument(doc, numbered(), { answers: { [ids[0]]: 'keep' } });
  assert.deepEqual(left.asked.map((e) => e.text), ['my B']);
  assert.equal((await updateDocument(doc, numbered(), { answers: { [ids[1]]: 'replace' } })).asked.length, 0);
  assert.equal(await texts(doc), 'my A[2][3]');
  assert.match(notices(await doc.read()).join(), /own text is kept in 1 citation .*does not renumber/);
  assert.equal((await updateDocument(doc, numbered())).changed, false);

  doc.body.push(doc.body.shift() as Piece); // A goes behind the bibliography, the numbers change
  assert.deepEqual((await updateDocument(doc, numbered({ A: 'New A' }))).asked, []);
  assert.equal(await texts(doc), '[1][2]my A');
  assert.match(a.data, /"title":"New A"/);
  assert.equal((await updateDocument(doc, numbered({ A: 'New A' }))).changed, false, 'the same data is not written again');
  await updateDocument(doc, numbered(), { style: 'other' });
  assert.equal(a.text, 'my A', 'nor in another style');

  a.text = 'my other A';
  assert.deepEqual((await updateDocument(doc, numbered())).asked.map((e) => e.text), ['my other A']);
  doc.inside = a;
  const at = await doc.atCursor();
  assert.ok(at);
  assert.deepEqual((await updateDocument(doc, numbered(), { edit: { ...at, items: readItems(a), only: false } })).asked, []);
  assert.equal(a.text, '[3]');
  assert.doesNotMatch(a.data, /kept/);
});

test('copies of one changed citation have one answer', async () => {
  const doc = await made();
  const a = doc.body[0] as FakeField;
  a.text = 'mine';
  doc.body.unshift({ ...a });
  const { asked } = await updateDocument(doc, numbered());
  assert.deepEqual(asked.map((e) => e.count), [2]);
  await updateDocument(doc, numbered(), { answers: { [asked[0].id]: 'replace' } });
  assert.equal(await texts(doc), '[1][1][2][3]');
});

// ---- Editing ----

const readItems = (field: FakeField): DocumentWork[] => (JSON.parse(field.data) as DocumentCitation).items;

/** Change the citation of `field` in the pane. */
async function edit(doc: FakeDocument, field: FakeField, change: (works: Chosen[]) => Chosen[], only = false): Promise<void> {
  doc.inside = field;
  const at = await doc.atCursor();
  const read = readCitation(at?.seen[at.index]?.data ?? '');
  assert.ok(at && read.state === 'read');
  const works = change(chosenFrom(read.citation, []));
  await updateDocument(doc, numbered(), { edit: { ...at, items: works.map(itemOf), only } });
}

// scenario: word-citations/Existing citation is edited
test('a citation is changed and no other text: works added, taken out and put in another order', async () => {
  const doc = await made();
  const [a, b] = [doc.body[0] as FakeField, doc.body[1] as FakeField];
  a.data = a.data.replace('"key":"A"', '"key":"A","page":"3","prefix":"see","suffix":"end"');
  const items = readItems(a);
  await edit(doc, a, (works) => {
    assert.deepEqual(works.map(itemOf), items, 'the form gives back what it was given');
    assert.equal(works[0]?.hit.title, 'About A');
    return [{ ...chosen('C'), page: '7' }, { ...works[0], page: '', hideAuthor: true }];
  });
  assert.equal(await texts(doc), '[1][2][3][1]');
  assert.deepEqual(readItems(a).map(({ key, page, prefix, hide_author }) => [key, page, prefix, hide_author]), [['C', '7', undefined, false], ['A', undefined, 'see', true]]);
  assert.deepEqual([b.text, await lists(doc)], ['[3]', [['[1]\tAbout C', '[2]\tAbout A', '[3]\tAbout B']]]);

  // a text that stays is written all the same: the user may have formatted it in part
  doc.writes = [];
  await edit(doc, a, (works) => works);
  assert.deepEqual(doc.writes[0]?.citations.map((c) => c !== null), [true, false, false]);
});

test('a citation that moved is found again, and one that cannot be told from another is not changed', async () => {
  const doc = await made();
  const b = doc.body[1] as FakeField;
  doc.inside = b;
  const at = await doc.atCursor();
  assert.ok(at);
  const change = { ...at, items: [{ key: 'New', hide_author: false }], only: true };
  doc.body.reverse();
  await updateDocument(doc, numbered(), { edit: change });
  assert.deepEqual(readItems(b).map((i) => i.key), ['New']);
  const before = structuredClone(doc.body);
  await assert.rejects(updateDocument(doc, numbered(), { edit: change }), /changed, moved or deleted/);
  const last = doc.body.at(-1) as FakeField;
  doc.inside = last;
  const twin = await doc.atCursor();
  doc.body.unshift({ ...last });
  before.unshift({ ...last });
  assert.ok(twin);
  await assert.rejects(updateDocument(doc, numbered(), { edit: { ...change, ...twin } }), /changed, moved or deleted/);
  assert.deepEqual(doc.body, before);
});

/** Insert at the cursor as the pane does. Gives whether a citation took the works, and whether one was new to it. */
async function insertBeside(doc: FakeDocument, works: Chosen[]): Promise<boolean | null> {
  const at = await doc.beside();
  const into = at && joined(at, works);
  if (!into) await insertCitation(doc, numbered(), works);
  else if (into.added) await updateDocument(doc, numbered(), { edit: { ...at, items: into.items, only: false } });
  return into && into.added;
}

// scenario: word-citations/Works inserted beside a citation join it
test('works inserted one after the other become one citation, each once', async () => {
  const doc = new FakeDocument(['See ']);
  const keys = (): string[] => readItems(doc.body[1] as FakeField).map((i) => i.key);
  assert.equal(await insertBeside(doc, [chosen('A')]), null);
  doc.cursor.at = 2;
  assert.equal(await insertBeside(doc, [chosen('B')]), true);
  assert.equal(await insertBeside(doc, [chosen('C')]), true);
  assert.equal(await insertBeside(doc, [chosen('A')]), false, 'nothing is new');
  assert.equal(await insertBeside(doc, [chosen('B'), chosen('D')]), true);
  assert.deepEqual([doc.body.length, keys()], [2, ['A', 'B', 'C', 'D']]);
  // what is typed for a work that is there goes to it
  assert.equal(await insertBeside(doc, [chosen('B', { page: '7' })]), true);
  assert.deepEqual(readItems(doc.body[1] as FakeField).map((i) => i.page), [undefined, '7', undefined, undefined]);
  // right before it, and in it
  doc.cursor.at = 1;
  await insertBeside(doc, [chosen('E')]);
  doc.inside = doc.body[1] as FakeField;
  await insertBeside(doc, [chosen('F')]);
  assert.deepEqual(keys(), ['E', 'A', 'B', 'C', 'D', 'F']);
  // text between them: a citation of its own
  doc.inside = null;
  doc.body.push(' and ');
  doc.cursor.at = 3;
  assert.equal(await insertBeside(doc, [chosen('A')]), null);
  assert.equal(doc.body.length, 4);
});

// scenario: word-citations/Citations that touch are joined
test('an update makes one citation of those that touch, with each work once', async () => {
  const doc = new FakeDocument([]);
  doc.touches = true;
  for (const key of ['A', 'B', 'C', 'A']) await insertCitation(doc, numbered(), [chosen(key)]).then(() => { doc.cursor.at = doc.body.length; });
  doc.body.push(' ');
  doc.cursor.at = 5;
  await insertCitation(doc, numbered(), [chosen('B')]);
  await updateDocument(doc, numbered());
  assert.deepEqual([doc.body.length, readItems(doc.body[0] as FakeField).map((i) => i.key)], [3, ['A', 'B', 'C']]);
  assert.equal((await updateDocument(doc, numbered())).changed, false);

  // two pages of one work stay, and a page goes before none
  doc.body.length = 0;
  for (const page of ['', '3', '3', '', '5']) {
    doc.cursor.at = doc.body.length;
    await insertCitation(doc, numbered(), [chosen('A', { page })]);
  }
  await updateDocument(doc, numbered());
  assert.deepEqual([doc.body.length, readItems(doc.body[0] as FakeField).map((i) => i.page)], [1, ['3', '5']]);

  // a text by hand stays, and the ones beside it
  doc.body.length = 0;
  for (const key of ['A', 'B', 'C']) {
    doc.cursor.at = doc.body.length;
    await insertCitation(doc, numbered(), [chosen(key)]);
  }
  (doc.body[1] as FakeField).text = '[mine]';
  await updateDocument(doc, numbered());
  assert.deepEqual([doc.body.length, (doc.body[1] as FakeField).text], [3, '[mine]']);
});

test('a citation with a text by hand, or in a document that Merlit cannot update, takes no works', async () => {
  const doc = new FakeDocument([]);
  await insertBeside(doc, [chosen('A')]);
  const a = doc.body[0] as FakeField;
  doc.cursor.at = 1;
  const { text } = a;
  a.text = '[mine]';
  assert.equal(await insertBeside(doc, [chosen('B')]), null);
  assert.deepEqual([a.text, doc.body.length], ['[mine]', 2]);
  a.text = text;
  doc.body.splice(1, 1, ' ', newer);
  assert.equal(await insertBeside(doc, [chosen('B')]), null);
  assert.equal(doc.body.length, 4);
});

// scenario: word-citations/Automatic updating is off
test('with automatic updating off only the one citation is written', async () => {
  const doc = await made();
  assert.equal((await doc.read()).settings.automatic, true);
  await doc.configure({ automatic: false });
  assert.deepEqual((await doc.read()).settings, { style: 'apa', automatic: false, lines: [] });
  doc.body.splice(0, 1); // the others are out of date now
  const b = doc.body[0] as FakeField;
  const rest = structuredClone(doc.body.slice(1));
  await edit(doc, b, (works) => [...works, chosen('D')], true);
  assert.equal(b.text, '[1][2]', 'its numbers are right');
  assert.deepEqual(doc.body.slice(1), rest);
  await updateDocument(doc, numbered());
  assert.equal(await texts(doc), '[1][2][3]');
  assert.equal((await doc.read()).settings.automatic, false, 'an update keeps the switch');
});

// ---- Styles ----

/** `nature`: a raised number; `brackets`: the same text, not raised; `bare`: no bibliography; `apa`: names. */
const styled: typeof format = async (style, citations) => {
  if (style === 'broken') throw new Error("the style 'broken' is not on this computer");
  const all = await numbered()(style, citations);
  const raised = (text: string): Run => ({ text: text.replace(/[[\]]/g, ''), ...(style === 'nature' ? { superscript: true } : {}) });
  const names = (keys: string[]): Run => ({ text: `(${keys.join('; ')})` });
  return {
    ...all,
    citations: all.citations.map((c) => ({ ...c, runs: [style === 'apa' ? names(c.keys) : raised(c.runs.map((r) => r.text).join(''))] })),
    bibliography: style === 'bare' ? [] : all.bibliography.map((e) => ({ ...e, runs: [{ text: `${style === 'apa' ? '' : '1. '}About ${e.key}`, italic: style === 'nature' }] })),
    hanging_indent: style !== 'nature',
  };
};

// scenario: word-citations/Style is switched
test('another style reaches every citation and the bibliography, and takes its own formatting away again', async () => {
  const doc = await made();
  const to = async (style: string): Promise<(typeof doc.writes)[0]> => {
    doc.writes = [];
    await updateDocument(doc, styled, { style });
    assert.equal(doc.writes.length, 1);
    assert.equal((await doc.read()).settings.style, style);
    assert.equal((await updateDocument(doc, styled)).changed, false, 'the document names its style');
    return doc.writes[0];
  };
  const looks = (change: (typeof doc.writes)[0]): (string | null)[] => change.citations.map((c) => (c?.runs ? c.look.join() : null));
  assert.deepEqual(looks(await to('nature')), ['', '', '']);
  assert.equal(await texts(doc), '123');
  assert.match((doc.body[0] as FakeField).data, /"look":\["superscript"\]/);
  // the text is the same and is written again; what was raised by the style is named
  const plain = await to('brackets');
  assert.deepEqual([looks(plain), await texts(doc)], [['superscript', 'superscript', 'superscript'], '123']);
  assert.deepEqual(plain.bibliography?.looks, ['A', 'B', 'C'].map((k) => [`1. About ${k}`, ['italic']]));
  assert.deepEqual([plain.bibliography.anew, plain.bibliography.hanging], [true, true]);
  assert.equal((await to('nature')).bibliography?.hanging, false);
  assert.deepEqual(looks(await to('apa')), ['superscript', 'superscript', 'superscript']);
  assert.equal(await texts(doc), '(A)(B)(C)');
  assert.doesNotMatch((doc.body[0] as FakeField).data, /look/);

  const bare = await updateDocument(doc, styled, { style: 'bare' });
  assert.match(bare.notes.join(), /no bibliography/);
  assert.deepEqual(await lists(doc), [['']]);
  await to('apa');
  assert.deepEqual(await lists(doc), [['About A', 'About B', 'About C']]);
});

// scenario: word-citations/Style is missing on this computer
test('a style that is not there, or cannot write a work, changes nothing', async () => {
  const doc = await made();
  const before = structuredClone([doc.body, doc.settings]);
  await assert.rejects(updateDocument(doc, styled, { style: 'broken' }), /not on this computer/);
  const gap: typeof format = async (s, c) => ({ ...(await styled(s, c)), citations: c.map(({ items }) => ({ keys: items.map((i) => i.key), runs: [] })) });
  await assert.rejects(updateDocument(doc, gap, { style: 'nature' }), /no text for the citation of A/);
  assert.deepEqual([doc.body, doc.settings, doc.writes], [...before, []]);
  // a document that came with a style this computer does not have
  await doc.configure({ style: 'broken' });
  const options: Options[] = [{}, { fallback: 'apa' }, { add: true }];
  for (const o of options) await assert.rejects(updateDocument(doc, styled, o));
  assert.deepEqual(doc.body, before[0]);
  await updateDocument(doc, styled, { style: 'apa' });
  assert.equal(await texts(doc), '(A)(B)(C)');
});

test('the settings of a document are untrusted', () => {
  const none = { style: null, automatic: true, lines: [] };
  for (const bad of [null, 3, 'x', [], { style: 3, automatic: 'no', lines: {} }, { lines: [3, ['x'], ['x', ['blink']], ['x', 'italic']] }]) assert.deepEqual(readSettings(bad), none);
  const good = { style: 'my.csl', automatic: false, lines: [['x', ['italic']]] };
  assert.deepEqual(readSettings(good), good);
  const data = (more: object): string => JSON.stringify({ version: VERSION, text: 'x', items: [{ key: 'A', work: { kind: 'misc', fields: {} } }], ...more });
  assert.equal(readCitation(data({ look: ['bold'], kept: 'y' })).state, 'read');
  for (const bad of [{ user_look: 1 }, { look: 'bold' }, { look: ['blink'] }, { kept: 3 }]) assert.equal(readCitation(data(bad)).state, 'unreadable');
  assert.deepEqual([lookOf([]), lookOf([{ text: 'a', bold: true, italic: true }, { text: 'b', bold: true }])], [[], ['bold']]);
});

test('what a style and the user both made of a text stays the user\'s', async () => {
  const doc = await made();
  await updateDocument(doc, styled, { style: 'nature' });
  const a = doc.body[0] as FakeField;
  a.data = withUserLook(a.data, ['italic', 'superscript']); // the adapter found the text raised and italic before
  assert.match(a.data, /"look":\["superscript"\],"user_look":\["superscript"\]/);
  assert.doesNotMatch(withUserLook((doc.body[1] as FakeField).data, ['italic']), /user_look/);
  assert.equal((await updateDocument(doc, styled)).changed, false);
  doc.writes = [];
  await updateDocument(doc, styled, { style: 'apa' });
  assert.deepEqual(doc.writes[0]?.citations.map((c) => c?.look), [[], ['superscript'], ['superscript']]);
});

test('a document without a style takes the one given, and then names it', async () => {
  const doc = new FakeDocument([]);
  assert.equal((await updateDocument(doc, styled, { fallback: 'nature' })).changed, false, 'nothing is cited yet');
  await insertCitation(doc, styled, [chosen('A')], 'nature');
  await updateDocument(doc, styled, { fallback: 'nature' });
  assert.equal((await doc.read()).settings.style, 'nature');
  await updateDocument(doc, styled, { fallback: 'apa' });
  assert.equal(await texts(doc), '1');
});

// scenario: word-citations/Work unknown to this base
test('the works that only the document has are named', async () => {
  const doc = await made();
  const alone: typeof format = async (s, c) => {
    const all = await numbered()(s, c);
    return { ...all, works: all.works.map((w) => (w.key === 'B' ? { ...w, shown: { ...w.shown, source: 'document' } } : w)) };
  };
  const { changed, unknown } = await updateDocument(doc, alone);
  assert.deepEqual([changed, unknown.map((w) => w.key)], [false, ['B']]);
});

test('a change of the document during the update is not written over', async () => {
  const doc = await made();
  let times = 0;
  const meanwhile: typeof format = (s, c) => {
    if (times++ === 0) doc.body.unshift(...doc.body.splice(1, 1));
    return numbered({ A: 'New' })(s, c);
  };
  await updateDocument(doc, meanwhile);
  assert.deepEqual([times, doc.writes.length], [2, 1]);
  assert.deepEqual(await lists(doc), [['[1]\tAbout B', '[2]\tNew', '[3]\tAbout C']]);

  const restless: typeof format = (s, c) => {
    doc.body.unshift({ ...(doc.body[1] as FakeField) });
    return numbered({ A: 'Newer' })(s, c);
  };
  await assert.rejects(updateDocument(doc, restless), /kept changing/);
  assert.equal(doc.writes.length, 1);
});

test('the bibliography is made once, on request, and a copy is told', async () => {
  const doc = await made();
  await assert.rejects(updateDocument(doc, numbered(), { add: true }), /already has a bibliography/);
  doc.body.push({ bibliography: ['old'] });
  doc.tracked = true;
  const { notes } = await updateDocument(doc, numbered());
  assert.match(notes.join(), /Track changes/);
  const [first, second] = await lists(doc);
  assert.deepEqual(first, second);
  assert.match(notices(await doc.read()).join(), /2 copies of its bibliography/);
  doc.body.splice(3); // deleted by the user: it does not come back
  await updateDocument(doc, numbered({ A: 'New' }));
  assert.deepEqual(await lists(doc), []);
  await assert.rejects(updateDocument(new FakeDocument(['x']), numbered(), { add: true }), /no citation/);
  const bare: typeof format = async (s, c) => ({ ...(await numbered()(s, c)), bibliography: [] });
  await assert.rejects(updateDocument(doc, bare, { add: true }), /no bibliography/);
});

test('the paragraphs of a bibliography stay with their works', () => {
  const lines = (works: string[]): string[] => works.map((w, i) => `[${String(i + 1)}]\t${w}`);
  const of = (old: string, next: string): (number | null)[] => paragraphsFor(lines(Array.from(old)), lines(Array.from(next)));
  assert.deepEqual(of('abcd', 'bcd'), [1, 2, 3]);
  assert.deepEqual(of('abcd', 'bcda'), [1, 2, 3, null]);
  assert.deepEqual(of('abd', 'abcd'), [0, 1, null, 2]);
  assert.deepEqual(of('axc', 'ayc'), [0, 1, 2], 'another work takes the paragraph');
  assert.deepEqual(of('b', 'ab'), [0, null], 'nothing can be put in front');
  const all = ['a', 'b', 'c', 'a'];
  const some = Array.from({ length: 16 }, (_, bits) => all.filter((_, i) => bits & (1 << i)).join('')).filter(Boolean);
  for (const old of some) {
    for (const next of some) {
      const from = of(old, next);
      const used = from.filter((n) => n !== null);
      assert.ok(from.length === next.length && from[0] !== null, `${old} ${next}`);
      assert.ok(used.every((n, i) => n < old.length && (i === 0 || n > used[i - 1])), `${old} ${next}`);
    }
  }
});

test('a line of which only the number changes is known', () => {
  assert.deepEqual(renumbered('[1]\tA', '[12]\tA'), ['[1]', '[12]']);
  for (const [old, next] of [['[1]\tA', '[1]\tB'], ['A', 'A'], ['A', '[1]\tA'], ['\tA', '1\tA']]) assert.equal(renumbered(old, next), null);
});

test('notes are put among the citations of the text in document order', async () => {
  let rounds = 0;
  const before = (pairs: [number, number][]): Promise<boolean[]> => {
    rounds += 1;
    return Promise.resolve(pairs.map(([a, b]) => a < b));
  };
  assert.deepEqual(await merged([], [1, 2], before), [1, 2]);
  assert.deepEqual(await merged([1, 2], [], before), [1, 2]);
  const all = Array.from({ length: 200 }, (_, i) => i);
  for (const every of [2, 3, 7, 50]) {
    rounds = 0;
    const list = all.filter((i) => i % every !== 0);
    assert.deepEqual(await merged(list, all.filter((i) => i % every === 0), before), all);
    assert.ok(rounds <= 8, String(rounds));
  }
});

// ---- Correction pass 1 ----

test('a citation that has a twin in what the pane saw is not written when one of them was deleted meanwhile', async () => {
  const doc = await made();
  const first = doc.body[0] as FakeField;
  doc.body.splice(1, 0, { ...first });
  doc.inside = first;
  const at = await doc.atCursor();
  assert.ok(at);
  assert.equal(at.seen.filter((c) => c.data === first.data && c.text === first.text).length, 2);
  doc.body.splice(1, 1); // the twin is gone
  const before = structuredClone(doc.body);
  await assert.rejects(updateDocument(doc, numbered(), { edit: { ...at, items: [{ key: 'New', hide_author: false }], only: false } }), /changed, moved or deleted/);
  assert.deepEqual(doc.body, before);
});

test('an edit with automatic updating off names the style in a document that names none', async () => {
  const doc = await made();
  doc.settings = { automatic: false };
  assert.equal((await doc.read()).settings.style, null);
  await edit(doc, doc.body[0] as FakeField, (works) => works, true);
  assert.equal((await doc.read()).settings.style, 'apa');
  assert.equal((await doc.read()).settings.automatic, false);
});

test('a write that fails before the first change takes nothing back', async () => {
  const seen = await (await made()).read();
  let runs = 0;
  // a context without a document: reading it fails before anything is queued
  const run = ((batch: (c: unknown) => Promise<unknown>) => {
    runs += 1;
    return batch({});
  }) as Parameters<typeof writeOrTakeBack>[0];
  const read = (): Promise<typeof seen> => {
    throw new Error('read must not be called');
  };
  const changes = { citations: [], bibliography: null, added: null, settings: null };
  await assert.rejects(writeOrTakeBack(run, read, seen, changes), TypeError);
  assert.equal(runs, 1, 'no undo, no second run');
});

// ---- The conversion of an EndNote document ----

const preview = (more: Partial<Preview> = {}): Preview => ({
  id: 'p1',
  converted: 1,
  matched: [{ key: 'A', title: 'About A', paper: true, same_doi: true }],
  to_add: [{ key: 'B', kind: 'book', fields: [['title', 'About B']], missing: ['year'] }],
  left: [],
  asks: [],
  list_kept: null,
  problems: [],
  ...more,
});

// scenario: word-citations/Preview before converting
// scenario: word-citations/Cancelled conversion
// scenario: word-citations/Confirmed conversion
test('a conversion sends the previewed document, opens the copy and leaves the document as it is', async () => {
  const doc = new FakeDocument(['Text ', { ...other }]);
  const before = await (await doc.file()).text();
  const shown = await previewOf(doc, async (file) => preview({ left: [{ text: await file.text(), place: 'the text', why: '' }] }));
  assert.equal(shown.preview.left[0].text, before);
  assert.deepEqual([doc.opened, doc.writes], [[], []], 'a preview that is cancelled did nothing');

  doc.body.push('typed after the preview');
  const sent: string[] = [];
  const said = await convert(doc, shown, async (file, id) => {
    sent.push(await file.text(), id);
    return { document: 'UEs=' };
  });
  assert.deepEqual([sent, doc.opened, doc.writes], [[before, 'p1'], ['UEs='], []]);
  assert.match(said, /unchanged.*1 new work is in the references.*new window.*Update/);
  assert.equal(doc.body.length, 3);
});

test('a conversion that fails opens nothing and says what is in the library', async () => {
  const doc = new FakeDocument(['Text']);
  const file = await doc.file();
  const fails = (why: Error, more = {}): Promise<string> => convert(doc, { file, preview: preview(more) }, () => Promise.reject(why));
  await assert.rejects(fails(new Refused('your library changed since the preview', false)), /changed since the preview\. Nothing was added.*Preview the conversion again/);
  await assert.rejects(fails(new TypeError('Failed to fetch')), /may be in your library already.*no work is added twice/);
  await assert.rejects(fails(new TypeError('Failed to fetch'), { to_add: [] }), /Nothing was added/);
  assert.deepEqual(doc.opened, []);
  doc.openCopy = () => Promise.reject(new Error('no window'));
  const made = (): Promise<{ document: string }> => Promise.resolve({ document: 'UEs=' });
  await assert.rejects(convert(doc, { file, preview: preview() }, made), /did not open the copy \(no window\)\. 1 new work is in the references.*Preview the conversion again/);
});

test('a converted document says what to do until it is updated', async () => {
  const doc = await made();
  doc.settings = null;
  const asked = doc.body[1] as FakeField;
  asked.text = 'B (2020)'; // as the converter leaves a form that Merlit has not
  assert.match(notices(await doc.read()).join('\n'), /before Merlit converted them.*click Update.*\n.*1 citation.*Update asks/);
  const { asked: asks } = await updateDocument(doc, numbered());
  assert.deepEqual(asks.map((a) => a.text), ['B (2020)']);
  assert.doesNotMatch(notices(await doc.read()).join(), /converted/);
  assert.deepEqual(notices(await new FakeDocument(['x']).read()), []);
  assert.doesNotMatch(notices(await new FakeDocument([newer]).read()).join(), /converted/);
});

test('the file of the document is put together from its slices and always closed', async () => {
  const parts = [[1, 2], [3]];
  let closed = 0;
  const word = (size: number, bad = -1): Parameters<typeof fileOf>[0] => ({
    getFileAsync: (_type, _options, done) => {
      done({
        status: 'succeeded',
        error: null,
        value: {
          size,
          sliceCount: parts.length,
          getSliceAsync: (i, slice) => { slice(i === bad ? { status: 'failed', value: { data: [] }, error: { message: 'no slice' } } : { status: 'succeeded', value: { data: parts[i] }, error: null }); },
          closeAsync: (end) => {
            closed += 1;
            end({ status: 'succeeded', value: null, error: null });
          },
        },
      });
    },
  });
  assert.deepEqual([...new Uint8Array(await (await fileOf(word(3))).arrayBuffer())], [1, 2, 3]);
  await assert.rejects(fileOf(word(3, 1)), /no slice/);
  await assert.rejects(fileOf(word(DOCUMENT_MAX + 1)), /larger than 100 MB/);
  assert.equal(closed, 3);
});
