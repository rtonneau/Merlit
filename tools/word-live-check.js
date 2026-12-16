// The steps that the pane runs by itself in Word, for tools/word-live-check.ps1 (which bundles this file and judges
// what it reports). They use the pane as a user does, by its boxes and buttons, and Office.js for what the user does
// in the document: put the cursor somewhere, add a footnote.
import { openDocument } from '../dashboard/web/src/word/wordAdapter.ts';
import { isCitation, readCitation } from '../dashboard/web/src/word/document.ts';

const post = (name, value) => fetch('/api/check/report', { method: 'POST', body: JSON.stringify({ name, value }) });

async function step(name, run) {
  try {
    await post(name, { ok: true, value: (await run()) ?? null });
  } catch (e) {
    await post(name, { ok: false, value: String(e?.message ?? e), debug: e?.debugInfo ?? null });
  }
}

async function until(what, find) {
  for (let i = 0; i < 100; i++) {
    const found = find();
    if (found) return found;
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error(`waited 10 s for ${what}`);
}

const $ = (selector) => document.querySelector(selector);
function type(input, text) {
  input.value = text;
  input.dispatchEvent(new Event('input', { bubbles: true }));
}

/** Find a work in the pane by `query` and add it to the citation. */
async function choose(query, key, details = {}) {
  type($('input[type=search]'), query);
  (await until(key, () => $(`[data-key="${key}"]:enabled`))).click();
  const form = await until(`the form of ${key}`, () => $(`[data-chosen="${key}"]`));
  for (const [name, text] of Object.entries(details)) type(form.querySelector(`[data-field=${name}]`), text);
  return form.querySelector('[data-missing]')?.textContent ?? null;
}

/** Press Insert and give what the pane says. */
async function insert() {
  const button = await until('Insert', () => $('[data-insert]:enabled'));
  button.click();
  await until('the start of the insert', () => button.textContent.includes('Inserting'));
  await until('the end of the insert', () => !button.textContent.includes('Inserting'));
  return ($('[data-failed]') ?? [...document.querySelectorAll('[role=status]')].at(-1)).textContent;
}

const paragraph = async (context, text) => {
  const all = context.document.body.paragraphs;
  all.load('items/text');
  await context.sync();
  return all.items.find((p) => p.text.startsWith(text));
};

/** Every Merlit citation as the adapter reads it, in its order. */
async function citations() {
  const doc = await openDocument();
  const all = await doc.citations();
  return all.map((d) => {
    const read = readCitation(d);
    return read.state === 'read' ? { text: read.citation.text, works: read.citation.items.map((i) => ({ key: i.key, page: i.page, title: i.work.fields.title })) } : read.state;
  });
}

async function first() {
  await step('pane', async () => ({
    count: (await until('the count', () => $('[data-count]'))).dataset.count,
    notice: $('[data-notice]')?.textContent,
    library: $('footer').textContent.includes('Library:'),
  }));
  await step('an insert that fails', async () => {
    await Word.run(async (c) => {
      (await paragraph(c, 'Last')).getRange('End').select();
      await c.sync();
    });
    const doc = await openDocument();
    const failed = await doc.insert('{}', [{ text: 'x' }, null]).then(() => false, () => true);
    return Word.run(async (c) => {
      const p = await paragraph(c, 'Last');
      const { fields } = p.getRange();
      fields.load('items');
      await c.sync();
      return failed ? `${p.text} ${fields.items.length}` : 'it did not fail';
    });
  });
  await step('two works in the text', async () => {
    await Word.run(async (c) => {
      (await paragraph(c, 'Last')).getRange('End').select();
      await c.sync();
    });
    const missing = [await choose('testauthor synthetic', 'Testauthor_2099', { prefix: 'see', page: '3' }), await choose('gap', 'Gap_2001')];
    return { missing, said: await insert() };
  });
  await step('one work in a footnote', async () => {
    await Word.run(async (c) => {
      const note = (await paragraph(c, 'First')).getRange('End').insertFootnote(' Note ');
      await c.sync();
      note.body.getRange('End').select();
      await c.sync();
    });
    await choose('handbook', 'Roe_2005');
    return insert();
  });
  await step('inside a citation of another tool', async () => {
    await Word.run(async (c) => {
      const fields = c.document.body.fields;
      fields.load('items/code');
      await c.sync();
      const digit = fields.items.find((f) => f.code.includes('EN.CITE')).result.search('1');
      digit.load('items');
      await c.sync();
      digit.items[0].select();
      await c.sync();
    });
    await choose('handbook', 'Roe_2005');
    const said = await insert();
    $('[data-chosen] button').click();
    return said;
  });
  await step('at the edge of a citation of another tool', async () => {
    await Word.run(async (c) => {
      const fields = c.document.body.fields;
      fields.load('items/code');
      await c.sync();
      fields.items.find((f) => f.code.includes('EN.CITE')).result.getRange('End').select();
      await c.sync();
    });
    await choose('gap', 'Gap_2001');
    return insert();
  });
  await step('in a header', async () => {
    await Word.run(async (c) => {
      c.document.sections.getFirst().getHeader('Primary').getRange('End').select();
      await c.sync();
    });
    await choose('handbook', 'Roe_2005');
    const said = await insert();
    $('[data-chosen] button').click();
    return said;
  });
  await step('formatted runs', async () => {
    await Word.run(async (c) => {
      (await paragraph(c, 'Formatted')).getRange('End').select();
      await c.sync();
    });
    const doc = await openDocument();
    const work = { kind: 'misc', fields: { title: 'Formatted' } };
    const runs = [{ text: 'up', superscript: true }, { text: ' plain ' }, { text: 'slanted', italic: true }];
    await doc.insert(JSON.stringify({ version: 1, text: 'up plain slanted', items: [{ key: 'Formatted', work }] }), runs);
  });
  await step('two citations in a row', async () => {
    await Word.run(async (c) => {
      (await paragraph(c, 'Row')).getRange('End').select();
      await c.sync();
    });
    await choose('handbook', 'Roe_2005');
    const said = [await insert()];
    await choose('gap', 'Gap_2001');
    return [...said, await insert()];
  });
  // last, so that the script can type where the pane leaves the cursor
  await step('one work between two words', async () => {
    await Word.run(async (c) => {
      const p = await paragraph(c, 'Before');
      const found = p.search('Before');
      found.load('items');
      await c.sync();
      found.items[0].getRange('End').select();
      await c.sync();
    });
    await choose('handbook', 'Roe_2005');
    return insert();
  });
}

const open = await citations();
if (!open.some((c) => c.text)) await first();
await step('citations', citations);
await step('visible', () =>
  Word.run(async (c) => {
    const { body } = c.document;
    body.fields.load('items/code');
    body.footnotes.load('items');
    await c.sync();
    for (const n of body.footnotes.items) n.body.fields.load('items/code');
    await c.sync();
    const fields = [...body.fields.items, ...body.footnotes.items.flatMap((n) => n.body.fields.items)].filter((f) => isCitation(f.code) || f.code.includes('EN.CITE '));
    for (const f of fields) f.result.load('text');
    await c.sync();
    return fields.map((f) => f.result.text);
  }),
);
await post('done', null);
