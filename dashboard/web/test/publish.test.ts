import { test } from 'vitest';
import assert from 'node:assert/strict';
import { publishButton, type PublishStatus } from '../src/publish.js';

const main = (files: number, ahead: number, busy = false): PublishStatus => ({ branch: 'main', files, ahead, busy });

test('the label counts changed files and unpushed commits', () => {
  assert.equal(publishButton(main(3, 0)).label, 'Publish (3)');
  assert.equal(publishButton(main(0, 2)).label, 'Publish (0) ↑2');
  assert.equal(publishButton(null).label, 'Publish (?)');
  assert.equal(publishButton(main(3, 0), true).label, 'Publishing…');
});

test('it is disabled with nothing to publish, while busy, off main or unknown', () => {
  assert.equal(publishButton(main(3, 0)).disabled, false);
  assert.equal(publishButton(main(0, 1)).disabled, false);
  assert.equal(publishButton(main(0, 0)).disabled, true);
  assert.equal(publishButton(main(3, 0, true)).disabled, true);
  assert.equal(publishButton({ branch: 'feat/x', files: 3, ahead: 0, busy: false }).disabled, true);
  assert.match(publishButton({ branch: 'feat/x', files: 3, ahead: 0, busy: false }).title, /main only/);
  assert.equal(publishButton(null).disabled, true);
  assert.equal(publishButton(main(3, 0), true).disabled, true);
});
