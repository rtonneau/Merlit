import { test } from 'vitest';
import assert from 'node:assert/strict';
import { issueTitle, issueTone, layoutOf } from '../src/shell/shell.js';

// scenario: desktop-app/Browser keeps its header
test('the App window gets the status bar, a browser tab the header', () => {
  assert.equal(layoutOf({ ipc: { postMessage: () => {} } }), 'bar');
  assert.equal(layoutOf({}), 'header');
});

// scenario: desktop-app/Counts stay visible
test('the Issues count is red when an open issue is an error', () => {
  assert.equal(issueTone(null), 'unknown');
  assert.equal(issueTone({ open: 3, errors: 0 }), 'ok');
  assert.equal(issueTone({ open: 3, errors: 1 }), 'error');
  assert.equal(issueTitle({ open: 3, errors: 2 }), '2 open error issue(s)');
  assert.equal(issueTitle({ open: 0, errors: 0 }), 'no open error issue');
  assert.equal(issueTitle(null), '');
});
