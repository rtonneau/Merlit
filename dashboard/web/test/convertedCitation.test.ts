import { test } from 'vitest';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { isCitation, readCitation } from '../src/word/document.js';

// A citation as the EndNote converter writes it (crates/word/tests/endnote.rs makes this file and checks it is
// current): the pane must recognise its field and read its data.
const sample = JSON.parse(readFileSync(new URL('../../../crates/word/tests/data/converted-citation.json', import.meta.url), 'utf8')) as {
  code: string;
  data: string;
};

test('the pane recognises the field the converter writes', () => {
  assert.equal(isCitation(sample.code), true);
});

test('the pane reads the data the converter writes', () => {
  const read = readCitation(sample.data);
  assert.ok(read.state === 'read');
  assert.equal(read.citation.text, '(see Doe and Roe, 2019, p. 12-14 for details)');
  assert.equal(read.citation.items.length, 1);
  assert.deepEqual([read.citation.items[0].key, read.citation.items[0].page], ['Doe_2019', '12-14']);
});
