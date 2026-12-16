import { test } from 'vitest';
import assert from 'node:assert/strict';
import { copyText, countText, isError, lineOf, newErrors, newestId, resultText, sourceText, visible } from '../src/log/log.js';
import { VIEWS } from '../src/screen/index.js';
import type { LogEntry } from '../src/generated/api.js';

const entry = (over: Partial<LogEntry>): LogEntry => ({
  id: 1, time: '2026-12-16T10:20:30+01:00', kind: 'action', name: 'Create collection', source: 'user',
  outcome: 'done', reason: '', count: 1, last: '2026-12-16T10:20:30+01:00', ...over,
});
const done = entry({ id: 1, reason: 'made Thesis' });
const refused = entry({ id: 2, name: 'Create collection', outcome: 'refused', reason: 'a name cannot be empty', source: 'agent' });
const failed = entry({ id: 3, name: 'Batch ended', outcome: 'failed', reason: 'exit 1' });
const error = entry({ id: 4, kind: 'error', name: 'GET /api/papers/x', outcome: null, reason: 'HTTP 404', count: 3, last: '2026-12-16T10:25:00+01:00' });
const detail = entry({ id: 5, kind: 'detail', name: 'Save', outcome: null });
const all = [detail, error, failed, refused, done];
const plain = { errorsOnly: false, details: false, query: '' };

test('the agent can open the Log view', () => {
  assert.ok((VIEWS as readonly string[]).includes('Log'));
});

// scenario: dashboard/Details show a button that sends nothing
test('the details show only when switched on', () => {
  assert.deepEqual(visible(all, plain).map((e) => e.id), [4, 3, 2, 1]);
  assert.deepEqual(visible(all, { ...plain, details: true }).map((e) => e.id), [5, 4, 3, 2, 1]);
});

// scenario: dashboard/Log is narrowed and copied
test('errors only keeps the errors and the refused or failed actions', () => {
  assert.deepEqual(all.filter(isError).map((e) => e.id), [4, 3, 2]);
  assert.deepEqual(visible(all, { ...plain, errorsOnly: true }).map((e) => e.id), [4, 3, 2]);
});

// scenario: dashboard/Log is narrowed and copied
test('the search matches the name, the reason, the source and the result, whatever the case', () => {
  assert.deepEqual(visible(all, { ...plain, query: 'EMPTY' }).map((e) => e.id), [2]);
  assert.deepEqual(visible(all, { ...plain, query: 'get /api' }).map((e) => e.id), [4]);
  assert.deepEqual(visible(all, { ...plain, query: 'agent' }).map((e) => e.id), [2]);
  assert.deepEqual(visible(all, { ...plain, query: 'refused' }).map((e) => e.id), [2]);
  assert.deepEqual(visible(all, { ...plain, query: '  ' }).map((e) => e.id), [4, 3, 2, 1]);
  assert.deepEqual(visible(all, { ...plain, errorsOnly: true, query: 'create' }).map((e) => e.id), [2]);
});

// scenario: dashboard/Log is narrowed and copied
test('copy gives one line per entry shown, with the source as You or Agent', () => {
  assert.equal(sourceText(done), 'You');
  assert.equal(sourceText(refused), 'Agent');
  assert.equal(resultText(error), 'error');
  assert.equal(resultText(detail), '');
  assert.equal(countText(error), '3 times, last 2026-12-16 10:25:00');
  assert.equal(lineOf(done), '2026-12-16 10:20:30\tCreate collection\tYou\tdone\tmade Thesis\t');
  assert.equal(
    copyText([error, refused]),
    '2026-12-16 10:20:30\tGET /api/papers/x\tYou\terror\tHTTP 404\t3 times, last 2026-12-16 10:25:00\n' +
      '2026-12-16 10:20:30\tCreate collection\tAgent\trefused\ta name cannot be empty\t',
  );
  assert.equal(copyText([]), '');
});

// scenario: dashboard/New errors are counted on the tab
test('the tab counts the errors above the last seen id, and a trimmed Log does not break it', () => {
  assert.equal(newestId(all), 5);
  assert.equal(newestId([]), 0);
  assert.equal(newErrors(all, 0), 3);
  assert.equal(newErrors(all, 2), 2);
  assert.equal(newErrors(all, 5), 0);
  // the oldest entries were dropped: the mark is below every id left, and only the errors above it count
  assert.equal(newErrors([error, failed], 2), 2);
  assert.equal(newErrors([error], 3), 1);
  assert.equal(newErrors([error], 4), 0);
  // the mark of an older Log is above the newest id: every error is new
  assert.equal(newErrors(all, 99), 3);
});
