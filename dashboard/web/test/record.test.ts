import { test } from 'vitest';
import assert from 'node:assert/strict';
import { BATCH_MAX, HELD_MAX, REPEATS_MAX, UNLABELLED, createRecorder, pressText, type ButtonLike, type PageEntry } from '../src/log/record.js';

/** A button as the rule sees it; a form around it holds a typed value that must never be read. */
function button(attrs: Record<string, string>, text: string | null = null): ButtonLike {
  return {
    getAttribute: (name) => attrs[name] ?? null,
    textContent: text,
    get value(): string {
      throw new Error('the value of an input must not be read');
    },
  } as ButtonLike;
}

// scenario: dashboard/Details show a button that sends nothing
test('a button is named by its aria-label, else its text, else its title', () => {
  assert.equal(pressText(button({ 'aria-label': 'New collection', title: 'x' }, '+')), 'Clicked: New collection');
  assert.equal(pressText(button({ title: 'tip' }, '  Add\n   papers ')), 'Clicked: Add papers');
  assert.equal(pressText(button({ title: 'Settings' })), 'Clicked: Settings');
  assert.equal(pressText(button({ 'aria-label': '  ', title: 'Settings' }, ' ')), 'Clicked: Settings');
});

// scenario: dashboard/Details show a button that sends nothing
test('a button whose text holds a count stays readable, and a long text is cut', () => {
  assert.equal(pressText(button({}, '\n   Log\n   2\n ')), 'Clicked: Log 2');
  assert.equal(pressText(button({}, 'Issues (3)')), 'Clicked: Issues (3)');
  const long = pressText(button({}, 'word '.repeat(100)));
  assert.ok(long.length <= 'Clicked: '.length + 120 && long.endsWith('…'));
});

// scenario: dashboard/Log keeps secrets and input out
test('a button with no label is named as such, and no value is read beside it', () => {
  assert.equal(pressText(button({ value: 'sk-secret', type: 'submit' })), 'Clicked: ' + UNLABELLED);
  assert.equal(pressText(button({ 'aria-label': 'Save', value: 'sk-secret' })), 'Clicked: Save');
});

/** A recorder over a fake server: `answers` says what each send gets; `later` is run by hand. */
function setup(answers: (boolean | 'throw')[] = []) {
  const sent: PageEntry[][] = [];
  const timers: (() => void)[] = [];
  const rec = createRecorder({
    send: (entries) => {
      sent.push(entries);
      const answer = answers.shift() ?? true;
      return answer === 'throw' ? Promise.reject(new Error('down')) : Promise.resolve(answer);
    },
    later: (fn) => timers.push(fn),
  });
  /** The second goes by: the planned sends run. */
  const fire = async () => {
    for (const fn of timers.splice(0)) fn();
    await new Promise((resolve) => setTimeout(resolve, 0));
  };
  return { rec, sent, timers, fire };
}

// scenario: dashboard/Error is logged
test('entries are sent in one batch, in the order they came', async () => {
  const { rec, sent, timers } = setup();
  rec.detail('Clicked: New collection');
  rec.detail('Name box opened');
  rec.error('Script error', 'x is not defined');
  assert.equal(timers.length, 1, 'one send is planned, not one a press');
  await rec.flush();
  assert.deepEqual(sent, [[
    { kind: 'detail', label: 'Clicked: New collection' },
    { kind: 'detail', label: 'Name box opened' },
    { kind: 'error', label: 'Script error', message: 'x is not defined' },
  ]]);
  await rec.flush();
  assert.equal(sent.length, 1, 'nothing held, nothing sent');
});

// scenario: dashboard/Error is logged
test('what cannot be sent is held, in order, and sent when the server answers again', async () => {
  const { rec, sent, timers, fire } = setup([false]);
  rec.detail('a');
  await fire();
  rec.detail('b');
  assert.equal(timers.length, 0, 'no new send is planned while the server is out of reach');
  rec.retry();
  assert.equal(timers.length, 1);
  await fire();
  assert.deepEqual(sent.map((b) => b.map((e) => e.label)), [['a'], ['a', 'b']]);
});

// scenario: dashboard/Error is logged
test('a send that throws holds the entries too', async () => {
  const { rec, sent } = setup(['throw']);
  rec.detail('a');
  await rec.flush();
  await rec.flush();
  assert.deepEqual(sent.map((b) => b.length), [1, 1]);
});

// scenario: dashboard/Error is logged
test('a steady outage ends as one counted error, not a queue of copies', async () => {
  const { rec, sent } = setup([false]);
  for (let i = 0; i < 500; i++) rec.error('Server unreachable', 'Failed to fetch');
  await rec.flush();
  rec.retry();
  await rec.flush();
  const second = sent[1];
  assert.equal(second.length, REPEATS_MAX);
  assert.ok(second.every((e) => e.label === 'Server unreachable'));
  // an error that differs is another entry
  rec.error('Server unreachable', 'Failed to fetch');
  rec.error('Script error', 'x');
  await rec.flush();
  assert.deepEqual((sent[2]).map((e) => e.label), ['Server unreachable', 'Script error']);
});

// scenario: dashboard/Error is logged
test('the held entries are bounded: the oldest go first', async () => {
  const { rec, sent } = setup([false]);
  for (let i = 0; i < HELD_MAX + 30; i++) rec.detail('d' + String(i));
  await rec.flush(); // BATCH_MAX of them fail and come back
  rec.retry();
  await rec.flush();
  const labels = (sent[1]).map((e) => e.label);
  assert.equal(labels.length, BATCH_MAX);
  assert.equal(labels[0], 'd30', 'the 30 oldest were dropped');
});

// scenario: dashboard/Error is logged
test('more than a request takes is sent in the next one', async () => {
  const { rec, sent, timers, fire } = setup();
  for (let i = 0; i < BATCH_MAX + 5; i++) rec.detail('d' + String(i));
  await fire();
  assert.equal(sent[0]?.length, BATCH_MAX);
  assert.equal(timers.length, 1, 'the rest is planned for the next second');
  await fire();
  assert.equal(sent[1]?.length, 5);
});

// scenario: dashboard/Error is logged
test('a failed send adds no entry', async () => {
  const { rec, sent } = setup([false, 'throw', false]);
  rec.detail('a');
  await rec.flush();
  await rec.flush();
  await rec.flush();
  assert.ok(sent.every((b) => b.length === 1 && b[0]?.label === 'a'), 'only the entry itself, never one about the failure');
});
