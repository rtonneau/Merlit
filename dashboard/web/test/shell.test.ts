import { test } from 'vitest';
import assert from 'node:assert/strict';
import { issueTitle, issueTone, layoutOf } from '../src/shell/shell.js';

// scenario: desktop-app/Browser shows the counts in the nav bar
test('the App window gets the status bar, a browser tab the counts in its nav bar', () => {
  assert.equal(layoutOf({ ipc: { postMessage: () => {} } }), 'bar');
  assert.equal(layoutOf({}), 'header');
});

// scenario: desktop-app/Status bar keeps the counts
test('the Issues count is red when an open issue is an error', () => {
  assert.equal(issueTone(null), 'unknown');
  assert.equal(issueTone({ open: 3, errors: 0 }), 'ok');
  assert.equal(issueTone({ open: 3, errors: 1 }), 'error');
  assert.equal(issueTitle({ open: 3, errors: 2 }), '2 open error issue(s)');
  assert.equal(issueTitle({ open: 0, errors: 0 }), 'no open error issue');
  assert.equal(issueTitle(null), '');
});
