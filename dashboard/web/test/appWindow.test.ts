import { test } from 'vitest';
import assert from 'node:assert/strict';
import { answerClose, receiveCommands, sendState, type AppWindowHost } from '../src/appWindow.js';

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

// scenario: desktop-app/Menu command acts on the Dashboard
test('the App window sends the page its menu commands and gets the menu state', () => {
  const sent: string[] = [];
  const host: AppWindowHost = { ipc: { postMessage: (m) => sent.push(m) } };
  const ran: string[] = [];
  const stop = receiveCommands((id) => ran.push(id), host);
  host.merlitCommand?.('view.tags');
  assert.deepEqual(ran, ['view.tags']);
  sendState({ theme: 'dark', paused: true }, host);
  assert.deepEqual(sent.map((m) => JSON.parse(m) as unknown), [{ state: { theme: 'dark', paused: true } }]);
  stop();
  assert.equal(host.merlitCommand, undefined);
});

test('a browser neither receives commands nor sends state', () => {
  const host: AppWindowHost = {};
  receiveCommands(() => {}, host)();
  sendState({ theme: 'dark', paused: false }, host);
  assert.deepEqual(host, {});
});
