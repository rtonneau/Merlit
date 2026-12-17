import { readFileSync } from 'node:fs';
import { test } from 'vitest';
import assert from 'node:assert/strict';
import { doiHref, fieldsOf, formFields, IMPORT_FILE_MAX, importBody, importNote, importState, importTicks, matches, safeHref, TYPES, typeOf, valuesOf } from '../src/references/references.js';
import type { ReferenceImportEntry, ReferenceView } from '../src/generated/api.js';

const ref: ReferenceView = {
  key: 'Doe_2020',
  kind: 'article',
  missing: [],
  paper: null,
  fields: [
    { name: 'author', value: 'Doe, Jane' },
    { name: 'title', value: 'Water radiolysis' },
    { name: 'year', value: '2020' },
  ],
};

test('links go to http and https addresses only', () => {
  assert.equal(safeHref('https://example.org/a b'), 'https://example.org/a%20b');
  assert.equal(safeHref('javascript:alert(1)'), null);
  assert.equal(safeHref('data:text/html,x'), null);
  assert.equal(safeHref('file:///C:/x'), null);
  assert.equal(safeHref('not a url'), null);
  assert.equal(doiHref('10.1000/abc'), 'https://doi.org/10.1000/abc');
  assert.equal(doiHref('https://doi.org/10.1000/abc'), 'https://doi.org/10.1000/abc');
  assert.equal(doiHref('javascript:alert(1)'), null);
  assert.equal(doiHref('see the paper'), null);
});

test('the form shows the details of the type first, and keeps every field the reference has', () => {
  assert.deepEqual(formFields('article', []).slice(0, 4), ['author', 'title', 'journal', 'year']);
  assert.ok(formFields('article', ['note', 'doi']).includes('note'));
  assert.equal(formFields('article', ['doi']).filter((n) => n === 'doi').length, 1);
  assert.equal(typeOf('inbook')?.name, 'chapter');
  assert.equal(typeOf('unknown'), undefined);
});

test('a save sends the filled fields, trimmed, and the ones the form does not know', () => {
  const values = { ...valuesOf(ref.fields), journal: '  ', note: ' kept ' };
  assert.deepEqual(fieldsOf('article', values), [
    { name: 'author', value: 'Doe, Jane' },
    { name: 'title', value: 'Water radiolysis' },
    { name: 'year', value: '2020' },
    { name: 'note', value: 'kept' },
  ]);
});

test('the filter takes every word, in the key and in the values', () => {
  assert.ok(matches(ref, ''));
  assert.ok(matches(ref, 'doe radiolysis'));
  assert.ok(matches(ref, 'DOE_2020'));
  assert.ok(!matches(ref, 'doe 1999'));
});

const entry = (line: number, more: Partial<ReferenceImportEntry> = {}): ReferenceImportEntry => ({ line, reference: { ...ref, key: '' }, duplicate: null, twin: null, ...more });

// scenario: reference-list/Imported from a file
test('an import ticks the new entries only, and sends what is ticked', () => {
  const entries = [
    entry(1),
    entry(5, { duplicate: { key: 'Doe_2020', paper: null, same_doi: true } }),
    entry(9, { duplicate: { key: 'T_2099', paper: '2099_T_p', same_doi: false } }),
    entry(12, { twin: { line: 1, same_doi: true } }),
    entry(15, { twin: { line: 1, same_doi: false } }),
  ];
  assert.deepEqual(entries.map(importState), ['new', 'duplicate', 'likely', 'duplicate', 'likely']);
  assert.deepEqual(entries.map(importNote), [
    '',
    'same DOI as the listed reference Doe_2020',
    'same title and year as the paper 2099_T_p',
    'same DOI as line 1 of this file',
    'same title and year as line 1 of this file',
  ]);
  const ticks = importTicks(entries);
  assert.deepEqual(ticks, [true, false, false, false, false]);
  ticks[2] = true;
  assert.deepEqual(importBody(entries, ticks), [
    { kind: 'article', fields: ref.fields, accept_likely: false },
    { kind: 'article', fields: ref.fields, accept_likely: true },
  ]);
});

test('after the base changed, the ticks stay but for the entries that became a duplicate', () => {
  const likely = { duplicate: { key: 'A_2000', paper: null, same_doi: false } };
  const before = { entries: [entry(1), entry(2), entry(3), entry(4, likely), entry(5)], ticks: [true, true, true, true, false] };
  const now = [entry(1), entry(2, { duplicate: { key: 'B_2000', paper: null, same_doi: true } }), entry(3, likely), entry(4, likely), entry(5)];
  assert.deepEqual(importTicks(now, before), [true, false, false, true, false]);
});

test('the size limit of an import is that of the server', () => {
  const rust = readFileSync(new URL('../../src/references.rs', import.meta.url), 'utf8');
  const factors = /IMPORT_FILE_MAX: usize = ([\d* ]+);/.exec(rust)?.[1].split('*').map(Number) ?? [];
  assert.equal(factors.reduce((a, b) => a * b, 1), IMPORT_FILE_MAX);
});

test('the types are those of the core', () => {
  const rust = readFileSync(new URL('../../../crates/core/src/references.rs', import.meta.url), 'utf8');
  const strings = (s: string) => [...s.matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  const core = [...rust.matchAll(/Type \{\s*name: "([^"]+)",\s*kinds: &\[([^\]]+)\],\s*required: &\[([^\]]+)\],?\s*\}/g)].map((m) => ({ name: m[1], kinds: strings(m[2]), required: strings(m[3]) }));
  assert.ok(core.length > 0);
  assert.deepEqual(TYPES.map(({ name, kinds, required }) => ({ name, kinds, required })), core);
  assert.ok(TYPES.every((t) => t.kind === t.kinds[0]));
});
