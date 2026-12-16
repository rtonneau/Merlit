import { test } from 'vitest';
import assert from 'node:assert/strict';
import { CITATION, insertCitation, isCitation, merged, missingText, notices, readCitation, VERSION, type Chosen } from '../src/word/document.js';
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
  const keys = (await doc.citations()).map((d) => (JSON.parse(d) as { items: DocumentWork[] }).items[0]?.key);
  assert.deepEqual(keys, ['InNote', 'Last']);
});

// scenario: word-citations/Missing detail is shown
test('a missing detail is named and the work is still inserted', async () => {
  const work = { ...chosen('Gap'), hit: hit('Gap', ['journal', 'year']) };
  assert.match(missingText(work.hit) ?? '', /journal, year/);
  assert.equal(missingText(hit('A')), null);
  const doc = new FakeDocument([]);
  await insertCitation(doc, format, [work]);
  assert.equal((await doc.citations()).length, 1);
});

test('data of a newer Merlit and citations of other tools are left as they are', async () => {
  const doc = new FakeDocument([{ ...other }, { ...newer }]);
  await insertCitation(doc, format, [chosen('A')]);
  assert.deepEqual(doc.body.slice(0, 2), [other, newer]);
  const data = await doc.citations();
  assert.equal(data.length, 2, 'the citation of the other tool is not one of ours');
  assert.deepEqual(data.map((d) => readCitation(d).state), ['newer', 'read']);
  const [notice, ...rest] = notices(data);
  assert.ok(notice.includes('newer version of Merlit') && rest.length === 0);
  assert.deepEqual(notices([data[1] ?? '']), []);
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
  assert.match(notices(broken)[0] ?? '', /cannot read/);
});

test('nothing is written when formatting fails or writes nothing', async () => {
  const doc = new FakeDocument(['x']);
  await assert.rejects(insertCitation(doc, () => Promise.reject(new Error('no style')), [chosen('A')]), /no style/);
  const empty = (): Promise<Formatted> => Promise.resolve({ citations: [{ runs: [], keys: ['A'] }], works: [] });
  await assert.rejects(insertCitation(doc, empty, [chosen('A')]), /no text/);
  assert.deepEqual(doc.body, ['x']);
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
