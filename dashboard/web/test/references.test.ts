import { readFileSync } from 'node:fs';
import { test } from 'vitest';
import assert from 'node:assert/strict';
import { doiHref, fieldsOf, formFields, matches, safeHref, TYPES, typeOf, valuesOf } from '../src/references/references.js';
import type { ReferenceView } from '../src/generated/api.js';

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

test('the types are those of the core', () => {
  const rust = readFileSync(new URL('../../../crates/core/src/references.rs', import.meta.url), 'utf8');
  const strings = (s: string) => [...s.matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  const core = [...rust.matchAll(/Type \{ name: "([^"]+)", kinds: &\[([^\]]+)\], required: &\[([^\]]+)\] \}/g)].map((m) => ({ name: m[1], kinds: strings(m[2]), required: strings(m[3]) }));
  assert.ok(core.length > 0);
  assert.deepEqual(TYPES.map(({ name, kinds, required }) => ({ name, kinds, required })), core);
  assert.ok(TYPES.every((t) => t.kind === t.kinds[0]));
});
