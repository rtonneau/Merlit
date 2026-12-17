import { test } from 'vitest';
import assert from 'node:assert/strict';
import {
  answerClose,
  forwardShortcuts,
  receiveCommands,
  receiveOpen,
  sendState,
  type AppWindowHost,
  type KeyEventLike,
  type Shortcut,
} from '../src/appWindow.js';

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

// scenario: word-citations/Pane opens the paper in Merlit
test('the App window says which work to show, and anything else is ignored', () => {
  const host: AppWindowHost = { ipc: { postMessage() {} } };
  const opened: unknown[] = [];
  const stop = receiveOpen((target) => opened.push(target), host);
  host.merlitOpen?.({ paper: '2020_Doe' });
  host.merlitOpen?.({ reference: 'Roe_2005' });
  for (const bad of [null, undefined, 'paper:2020_Doe', {}, { paper: '' }, { paper: 3 }, { reference: ['x'] }, { url: 'https://x.example' }]) host.merlitOpen?.(bad);
  assert.deepEqual(opened, [{ paper: '2020_Doe' }, { reference: 'Roe_2005' }]);
  stop();
  assert.equal(host.merlitOpen, undefined);
  const browser: AppWindowHost = {};
  receiveOpen(() => {}, browser)();
  assert.deepEqual(browser, {});
});

test('a browser neither receives commands nor sends state', () => {
  const host: AppWindowHost = {};
  receiveCommands(() => {}, host)();
  sendState({ theme: 'dark', paused: false }, host);
  assert.deepEqual(host, {});
});

// The table the window gives the page (crates/app/src/menu.rs, SHORTCUTS).
const LIST: Shortcut[] = [
  { id: 'file.add_papers', ctrl: true, key: 'o' },
  { id: 'file.settings', ctrl: true, key: ',' },
  { id: 'edit.find', ctrl: true, key: 'f' },
  ...['library', 'issues', 'tasks', 'tags', 'references', 'authors', 'semantic', 'maintenance'].map((v, i) => ({
    id: 'view.' + v,
    ctrl: true,
    key: String(i + 1),
  })),
  { id: 'view.reload', ctrl: false, key: 'F5' },
  { id: 'view.zoom_in', ctrl: true, key: '+' },
  { id: 'view.zoom_out', ctrl: true, key: '-' },
  { id: 'view.zoom_reset', ctrl: true, key: '0' },
  { id: 'view.fullscreen', ctrl: false, key: 'F11' },
];

/** An App window host, a document that records the listener, and the commands sent to the window. */
function setup(forward = true) {
  const sent: string[] = [];
  const host: AppWindowHost = { ipc: { postMessage: (m) => sent.push(m) }, merlitShortcuts: { forward, list: LIST } };
  let listener: ((e: KeyEventLike) => void) | undefined;
  const target = {
    addEventListener: (_: 'keydown', fn: (e: KeyEventLike) => void) => (listener = fn),
    removeEventListener: () => (listener = undefined),
  };
  const stop = forwardShortcuts(host, target);
  /** Press: the commands it sent, and whether the page was kept from its own action. */
  function press(key: string, init: Partial<KeyEventLike> = {}) {
    let prevented = false;
    const before = sent.length;
    listener?.({
      key,
      code: '',
      ctrlKey: false,
      altKey: false,
      metaKey: false,
      shiftKey: false,
      repeat: false,
      preventDefault: () => (prevented = true),
      ...init,
    });
    return { commands: sent.slice(before).map((m) => (JSON.parse(m) as { command: string }).command), prevented };
  }
  return { press, stop, listening: () => listener !== undefined };
}

// scenario: desktop-app/Shortcut runs once
test('a shortcut sends its command once, and keeps the page from its own action', () => {
  const { press } = setup();
  assert.deepEqual(press('o', { ctrlKey: true }), { commands: ['file.add_papers'], prevented: true });
  assert.deepEqual(press('O', { ctrlKey: true, shiftKey: true }).commands, ['file.add_papers']);
  assert.deepEqual(press(',', { ctrlKey: true }).commands, ['file.settings']);
  assert.deepEqual(press('f', { ctrlKey: true }).commands, ['edit.find']);
  assert.deepEqual(press('F5').commands, ['view.reload']);
  assert.deepEqual(press('F11').commands, ['view.fullscreen']);
  assert.deepEqual(press('0', { ctrlKey: true }).commands, ['view.zoom_reset']);
  assert.deepEqual(press('-', { ctrlKey: true }).commands, ['view.zoom_out']);
});

test('the digit keys, the plus and the numeric pad work on a US, a French and a Belgian keyboard', () => {
  const { press } = setup();
  // US: Ctrl+1 types 1; Ctrl+= and Ctrl+Shift+= zoom in
  assert.deepEqual(press('1', { ctrlKey: true, code: 'Digit1' }).commands, ['view.library']);
  assert.deepEqual(press('=', { ctrlKey: true, code: 'Equal' }).commands, ['view.zoom_in']);
  assert.deepEqual(press('+', { ctrlKey: true, shiftKey: true, code: 'Equal' }).commands, ['view.zoom_in']);
  // French and Belgian: the digit row types & é " ' ( ... and the digit with Shift
  const row = ['&', 'é', '"', "'", '(', '§', 'è'];
  row.forEach((typed, i) => {
    const code = 'Digit' + String(i + 1);
    const view = LIST[3 + i].id;
    assert.deepEqual(press(typed, { ctrlKey: true, code }).commands, [view], typed);
    assert.deepEqual(press(String(i + 1), { ctrlKey: true, shiftKey: true, code }).commands, [view], 'shifted ' + String(i + 1));
  });
  assert.deepEqual(press('à', { ctrlKey: true, code: 'Digit0' }).commands, ['view.zoom_reset']);
  // the key of the 6 on a French keyboard types the minus: it zooms out
  assert.deepEqual(press('-', { ctrlKey: true, code: 'Digit6' }).commands, ['view.zoom_out']);
  // the numeric pad: + - 0, a digit, and the decimal key that types a comma
  assert.deepEqual(press('+', { ctrlKey: true, code: 'NumpadAdd' }).commands, ['view.zoom_in']);
  assert.deepEqual(press('-', { ctrlKey: true, code: 'NumpadSubtract' }).commands, ['view.zoom_out']);
  assert.deepEqual(press('0', { ctrlKey: true, code: 'Numpad0' }).commands, ['view.zoom_reset']);
  assert.deepEqual(press(',', { ctrlKey: true, code: 'NumpadDecimal' }).commands, ['file.settings']);
});

test('a held key, an unknown key and AltGr send nothing', () => {
  const { press } = setup();
  assert.deepEqual(press('o', { ctrlKey: true, repeat: true }), { commands: [], prevented: true });
  assert.deepEqual(press('F5', { repeat: true }).commands, []);
  for (const [key, init] of [
    ['o', {}],
    ['p', { ctrlKey: true }],
    ['F6', {}],
    ['F5', { ctrlKey: true }],
    ['F5', { shiftKey: true }],
    ['o', { ctrlKey: true, metaKey: true }],
    // AltGr is Ctrl+Alt: Alt+Gr+2 types ~ on a Belgian keyboard, Alt+Gr+0 types @
    ['~', { ctrlKey: true, altKey: true, code: 'Digit2' }],
    ['@', { ctrlKey: true, altKey: true, code: 'Digit0' }],
    ['o', { ctrlKey: true, isComposing: true }],
    ['Control', { ctrlKey: true }],
    ['Dead', { ctrlKey: true, code: 'BracketLeft' }],
    // Num Lock off: the 0 of the pad is Insert, and Ctrl+Insert copies
    ['Insert', { ctrlKey: true, code: 'Numpad0' }],
  ] as [string, Partial<KeyEventLike>][]) {
    assert.deepEqual(press(key, init), { commands: [], prevented: false }, key);
  }
});

test('copy, cut, paste, select all and undo stay with the page', () => {
  const { press } = setup();
  for (const key of ['c', 'x', 'v', 'a', 'z', 'y']) {
    assert.deepEqual(press(key, { ctrlKey: true }), { commands: [], prevented: false }, key);
  }
});

test('macOS (the menu takes every key) and a browser send no shortcut', () => {
  const mac = setup(false);
  assert.equal(mac.listening(), false);
  assert.deepEqual(mac.press('o', { ctrlKey: true }).commands, []);
  const browser: AppWindowHost = { merlitShortcuts: { forward: true, list: LIST } };
  assert.doesNotThrow(() => { forwardShortcuts(browser, { addEventListener() { throw new Error('listened'); }, removeEventListener() {} })(); });
});

test('the listener ends with the page', () => {
  const win = setup();
  assert.equal(win.listening(), true);
  win.stop();
  assert.equal(win.listening(), false);
});
