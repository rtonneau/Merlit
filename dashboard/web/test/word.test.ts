import { test } from 'vitest';
import assert from 'node:assert/strict';
import { CITATION, insertCitation, isCitation, merged, missingText, notices, readCitation, VERSION, type Chosen } from '../src/word/document.js';
import { paragraphsFor, renumbered } from '../src/word/bibliography.js';
import { updateDocument } from '../src/word/update.js';
import { FakeDocument, type FakeField, type Piece } from '../src/word/fakeDocument.js';
import type { Formatted, Hit } from '../src/word/service.js';
import type { DocumentWork } from '../src/generated/api.js';

const hit = (key: string, missing: string[] = []): Hit => ({ key, source: 'paper', kind: 'article', authors: null, title: null, year: null, container: null, missing });
const chosen = (key: string, more: Partial<Chosen> = {}): Chosen => ({ hit: hit(key), page: '', prefix: '', suffix: '', hideAuthor: false, ...more });

/** The service: writes the keys; the base has `Old` under the key `New`. */
function format(_style: string, citations: { items: DocumentWork[] }[]): Promise<Formatted> {
  const keys = citations.map((c) => c.items.map((i) => (i.key === 'Old' ? 'New' : i.key)));
  return Promise.resolve({
    citations: keys.map((k) => ({ keys: k, runs: [{ text: `(${k.join('; ')}` }, { text: ')', italic: true }] })),
    works: [...new Set(keys.flat())].reverse().map((k) => ({ key: k, kind: 'article', fields: { title: `About ${k}` }, source: 'paper' })),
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
  assert.match(notices({ citations: broken.map((b) => ({ data: b, text: 'x' })), bibliographies: [], tracked: false })[0], /cannot read/);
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
      works: [...works].map(([key, title]) => ({ key, kind: 'article', fields: { title } })),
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
  await updateDocument(doc, numbered(), true);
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
  assert.deepEqual(await updateDocument(doc, numbered()), { changed: false, notes: [] });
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

test('a text changed by hand stays and is told, and its works count', async () => {
  const doc = await made();
  (doc.body[0] as FakeField).text = '[1, my words]';
  doc.body.splice(1, 1);
  await updateDocument(doc, numbered());
  assert.equal(await texts(doc), '[1, my words][2]');
  assert.deepEqual(await lists(doc), [['[1]\tAbout A', '[2]\tAbout C']]);
  assert.match(notices(await doc.read()).join(), /changed by hand, left unchanged: 1 citation /);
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
  await assert.rejects(updateDocument(doc, numbered(), true), /already has a bibliography/);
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
  await assert.rejects(updateDocument(new FakeDocument(['x']), numbered(), true), /no citation/);
  const bare: typeof format = async (s, c) => ({ ...(await numbered()(s, c)), bibliography: [] });
  await assert.rejects(updateDocument(doc, bare, true), /no bibliography/);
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
