// Tests of the rules of the Confirm request panel (src/confirm.js) and of what the panel may not
// do (src/shared/ConfirmDialog.svelte).
//
// Run with `npm test` (node --test).

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'vitest';

import {
  ARM_MS,
  HIDDEN,
  MARGIN_MS,
  acceptGuard,
  acceptLabel,
  countdown,
  doneText,
  draftStats,
  hidden,
  outcome,
  size,
  statusClass,
  title,
  visible,
  type ConfirmRequest,
} from '../src/confirm/index.js';

/** A request with the fields a test leaves out filled in. */
const req = (fields: Partial<ConfirmRequest>): ConfirmRequest => ({ id: 'c-1', action: 'x', state: 'pending', expiresAt: 0, ...fields });

/** A clock the test moves. */
function clock(at = 1000) {
  const c = { at, now: () => c.at };
  return c;
}

const press = { isTrusted: true, button: 0 };
const click = { isTrusted: true, button: 0, detail: 1 };

// scenario: agent-link/Accept takes a deliberate click
test('a click counts only once the panel has been there a while', () => {
  const c = clock();
  const g = acceptGuard({ now: c.now });
  assert.equal(g.armed(), false);
  assert.equal(g.wait(), ARM_MS);
  g.press(press);
  assert.equal(g.click(click), false, 'too soon');
  c.at += ARM_MS - 1;
  g.press(press);
  assert.equal(g.click(click), false, 'still too soon');
  c.at += 1;
  assert.equal(g.armed(), true);
  g.press(press);
  assert.equal(g.click(click), true);
});

// scenario: agent-link/Accept takes a deliberate click
test('a click already in progress when the panel appeared does not count', () => {
  const c = clock();
  const g = acceptGuard({ now: c.now });
  g.press(press); // the press began while the buttons took no click
  c.at += ARM_MS + 500;
  assert.equal(g.click(click), false);
  // nor a click with no press on the button
  assert.equal(g.click(click), false);
  g.press(press);
  assert.equal(g.click(click), true);
});

// scenario: agent-link/Accept takes a deliberate click
test('Enter, Space, a script or another button do not accept', () => {
  const c = clock();
  const g = acceptGuard({ now: c.now });
  c.at += ARM_MS;
  // a keyboard activation is a click with detail 0
  g.press(press);
  assert.equal(g.click({ isTrusted: true, button: 0, detail: 0 }), false);
  // a script's click() or dispatched event is not trusted
  g.press({ isTrusted: false, button: 0 });
  assert.equal(g.click(click), false);
  g.press(press);
  assert.equal(g.click({ isTrusted: false, button: 0, detail: 1 }), false);
  // the right button
  g.press({ isTrusted: true, button: 2 });
  assert.equal(g.click(click), false);
  // a press that was cancelled
  g.press(press);
  g.cancel();
  assert.equal(g.click(click), false);
  g.press(press);
  assert.equal(g.click(click), true);
});

// scenario: agent-link/Only the user's accept runs it, once
test('one accept per request, unless it never reached the server', () => {
  const c = clock();
  const g = acceptGuard({ now: c.now });
  c.at += ARM_MS;
  g.press(press);
  assert.equal(g.click(click), true);
  assert.equal(g.open(), false);
  g.press(press);
  assert.equal(g.click(click), false, 'a double click accepts once');
  g.failed();
  assert.equal(g.open(), true);
  g.press(press);
  assert.equal(g.click(click), false, 'the wait starts again');
  c.at += ARM_MS;
  g.press(press);
  assert.equal(g.click(click), true);
});

// scenario: agent-link/Accept takes a deliberate click
test('coming back to the window starts the wait again', () => {
  const c = clock();
  const g = acceptGuard({ now: c.now });
  c.at += 10 * ARM_MS;
  g.press(press);
  g.rearm();
  assert.equal(g.click(click), false);
  g.press(press);
  assert.equal(g.click(click), false);
  c.at += ARM_MS;
  g.press(press);
  assert.equal(g.click(click), true);
});

test('no accept is taken shortly before the request expires', () => {
  const c = clock();
  const g = acceptGuard({ now: c.now, expiresAt: 1000 + ARM_MS + MARGIN_MS + 100 });
  c.at += ARM_MS + 99;
  assert.equal(g.late(), false);
  g.press(press);
  c.at += 1;
  assert.equal(g.late(), true);
  assert.equal(g.click(click), false);
});

test('the panel names what it does and how it ended', () => {
  assert.equal(title(req({ action: 'ingest' })), 'Start an Ingest run');
  assert.equal(title(req({ action: 'author_rename', preview: { author: 'A', name: 'B', merge: null, cards: [] } })), 'Rename an author');
  assert.equal(title(req({ action: 'author_rename', preview: { author: 'A', name: 'B', merge: { from: 'A', into: 'B', can_merge: true, conflicts: [], fields: [], cards: [] }, cards: [] } })), 'Merge two authors');
  assert.equal(acceptLabel(req({ action: 'ruling' })), 'Save this Ruling');
  assert.equal(acceptLabel(req({ action: 'ingest' })), 'Start the Ingest run');
  assert.equal(title(req({ action: 'collection_remove' })), 'Delete a collection');
  assert.equal(acceptLabel(req({ action: 'collection_remove' })), 'Delete the collection');
  assert.equal(doneText(req({ action: 'collection_remove', result: { id: 'c1' } })), 'The collection is deleted; the papers stay in the Library. Nothing is committed.');
  assert.equal(outcome(req({ state: 'pending' })), null);
  assert.equal(outcome(req({ state: 'running' })), null);
  assert.deepEqual(outcome(req({ state: 'stale', reason: 'its files changed' })), { ok: false, text: 'Not run: it changed: its files changed' });
  assert.deepEqual(outcome(req({ state: 'rejected', reason: '' })), { ok: false, text: 'Rejected.' });
  assert.equal(doneText(req({ action: 'tag_rename', result: { tags: [], changed: [{ key: 'A_1', folder: 'f' }, { key: 'B_2', folder: 'g' }] } })), 'Done: 2 cards rewritten. Nothing is committed.');
  assert.equal(countdown(61500, 1000), '1:01');
  assert.equal(countdown(0, 1000), '0:00');
  assert.equal(size(10), '1 KiB');
  assert.equal(size(3 * 1024 * 1024), '3.0 MiB');
});

test('the panel shows what the agent wrote as text and accepts only through the guard', () => {
  const source = readFileSync(new URL('../src/shared/ConfirmDialog.svelte', import.meta.url), 'utf8');
  // no markup from the agent's text, the preview or a result
  assert.doesNotMatch(source, /\{@html/);
  assert.doesNotMatch(source, /innerHTML|outerHTML|insertAdjacentHTML/);
  // no keyboard handler and no form: Enter and Escape do nothing
  assert.doesNotMatch(source, /onkey(down|up|press)/i);
  assert.doesNotMatch(source, /<form|onsubmit/);
  // the accept is posted from the guarded click handler only
  const code = source
    .split('\n')
    .filter((line) => !line.trim().startsWith('//'))
    .join('\n');
  const accepts = code.match(/\baccept\(/g) ?? [];
  assert.equal(accepts.length, 1, 'one call of accept');
  assert.match(source, /if \(!canAccept \|\| !guard\.click\(e\)\) return;\s*answer\(\(\) => accept\(/);
  // and the panel takes no focus away from what the user types
  assert.doesNotMatch(source, /\.focus\(|autofocus/);
});

// scenario: agent-link/Hidden characters cannot mislead
test('hidden and control characters are shown as their codes, and nothing else changes', () => {
  assert.equal(visible('pay ‮exe.txt‬ now'), 'pay ⟦U+202E⟧exe.txt⟦U+202C⟧ now');
  assert.equal(visible('a​b⁦c⁩'), 'a⟦U+200B⟧b⟦U+2066⟧c⟦U+2069⟧');
  assert.equal(visible('tag \u{E0041}'), 'tag ⟦U+E0041⟧');
  assert.equal(visible('bell\u0007 del\u007F c1\u0085'), 'bell⟦U+0007⟧ del⟦U+007F⟧ c1⟦U+0085⟧');
  assert.equal(visible('﻿x­'), '⟦U+FEFF⟧x⟦U+00AD⟧');
  // line breaks and tabs: their own in a text, codes in a one-line value
  assert.equal(visible('one\n\ttwo', { multiline: true }), 'one\n\ttwo');
  assert.equal(visible('one\n\ttwo'), 'one⟦U+000A⟧⟦U+0009⟧two');
  assert.equal(visible('a\rb', { multiline: true }), 'a⟦U+000D⟧b');
  // ordinary text of any script stays as it is
  for (const text of ['Café Müller', 'α-β → γ', 'שלום', 'مرحبا', '中文', '😀 👍', 'a b', '–—']) {
    assert.equal(visible(text), text);
  }
  assert.equal(visible(null), '');
  assert.equal(hidden(0xfffe), true);
  assert.equal(hidden(0x1fffe), true);
  // every Mongolian free variation selector, and the whole of U+E0000..U+E0FFF
  for (let code = 0x180b; code <= 0x180f; code++) assert.equal(hidden(code), true, code.toString(16));
  for (let code = 0xe0000; code <= 0xe0fff; code++) assert.equal(hidden(code), true, code.toString(16));
  assert.equal(hidden(0x1810), false);
  assert.equal(hidden(0xe1000), false);
  assert.equal(hidden(0x41), false);
});

test("the hidden characters are the server's", () => {
  // src/confirm.rs `hidden`: the code points and ranges of its `matches!`, plus the noncharacters
  const rust = readFileSync(new URL('../../src/confirm.rs', import.meta.url), 'utf8');
  const body = rust.slice(rust.indexOf('pub fn hidden(c: char) -> bool {'));
  const list = body.slice(body.indexOf('c as u32,') + 'c as u32,'.length, body.indexOf(') || (c as u32 & 0xFFFE) == 0xFFFE'));
  const ranges = list
    .split('|')
    .map((part) => part.trim())
    .filter(Boolean)
    .map((part) => {
      const [from, to = from] = part.split('..=').map((n) => parseInt(n, 16));
      return [from, to] as const;
    });
  const key = (rs: readonly (readonly [number, number])[]): string[] => rs.map(([a, b]) => `${String(a)}-${String(b)}`).sort();
  assert.ok(ranges.length > 20);
  assert.deepEqual(key(ranges), key(HIDDEN));
});

test('a status read from a file is a class only when it is one the panel knows', () => {
  for (const s of ['open', 'decided', 'done', 'queued', 'running', 'failed']) assert.equal(statusClass(s), s);
  for (const s of ['btn-primary', 'fixed inset-0', 'evil" onclick="x', '', undefined, 'Done']) assert.equal(statusClass(s), '');
});

test('a draft is counted by lines, characters and blank lines', () => {
  assert.deepEqual(draftStats('one\n\n\nlast'), { lines: 4, chars: 10, blank: 2 });
  assert.deepEqual(draftStats('😀'), { lines: 1, chars: 1, blank: 0 });
  assert.deepEqual(draftStats(''), { lines: 1, chars: 0, blank: 1 });
});

test('every value from the agent or a file goes through visible() in the panel', () => {
  const source = readFileSync(new URL('../src/shared/ConfirmDialog.svelte', import.meta.url), 'utf8');
  const template = source.slice(source.indexOf('</script>'), source.indexOf('<style>'));
  // values the server computes: counts, sizes, money, booleans
  const numbers = /^(p\.tasks\.length|p\.tasks\.filter\(\(t\) => !t\.selected\)\.length|p\.cards\.length|p\.collections\.length|p\.ahead|p\.budget|p\.budgetTotal|p\.ocr_cap|p\.ocr_pages|p\.ocr_pages_total|t\.ocr_pages|stats\.\w+)/;
  const unsafe = [];
  for (const m of template.matchAll(/\{([^{}]*)\}/g)) {
    const expr = m[1].trim();
    if (/^[#/:@]/.test(expr) || !/\b(p|issue|t|f|pdf|m|c|shown|result|problem)\b/.test(expr)) continue;
    if (/^(v|lines|size|kind|holds|title|acceptLabel|countdown|statusClass)\(/.test(expr) || numbers.test(expr)) continue;
    if (/^(mergeFields\[m\.field\] \?\? v\(m\.field\))$/.test(expr)) continue;
    if (/^shown\.id$/.test(expr) || /^t\.name$/.test(expr) || /^(t\.runs|t\.selected|result\.ok|ruling|phase|text|box)\b/.test(expr)) continue;
    if (expr.includes('?') && !/\b(issue|f|pdf|m|c)\.\w+/.test(expr) && !/\bp\.(branch|from|head|subject|tag|name|author)\b/.test(expr)) continue;
    unsafe.push(expr);
  }
  assert.deepEqual(unsafe, []);
  // a Collection's name and the one it is in: names from a file
  assert.match(template, /\{v\(c\.name\)\}/);
  assert.match(template, /\{v\(c\.parent\)\}/);
  // a status from a file is a class only through the fixed list
  assert.doesNotMatch(template, /class="badge \{(?!statusClass\()/);
  // the draft box grows to show all of it, with its counts
  assert.match(source, /box\.style\.height = `\$\{box\.scrollHeight/);
  assert.match(template, /data-draft-stats/);
});
