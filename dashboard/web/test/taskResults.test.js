import assert from 'node:assert/strict';
import { test } from 'node:test';

import { isDecided, resultLine, resultLines } from '../src/taskResults.js';

test('resultLine shows the outcome and the reason when there is one', () => {
  assert.equal(resultLine({ name: 'a', outcome: 'created' }), 'a: created');
  assert.equal(resultLine({ name: 'b', outcome: 'skipped', reason: 'no ruling' }), 'b: skipped (no ruling)');
});

test('resultLines tolerates a missing list', () => {
  assert.deepEqual(resultLines(undefined), []);
  assert.deepEqual(resultLines([{ name: 'a', outcome: 'exists' }]), ['a: exists']);
});

test('isDecided is true only for a decided issue', () => {
  assert.equal(isDecided({ status: 'decided' }), true);
  assert.equal(isDecided({ status: 'open' }), false);
  assert.equal(isDecided({ status: 'done' }), false);
  assert.equal(isDecided(null), false);
});
