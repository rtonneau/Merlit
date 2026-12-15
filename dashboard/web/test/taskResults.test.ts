import assert from 'node:assert/strict';
import { test } from 'vitest';

import { diffLines, fileNote, isDecided, resultLine, resultLines, sizeText } from '../src/taskResults.js';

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

// scenario: dashboard/Change set is reviewed by file
test('diffLines keeps what is shared and marks what went and what came', () => {
  assert.deepEqual(diffLines('a\nb\nc\n', 'a\nB\nc\n'), [
    { kind: 'same', text: 'a' },
    { kind: 'del', text: 'b' },
    { kind: 'add', text: 'B' },
    { kind: 'same', text: 'c' },
  ]);
  // lines inserted and removed apart from each other
  assert.deepEqual(
    diffLines('1\n2\n3\n4\n', '0\n1\n3\n4\n5\n').map((l) => l.kind + l.text),
    ['add0', 'same1', 'del2', 'same3', 'same4', 'add5'],
  );
  // an added or removed file has one side only
  assert.deepEqual(diffLines(null, 'x\ny'), [
    { kind: 'add', text: 'x' },
    { kind: 'add', text: 'y' },
  ]);
  assert.deepEqual(diffLines('x\n', null), [{ kind: 'del', text: 'x' }]);
  assert.deepEqual(diffLines('same\n', 'same\n'), [{ kind: 'same', text: 'same' }]);
  assert.deepEqual(diffLines('', ''), []);
});

test('diffLines does not match two long texts line by line', () => {
  const many = (prefix: string) => Array.from({ length: 2500 }, (_, i) => `${prefix}${String(i)}`).join('\n');
  const d = diffLines(`top\n${many('x')}\nend`, `top\n${many('y')}\nend`);
  assert.equal(d[0].kind, 'same');
  assert.equal(d.filter((l) => l.kind === 'del').length, 2500);
  assert.equal(d.filter((l) => l.kind === 'add').length, 2500);
  assert.equal(d[d.length - 1].text, 'end');
});

// scenario: dashboard/Change set is reviewed by file
test('sizeText and fileNote say what happened to a file and how big it is', () => {
  assert.equal(sizeText(null), '-');
  assert.equal(sizeText(37), '37 B');
  assert.equal(sizeText(1234), '1.2 kB');
  assert.equal(sizeText(2_500_000), '2.5 MB');
  assert.equal(fileNote({ kind: 'added', generated: false, before_bytes: null, after_bytes: 12 }), 'added, 12 B');
  assert.equal(fileNote({ kind: 'removed', generated: false, before_bytes: 5, after_bytes: null }), 'removed, 5 B');
  assert.equal(fileNote({ kind: 'changed', generated: true, before_bytes: 1000, after_bytes: 1500 }), 'changed, 1.0 kB to 1.5 kB; regenerated on accept');
});
