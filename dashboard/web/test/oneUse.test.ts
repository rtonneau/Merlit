import { test } from 'vitest';
import assert from 'node:assert/strict';
import { oneUse } from '../src/oneUse.js';

test('a click can be taken once, and nothing can be taken without one', () => {
  const click = oneUse();
  assert.equal(click.take(), false);
  click.mark();
  click.mark();
  assert.equal(click.take(), true);
  assert.equal(click.take(), false, 'a panel that mounts again gets nothing');
});
