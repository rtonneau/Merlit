// The steps that the pane runs by itself in Word, for tools/word-live-check.ps1 (which bundles this file and judges
// what it reports). They use the pane as a user does, by its boxes and buttons, and Office.js for what the user does
// in the document: put the cursor somewhere, add a footnote.
import { openDocument } from '../dashboard/web/src/word/wordAdapter.ts';
import { BIBLIOGRAPHY, CITATION, isCitation, readCitation } from '../dashboard/web/src/word/document.ts';
import { format } from '../dashboard/web/src/word/service.ts';
import { updateDocument } from '../dashboard/web/src/word/update.ts';

const post = (name, value) => fetch('/api/check/report', { method: 'POST', body: JSON.stringify({ name, value }) });

async function step(name, run) {
  try {
    await post(name, { ok: true, value: (await run()) ?? null });
  } catch (e) {
    await post(name, { ok: false, value: String(e?.message ?? e), debug: e?.debugInfo ?? null });
  }
}

async function until(what, find) {
  for (let i = 0; i < 600; i++) {
    const found = find();
    if (found) return found;
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error(`waited 60 s for ${what}`);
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

/** Press a button of the pane and give what the pane says. */
async function press(selector) {
  const button = await until(selector, () => $(`${selector}:enabled`));
  const name = button.textContent;
  button.click();
  await until('the start', () => button.textContent !== name);
  await until('the end', () => button.textContent === name);
  return [...document.querySelectorAll('[data-done], [data-failed], [data-note]')].map((e) => e.textContent.trim()).filter(Boolean).join(' ');
}
const insert = () => press('[data-insert]');

const paragraph = async (context, text) => {
  const all = context.document.body.paragraphs;
  all.load('items/text');
  await context.sync();
  return all.items.find((p) => p.text.startsWith(text));
};

/** Every Merlit citation as the adapter reads it, in its order. */
async function citations() {
  const doc = await openDocument();
  const all = (await doc.read()).citations;
  return all.map(({ data }) => {
    const read = readCitation(data);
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

// ---- The document of the update ----

const run = (what) => Word.run(what);
const cursorAfter = (text) =>
  run(async (c) => {
    (await paragraph(c, text)).getRange('End').select();
    await c.sync();
  });
const numeric = (_style, citations) => format('ieee', citations);
const track = (mode) =>
  run(async (c) => {
    c.document.changeTrackingMode = mode;
    await c.sync();
  });
/** The mode of track changes, and the changes marked in the text. */
const marked = () =>
  run(async (c) => {
    const all = c.document.body.getTrackedChanges();
    all.load('items/type,items/text');
    c.document.load('changeTrackingMode');
    await c.sync();
    return [c.document.changeTrackingMode, ...all.items.map((t) => `${t.type}:${t.text}`)];
  });
/** Move a paragraph in front of another one, as the user does with cut and paste. */
const move = (what, before) =>
  run(async (c) => {
    const from = await paragraph(c, what);
    const taken = from.getRange('Content').getOoxml();
    await c.sync();
    from.delete();
    await c.sync();
    (await paragraph(c, before)).insertParagraph('', 'Before').getRange('Start').insertOoxml(taken.value, 'Replace');
    await c.sync();
  });
const entry = (act) =>
  run(async (c) => {
    const controls = c.document.contentControls.getByTag(BIBLIOGRAPHY);
    controls.load('items');
    await c.sync();
    const all = controls.items[0].paragraphs;
    all.load('items/text,items/leftIndent,items/firstLineIndent,items/style,items/spaceAfter,items/font/color');
    await c.sync();
    const value = act(all.items, controls.items[0], c);
    await c.sync();
    return value;
  });

async function updating() {
  const doc = await openDocument();
  const look = async () => {
    const { citations, bibliographies } = await doc.read();
    return { texts: citations.map((c) => c.text), bibliographies };
  };
  await step('three citations and a bibliography', async () => {
    await cursorAfter('One');
    await choose('handbook', 'Roe_2005');
    const said = [await insert()];
    await cursorAfter('Two');
    await choose('gap', 'Gap_2001');
    said.push(await insert());
    await run(async (c) => {
      const note = (await paragraph(c, 'Three')).getRange('End').insertFootnote(' Note ');
      await c.sync();
      note.body.getRange('End').select();
      await c.sync();
    });
    await choose('testauthor synthetic', 'Testauthor_2099');
    said.push(await insert(), `in a note: ${await press('[data-bibliography]')}`);
    await run(async (c) => {
      (await paragraph(c, 'Tail')).styleBuiltIn = 'Heading1';
      await c.sync();
    });
    await cursorAfter('Tail');
    said.push(await press('[data-bibliography]'), await press('[data-bibliography]'), await press('[data-update]'));
    const forms = await entry((all) => all.map((p) => `${p.leftIndent} ${p.firstLineIndent} ${p.style}`));
    return { said, forms, ...(await look()) };
  });
  await step('numbers', async () => {
    const { changed } = await updateDocument(doc, numeric);
    return { changed, again: (await updateDocument(doc, numeric)).changed, ...(await look()) };
  });
  await step('a moved citation', async () => {
    await move('Two', 'One');
    const before = await look();
    await updateDocument(doc, numeric);
    return { before: before.texts, ...(await look()) };
  });
  await step('one step to undo', async () => {
    await run(async (c) => {
      c.document.undo(1);
      await c.sync();
    });
    const undone = (await look()).texts;
    await updateDocument(doc, numeric);
    return [undone, (await look()).texts];
  });
  await step('a write that fails half-way', async () => {
    const before = JSON.stringify(await doc.read());
    // the same without the adapter, to see that Word does stop half-way
    await run(async (c) => {
      const { fields } = (await paragraph(c, 'Two')).getRange();
      fields.load('items');
      await c.sync();
      fields.items[0].result.insertText('half', 'Replace');
      fields.items[0].result.insertText({ not: 'a text' }, 'End');
      await c.sync();
    }).catch(() => null);
    const out = { half: (await look()).texts.includes('half') };
    await run(async (c) => {
      c.document.undo(1);
      await c.sync();
    });
    for (const mode of ['Off', 'TrackAll']) {
      await track(mode);
      const seen = await doc.read();
      const change = (i, bad) => ({ data: seen.citations[i].data.replace('"version":1', '"version":1,"new":1'), runs: [{ text: 'half' }, { text: bad ? { not: 'a text' } : 'way', italic: true }] });
      for (const bad of [0, 2]) {
        const citations = seen.citations.map((_, i) => change(i, i === bad));
        const why = await doc.write(seen, { citations, bibliography: [[{ text: 'half' }]], added: null }).then(() => 'it did not fail', (e) => e.message);
        out[`${mode} ${bad}`] = { why, whole: JSON.stringify(await doc.read()) === JSON.stringify(seen), marked: await marked() };
      }
    }
    await track('Off');
    out.same = JSON.stringify(await doc.read()) === before;
    return out;
  });
  await step('the paragraphs of the bibliography', async () => {
    await entry((all) =>
      all.forEach((p) => {
        p.spaceAfter = 33;
        p.font.color = '#FF0000';
      }),
    );
    await move('One', 'Two');
    await updateDocument(doc, numeric);
    return { forms: await entry((all) => all.map((p) => `${p.spaceAfter} ${p.font.color}`)), ...(await look()) };
  });
  await step('track changes', async () => {
    await move('Two', 'One');
    await track('TrackAll');
    await cursorAfter('Tail');
    await choose('gap', 'Gap_2001');
    await insert();
    const before = await marked();
    const { notes } = await updateDocument(doc, numeric);
    const after = await marked();
    const texts = (await look()).texts;
    await run(async (c) => {
      c.document.changeTrackingMode = 'Off';
      c.document.body.getTrackedChanges().rejectAll();
      await c.sync();
    });
    return { before, after, notes, texts, rejected: (await look()).texts, tail: await run(async (c) => (await paragraph(c, 'Tail')).text) };
  });
  await step('a text changed by hand', async () => {
    const write = (text) =>
      run(async (c) => {
        const { fields } = (await paragraph(c, 'One')).getRange();
        fields.load('items');
        await c.sync();
        fields.items[0].result.insertText(text, 'Replace');
        await c.sync();
      });
    const { texts } = await look();
    await write('[mine]');
    const said = await press('[data-update]');
    const notice = $('[data-notice]')?.textContent;
    const byHand = (await look()).texts;
    await write(texts[1]);
    await updateDocument(doc, numeric);
    return { said, notice, byHand, texts: (await look()).texts };
  });
  await step('in the bibliography', async () => {
    await entry((all) => all[0].getRange('End').select());
    await choose('handbook', 'Roe_2005');
    const said = await insert();
    $('[data-chosen] button').click();
    return said;
  });
  await step('a deleted bibliography', async () => {
    await entry((_, control) => control.delete(false));
    await updateDocument(doc, format);
    const gone = (await look()).bibliographies;
    await cursorAfter('Tail');
    await updateDocument(doc, numeric, true);
    return { gone, ...(await look()) };
  });
  // every way to grow and shrink it: in front, inside, behind, down to nothing
  await step('works that come and go', async () => {
    const wrong = [];
    for (const works of ['abc', 'xabcy', 'c', 'abcde', 'bd', 'e', '', 'ab', 'ba', 'dcba']) {
      const lines = Array.from(works, (w, i) => [{ text: `[${i + 1}]\tby ${w}, ` }, { text: `Title ${w}`, italic: true }, { text: ', end ' }, { text: 'up', superscript: true }, { text: ' caps', small_caps: true, bold: true }]);
      const seen = await doc.read();
      await doc.write(seen, { citations: seen.citations.map(() => null), bibliography: lines.length > 0 ? lines : [[{ text: '' }]], added: null });
      const want = works ? lines.map((l) => l.map((r) => r.text).join('')) : [''];
      const { bibliographies } = await doc.read();
      const looks = works
        ? await run(async (c) => {
            const all = c.document.contentControls.getByTag(BIBLIOGRAPHY);
            all.load('items');
            await c.sync();
            const { paragraphs } = all.items[0];
            paragraphs.load('items/firstLineIndent');
            await c.sync();
            const fonts = paragraphs.items.map((p) => ['by', 'Title', 'end', 'up', 'caps'].map((t) => p.search(t).getFirst().font));
            for (const f of fonts.flat()) f.load('italic,bold,superscript,smallCaps');
            await c.sync();
            return paragraphs.items.every((p, i) => p.firstLineIndent === -36 && fonts[i].map((f) => [f.italic, f.bold, f.superscript, f.smallCaps].map(Number).join('')).join() === '0000,1000,0000,0010,0101');
          })
        : true;
      if (JSON.stringify(bibliographies) !== JSON.stringify([want]) || !looks) wrong.push([works, looks, bibliographies]);
    }
    await updateDocument(doc, numeric);
    return { wrong, ...(await look()) };
  });
  await step('three hundred citations', async () => {
    await run(async (c) => {
      c.document.body.insertOoxml(many(300), 'End');
      await c.sync();
    });
    const time = async (what) => {
      const start = performance.now();
      await what();
      return Math.round(performance.now() - start);
    };
    const ms = { read: await time(() => doc.read()), all: await time(() => updateDocument(doc, numeric)), nothing: await time(() => updateDocument(doc, numeric)) };
    const right = async () => {
      const { texts, bibliographies } = await look();
      return [texts.length, texts[0], texts.at(-1), texts.every((t, i) => t === `[${i + 1}]`), bibliographies[0].length];
    };
    const seen = [await right()];
    // each move changes all numbers
    ms.moved = [];
    for (const before of ['Many 299', 'One', 'Many 299', 'One']) {
      await move('Two', before);
      ms.moved.push(await time(() => updateDocument(doc, numeric)));
      seen.push(await right());
    }
    return { ms, seen };
  });
}

/** Word's XML of paragraphs that each cite another work, which is in no library. */
function many(count) {
  const coded = (data) => {
    const bytes = [...data].flatMap((c) => [c.charCodeAt(0) & 255, c.charCodeAt(0) >> 8]);
    return btoa(String.fromCharCode(...bytes)).replace(/.{1,76}/g, '$&\r\n');
  };
  const paragraphs = Array.from({ length: count }, (_, i) => {
    const fields = { author: `Writer${i}, Ann and Second, Ben`, title: `A long enough title of the work number ${i}`, journal: 'Journal of Made-up Results', year: `${1700 + i}`, volume: `${i}`, pages: `${i}--${i + 9}` };
    const data = JSON.stringify({ version: 1, text: '[0]', items: [{ key: `Writer_${i}`, hide_author: false, work: { kind: 'article', fields } }] });
    const char = (type, inside = '') => `<w:r><w:fldChar w:fldCharType="${type}">${inside}</w:fldChar></w:r>`;
    return `<w:p><w:r><w:t xml:space="preserve">Many ${i} </w:t></w:r>${char('begin', `<w:fldData xml:space="preserve">${coded(data)}</w:fldData>`)}<w:r><w:instrText xml:space="preserve"> ADDIN ${CITATION} </w:instrText></w:r>${char('separate')}<w:r><w:t>[0]</w:t></w:r>${char('end')}</w:p>`;
  }).join('');
  const part = (name, type, xml) => `<pkg:part pkg:name="${name}" pkg:contentType="application/${type}+xml"><pkg:xmlData>${xml}</pkg:xmlData></pkg:part>`;
  const rels = '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>';
  const body = `<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>${paragraphs}</w:body></w:document>`;
  return `<pkg:package xmlns:pkg="http://schemas.microsoft.com/office/2006/xmlPackage">${part('/_rels/.rels', 'vnd.openxmlformats-package.relationships', rels)}${part('/word/document.xml', 'vnd.openxmlformats-officedocument.wordprocessingml.document.main', body)}</pkg:package>`;
}

const open = await citations();
if (await run((c) => paragraph(c, 'Update check'))) await updating();
else if (!open.some((c) => c.text)) await first();
await step('citations', citations);
await step('visible', () =>
  run(async (c) => {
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
