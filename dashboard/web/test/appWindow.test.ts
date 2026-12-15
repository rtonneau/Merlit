import { test } from 'vitest';
import assert from 'node:assert/strict';
import { answerClose, type AppWindowHost } from '../src/appWindow.js';

// scenario: desktop-app/Unsaved input is asked about
test('the App window is told what is unsaved at the time it asks', () => {
  const sent: string[] = [];
  const host: AppWindowHost = { ipc: { postMessage: (m) => sent.push(m) } };
  let reason: string | null = null;
  const stop = answerClose(() => reason, host);
  host.merlitUnsaved?.();
  reason = 'the ruling box of issue "first" has unsaved text';
  host.merlitUnsaved?.();
  assert.deepEqual(sent.map((m) => JSON.parse(m) as unknown), [{ unsaved: null }, { unsaved: reason }]);
  stop();
  assert.equal(host.merlitUnsaved, undefined);
});

test('a browser gets nothing', () => {
  const host: AppWindowHost = {};
  answerClose(() => 'typed', host)();
  assert.deepEqual(host, {});
});
