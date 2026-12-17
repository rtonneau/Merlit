// The steps that the pane runs by itself in Word, for tools/word-live-check.ps1 (which bundles this file and judges
// what it reports). They use the pane as a user does, by its boxes and buttons, and Office.js for what the user does
// in the document: put the cursor somewhere, add a footnote.
import { openDocument } from '../dashboard/web/src/word/wordAdapter.ts';
import { BIBLIOGRAPHY, CITATION, isCitation, readCitation } from '../dashboard/web/src/word/document.ts';
import { addWork, format, search } from '../dashboard/web/src/word/service.ts';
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

/** Do something that the pane then works on, and give what the pane says. */
async function acted(what) {
  const main = $('main');
  let started = false;
  const watch = new MutationObserver(() => (started ||= main.getAttribute('aria-busy') === 'true'));
  watch.observe(main, { attributes: true });
  await what();
  await until('the start', () => started);
  await until('the end', () => main.getAttribute('aria-busy') === 'false');
  watch.disconnect();
  return [...document.querySelectorAll('[data-done], [data-failed], [data-note]')].map((e) => e.textContent.trim()).filter(Boolean).join(' ');
}
/** Press a button of the pane. */
const press = async (selector) => {
  const button = await until(selector, () => $(`${selector}:enabled`));
  return acted(() => button.click());
};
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
    $('[data-cancel]').click();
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
    $('[data-cancel]').click();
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
/** New lines of a bibliography in the same style. */
const whole = (lines) => ({ lines, looks: [], anew: false, hanging: null });
const numeric = (_style, citations) => format('ieee', citations);
/** Undo one step, and forget the others: Word mixes up the notes when more is undone after a program did it. */
const undo = () =>
  run(async (c) => {
    c.document.undo(1);
    await c.sync();
    c.document.undoClear();
    await c.sync();
  });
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
    await undo();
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
    await undo();
    for (const mode of ['Off', 'TrackAll']) {
      await track(mode);
      const seen = await doc.read();
      const change = (i, bad) => ({ data: seen.citations[i].data.replace('"version":1', '"version":1,"new":1'), runs: [{ text: 'half' }, { text: bad ? { not: 'a text' } : 'way', italic: true }], look: [] });
      for (const bad of [0, 2]) {
        const citations = seen.citations.map((_, i) => change(i, i === bad));
        const why = await doc.write(seen, { citations, bibliography: whole([[{ text: 'half' }]]), added: null, settings: { style: 'half', automatic: false, lines: [] } }).then(() => 'it did not fail', (e) => e.message);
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
    $('[data-cancel]').click();
    return said;
  });
  await step('a deleted bibliography', async () => {
    await entry((_, control) => control.delete(false));
    await updateDocument(doc, format);
    const gone = (await look()).bibliographies;
    await cursorAfter('Tail');
    await updateDocument(doc, numeric, { add: true });
    return { gone, ...(await look()) };
  });
  // every way to grow and shrink it: in front, inside, behind, down to nothing
  await step('works that come and go', async () => {
    const wrong = [];
    for (const works of ['abc', 'xabcy', 'c', 'abcde', 'bd', 'e', '', 'ab', 'ba', 'dcba']) {
      const lines = Array.from(works, (w, i) => [{ text: `[${i + 1}]\tby ${w}, ` }, { text: `Title ${w}`, italic: true }, { text: ', end ' }, { text: 'up', superscript: true }, { text: ' caps', small_caps: true, bold: true }]);
      const seen = await doc.read();
      await doc.write(seen, { citations: seen.citations.map(() => null), bibliography: whole(lines.length > 0 ? lines : [[{ text: '' }]]), added: null, settings: null });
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

// ---- The document of editing and styles ----

const ITALIC = `<style xmlns="http://purl.org/net/xbiblio/csl" class="in-text" version="1.0"><info><title>All italic</title><id>all-italic</id><updated>2020-01-01T00:00:00+00:00</updated></info>
<citation><layout font-style="italic" delimiter="; "><text variable="title"/></layout></citation><bibliography><layout><text variable="title" font-style="italic"/></layout></bibliography></style>`;
const BARE = ITALIC.replace('All italic', 'No list').replace('all-italic', 'no-list').replace(/<bibliography>.*<\/bibliography>/, '');

/** Put the cursor into the citation of a paragraph, as a click does. `note`: the one in the footnote. */
const into = (text, note = false) =>
  run(async (c) => {
    let { fields } = (await paragraph(c, text)).getRange();
    if (note) {
      const { footnotes } = c.document.body;
      footnotes.load('items');
      await c.sync();
      ({ fields } = footnotes.items[0].body);
    }
    fields.load('items/code');
    await c.sync();
    const { result } = fields.items.find((f) => isCitation(f.code));
    result.load('text');
    await c.sync();
    const part = result.search(result.text.slice(1, 4));
    part.load('items');
    await c.sync();
    part.items[0].getRange('End').select();
    await c.sync();
  });
const editing = () => $('[data-editing=true]');
const form = () => until('the form of the citation', editing);
const pause = (ms) => new Promise((r) => setTimeout(r, ms));
const pick = (id) =>
  acted(() => {
    const box = $('[data-style]');
    box.value = id;
    box.dispatchEvent(new Event('change', { bubbles: true }));
  });
async function addFile(name, text) {
  const files = new DataTransfer();
  files.items.add(new File([text], name));
  const box = $('[data-add-style]');
  box.files = files.files;
  box.dispatchEvent(new Event('change', { bubbles: true }));
  await pause(50);
  return (await until('the added style', () => $('[data-added-style], [data-failed-style]'))).textContent;
}

async function styling() {
  const doc = await openDocument();
  const look = async () => {
    const { citations, bibliographies, settings } = await doc.read();
    return { texts: citations.map((c) => c.text), bibliographies, settings };
  };
  /** The formatting of each citation, and of each paragraph of the bibliography: italic and superscript, 2: in part. */
  const fonts = () =>
    run(async (c) => {
      const { fields, footnotes } = c.document.body;
      fields.load('items/code');
      footnotes.load('items');
      await c.sync();
      footnotes.items[0].body.fields.load('items/code');
      await c.sync();
      const all = [...fields.items, ...footnotes.items[0].body.fields.items].filter((f) => isCitation(f.code)).map((f) => f.result);
      const { paragraphs } = c.document.contentControls.getByTag(BIBLIOGRAPHY).getFirst();
      paragraphs.load('items/text,items/firstLineIndent,items/leftIndent');
      for (const r of all) r.load('text');
      for (const r of all) r.font.load('italic,superscript');
      await c.sync();
      for (const p of paragraphs.items) p.getRange('Content').font.load('italic,superscript');
      const entries = paragraphs.items.map((p) => ({ p, font: p.getRange('Content').font }));
      for (const e of entries) e.font.load('italic,superscript');
      await c.sync();
      const of = (f) => [f.italic, f.superscript].map((v) => (v === null ? 2 : Number(v))).join('');
      return { citations: all.map((r) => `${r.text} ${of(r.font)}`), entries: entries.map(({ p, font }) => `${p.text.slice(0, 12)} ${of(font)} ${p.leftIndent} ${p.firstLineIndent}`) };
    });
  const paragraphs = () =>
    run(async (c) => {
      const all = c.document.body.paragraphs;
      all.load('items/text');
      await c.sync();
      return all.items.map((p) => p.text);
    });

  await step('behind a citation', async () => {
    await run(async (c) => {
      (await paragraph(c, 'Two')).getRange('Whole').font.italic = true; // the user's
      await c.sync();
    });
    await cursorAfter('One');
    await choose('handbook', 'Roe_2005');
    const said = [await insert()];
    await pause(1500);
    const after = [editing() !== null];
    await cursorAfter('One');
    await pause(1500);
    after.push(editing() !== null);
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
    said.push(await insert());
    await cursorAfter('Tail');
    said.push(await press('[data-bibliography]'));
    return { said, after, fonts: await fonts(), ...(await look()) };
  });
  await step('a changed citation', async () => {
    const before = await paragraphs();
    await into('One');
    const shown = await form();
    const keys = () => [...document.querySelectorAll('[data-chosen]')].map((e) => e.dataset.chosen);
    const had = { keys: keys(), title: shown.textContent.includes('A made-up handbook'), save: $('[data-save]').disabled };
    await choose('gap', 'Gap_2001', { page: '7', prefix: 'see' });
    $('[data-chosen=Gap_2001] [data-up]').click();
    await pause(100);
    $('[data-chosen=Roe_2005] [data-hide]').click();
    const order = keys();
    // the cursor goes elsewhere: what was typed stays
    await cursorAfter('Tail');
    await pause(1000);
    const stays = [keys().join(), editing() !== null].join();
    const said = await press('[data-save]');
    const texts = await paragraphs();
    await into('Three', true);
    const inNote = await until('the form of the note', () => editing() && $('[data-chosen=Testauthor_2099]'));
    type(inNote.querySelector('[data-field=page]'), '3');
    const saidNote = await press('[data-save]');
    // and back, taking a work out
    await into('One');
    await until('the form', () => editing() && $('[data-chosen=Gap_2001]'));
    const again = [$('[data-chosen=Gap_2001] [data-field=page]').value, $('[data-chosen=Gap_2001] [data-field=prefix]').value, $('[data-chosen=Roe_2005] [data-hide]').checked];
    $('[data-chosen=Gap_2001] [data-remove]').click();
    await pause(100);
    $('[data-chosen=Roe_2005] [data-hide]').click();
    await press('[data-save]');
    await cursorAfter('Tail');
    await until('the form to close', () => !editing());
    return { before, had, order, stays, said, saidNote, again, changed: texts.filter((t, i) => t !== before[i]), ...(await look()) };
  });
  await step('styles', async () => {
    const out = { start: await fonts() };
    for (const id of ['nature', 'apa', 'nature', 'ieee', 'apa']) out[`${Object.keys(out).length} ${id}`] = { said: await pick(id), ...(await fonts()), style: (await look()).settings.style };
    return out;
  });
  await step('a style of the user', async () => {
    const out = { bad: await addFile('bad.csl', '<html/>'), added: await addFile('../My italic.csl', ITALIC) };
    out.ids = [...document.querySelectorAll('[data-style] optgroup option')].map((o) => o.value);
    out.bare = await addFile('none.csl', BARE);
    await pick('My-italic.csl');
    out.italic = await fonts();
    out.lines = (await look()).settings.lines.length;
    out.saidBare = await pick('none.csl');
    out.empty = (await look()).bibliographies;
    await pick('My-italic.csl');
    await pick('apa');
    out.back = await fonts();
    return out;
  });
  await step('undo of a style', async () => {
    await pick('nature');
    await undo();
    const undone = await look();
    await press('[data-update]');
    const after = await look();
    await pick('apa');
    return { undone: [undone.texts, undone.settings.style], after: [after.texts, after.settings.style], fonts: await fonts() };
  });
  await step('a hand edit', async () => {
    const write = (text) =>
      run(async (c) => {
        const { fields } = (await paragraph(c, 'One')).getRange();
        fields.load('items');
        await c.sync();
        fields.items[0].result.insertText(text, 'Replace');
        await c.sync();
      });
    await write('(my words)');
    await press('[data-update]');
    const ask = $('[data-asked]').textContent;
    const untouched = (await look()).texts;
    await press('[data-keep]');
    const kept = { notice: [...document.querySelectorAll('[data-notice]')].map((e) => e.textContent), asked: $('[data-asked]') !== null };
    await press('[data-update]');
    kept.again = $('[data-asked]') !== null;
    await pick('ieee');
    kept.texts = (await look()).texts;
    await pick('apa');
    await into('One');
    await form();
    kept.told = $('[data-by-hand]')?.textContent;
    await press('[data-save]');
    const saved = (await look()).texts;
    await cursorAfter('Tail');
    await write('(other words)');
    await press('[data-update]');
    await press('[data-replace]');
    return { ask, untouched, kept, saved, replaced: (await look()).texts, notices: $('[data-notice]')?.textContent ?? null };
  });
  await step('a work from elsewhere', async () => {
    await cursorAfter('Three');
    const work = { kind: 'article', fields: { author: 'Far, Fay', title: 'From {E}lsewhere <b>', journal: 'J', year: '1999' } };
    await doc.insert(JSON.stringify({ version: 1, text: 'x', items: [{ key: 'Far_1999', hide_author: false, work }] }), [{ text: 'x' }]);
    await press('[data-update]');
    const offered = $('[data-unknown]').textContent;
    const said = await press('[data-add="Far_1999"]');
    await press('[data-update]');
    return { offered, said, after: $('[data-unknown]') !== null, ...(await look()) };
  });
  await step('automatic updating off', async () => {
    await pick('ieee');
    const before = await look();
    await acted(() => $('[data-automatic]').click());
    await run(async (c) => {
      (await paragraph(c, 'Update')).getRange('End').select(); // in front of all others
      await c.sync();
    });
    await choose('testauthor synthetic', 'Testauthor_2099');
    const said = await insert();
    const one = await look();
    await press('[data-update]');
    return { before, said, one, all: await look() };
  });
  await step('beside a citation', async () => {
    await acted(() => $('[data-automatic]').click());
    const fieldsOfTail = async (c) => {
      const { fields } = (await paragraph(c, 'Tail')).getRange();
      fields.load('items/code');
      await c.sync();
      return fields.items;
    };
    const tail = () =>
      run(async (c) => {
        const p = await paragraph(c, 'Tail');
        return [p.text, (await fieldsOfTail(c)).length];
      });
    const quick = async (query, key) => {
      type($('input[type=search]'), query);
      return press(`[data-quick="${key}"]`);
    };
    // what is there goes at the end
    const before = await tail();
    await run(async (c) => {
      (await paragraph(c, 'Tail')).getRange('End').insertText(' beside ', 'End');
      await c.sync();
    });
    await cursorAfter('Tail');
    const said = [];
    const texts = [];
    // the cursor is never moved: it has to stay behind the citation
    for (const [query, key] of [['handbook', 'Roe_2005'], ['gap', 'Gap_2001'], ['handbook', 'Roe_2005'], ['testauthor synthetic', 'Testauthor_2099']]) {
      said.push(await quick(query, key));
      texts.push(await tail());
      await pause(1500); // the form follows the cursor meanwhile
      texts.at(-1).push(editing() !== null);
    }
    const works = (await citations()).find((c) => c.works?.length === 3)?.works.map((w) => w.key);
    // right before the citation, and with a space between
    await run(async (c) => {
      (await fieldsOfTail(c)).at(-1).select('Start');
      await c.sync();
    });
    said.push(await quick('from elsewhere', 'Far_1999'));
    texts.push(await tail());
    const first = (await citations()).find((c) => c.works?.length === 4)?.works.map((w) => w.key);
    await run(async (c) => {
      (await paragraph(c, 'Tail')).getRange('End').insertText(' ', 'End');
      await c.sync();
    });
    await cursorAfter('Tail');
    said.push(await quick('gap', 'Gap_2001'));
    texts.push(await tail());
    // a note
    await run(async (c) => {
      const note = (await paragraph(c, 'Update')).getRange('End').insertFootnote(' Beside ');
      await c.sync();
      note.body.getRange('End').select();
      await c.sync();
    });
    said.push(await quick('gap', 'Gap_2001'), await quick('handbook', 'Roe_2005'));
    const note = await run(async (c) => {
      const { footnotes } = c.document.body;
      footnotes.load('items');
      await c.sync();
      const { body } = footnotes.items[0];
      body.load('text');
      body.fields.load('items');
      await c.sync();
      const out = [body.text, body.fields.items.length];
      // as before this step
      footnotes.items[0].delete();
      for (const f of (await fieldsOfTail(c)).slice(before[1])) f.delete();
      await c.sync();
      return out;
    });
    // citations that touch already, as a document may have them; the last stands alone in the next paragraph
    const row = [];
    const put = async (key) => {
      const work = { kind: 'book', fields: { title: key } };
      await doc.insert(JSON.stringify({ version: 1, text: `(${key})`, items: [{ key, hide_author: false, work }] }), [{ text: `(${key})` }]);
    };
    await cursorAfter('Tail');
    for (const key of ['Roe_2005', 'Gap_2001', 'Testauthor_2099', 'Roe_2005']) await put(key);
    await run(async (c) => {
      (await paragraph(c, 'Tail')).insertParagraph('', 'After').getRange('Start').select();
      await c.sync();
    });
    await put('Gap_2001');
    const rows = () =>
      run(async (c) => {
        const p = await paragraph(c, 'Tail');
        const next = p.getNextOrNullObject();
        next.load('text');
        await c.sync();
        return [p.text, (await fieldsOfTail(c)).length, next.text];
      });
    row.push(await rows());
    await press('[data-update]');
    row.push(await rows());
    await undo();
    row.push(await rows());
    await press('[data-update]');
    row.push(await rows());
    await run(async (c) => {
      const p = await paragraph(c, 'Tail');
      p.getNextOrNullObject().delete();
      for (const f of (await fieldsOfTail(c)).slice(before[1])) f.delete();
      await c.sync();
    });
    await cursorAfter('Tail');
    await press('[data-update]');
    await acted(() => $('[data-automatic]').click());
    return { before, said, texts, works, first, note, row };
  });
  await step('a write that fails in a note', async () => {
    // the user's italic on a citation in a note must survive the taking back
    const italic = (on) =>
      run(async (c) => {
        const { footnotes } = c.document.body;
        footnotes.load('items');
        await c.sync();
        const { fields } = footnotes.items[0].body;
        fields.load('items/code');
        await c.sync();
        fields.items.filter((f) => isCitation(f.code))[0].result.font.italic = on;
        await c.sync();
      });
    await italic(true);
    const seen = await doc.read();
    const looks = await fonts();
    const citations = seen.citations.map((c, i) => ({ data: c.data, look: [], runs: [{ text: 'half' }, { text: i === seen.citations.length - 1 ? { not: 'a text' } : 'way' }] }));
    const changes = { citations, bibliography: whole([[{ text: 'half' }]]), added: null, settings: { style: 'half', automatic: true, lines: [] } };
    const out = { texts: seen.citations.map((c) => c.text), why: await doc.write(seen, changes).then(() => 'it did not fail', (e) => e.message) };
    out.whole = JSON.stringify(await doc.read()) === JSON.stringify(seen);
    out.looks = JSON.stringify(await fonts()) === JSON.stringify(looks);
    await italic(false);
    return out;
  });
  // for the next opening
  await doc.configure({ style: '../gone.csl' });
}

async function reopened() {
  const doc = await openDocument();
  await step('a missing style', async () => {
    const told = (await until('the notice', () => $('[data-missing-style]'))).textContent;
    await until('the settings', () => !$('[data-automatic]').disabled);
    const before = await doc.read();
    const off = { automatic: $('[data-automatic]').checked, update: $('[data-update]').disabled, insert: $('[data-insert]').disabled, chosen: $('[data-style]').value };
    const said = await pick('apa');
    const after = await doc.read();
    return { told, off, said, style: before.settings.style, before: before.citations.map((c) => c.text), after: after.citations.map((c) => c.text), settings: after.settings, still: $('[data-missing-style]') !== null };
  });
}

// ---- The conversion of an EndNote document ----

/** A picture that cannot be made small, so that Word gives the file in more than one piece. */
function noise() {
  const canvas = Object.assign(document.createElement('canvas'), { width: 1600, height: 1400 });
  const to = canvas.getContext('2d');
  const image = to.createImageData(canvas.width, canvas.height);
  for (let i = 0; i < image.data.length; i++) image.data[i] = i % 4 === 3 ? 255 : Math.random() * 256;
  to.putImageData(image, 0, 0);
  return canvas.toDataURL('image/png').split(',')[1];
}

async function converting() {
  const doc = await openDocument();
  const fresh = async () => (await search('Fresh')).total;
  const all = (selector) => [...document.querySelectorAll(selector)].map((e) => e.textContent.replace(/\s+/g, ' ').trim());
  const text = () => run(async (c) => {
    c.document.body.load('text');
    c.document.body.fields.load('items/code');
    await c.sync();
    return [c.document.body.text, c.document.body.fields.items.map((f) => f.code)];
  });
  await step('a preview', async () => {
    await run(async (c) => {
      const picture = (await paragraph(c, 'Tail')).getRange('End').insertInlinePictureFromBase64(noise(), 'End');
      picture.width = 400;
      await c.sync();
    });
    const said = await press('[data-preview-conversion]');
    const keys = [...document.querySelectorAll('[data-matched]')].map((e) => e.dataset.matched);
    const out = { said, count: $('[data-converted]')?.dataset.converted, matched: keys, new: all('[data-new]').join(' '), asks: all('[data-asks]'), left: all('[data-left]').length, kept: $('[data-list-kept]')?.textContent };
    $('[data-cancel-conversion]').click();
    await pause(100);
    return { ...out, cancelled: $('[data-preview]') === null, found: await fresh(), size: (await doc.file()).size };
  });
  await step('a library that changed', async () => {
    await press('[data-preview-conversion]');
    // the key of the preview goes to another work
    await addWork('New_2011', { kind: 'misc', fields: { title: 'In between', year: '2011' } }, false);
    return { said: await press('[data-convert]'), found: await fresh(), gone: $('[data-preview]') === null };
  });
  await step('a conversion', async () => {
    const before = JSON.stringify([await text(), await doc.read()]);
    await press('[data-preview-conversion]');
    const said = await press('[data-convert]');
    return { said, same: JSON.stringify([await text(), await doc.read()]) === before };
  });
}

async function converted() {
  const doc = await openDocument();
  const look = async () => {
    const { citations, bibliographies } = await doc.read();
    return { texts: citations.map((c) => c.text), bibliographies };
  };
  const told = () => [...document.querySelectorAll('[data-notice]')].map((e) => e.textContent).join(' ');
  await step('a converted document', async () => {
    const count = (await until('the count', () => $('[data-count]'))).dataset.count;
    const notice = told();
    const said = await press('[data-update]');
    const ask = $('[data-asked]')?.textContent;
    const updated = await look();
    await press('[data-replace]');
    const lines = await run(async (c) => {
      const { paragraphs } = c.document.body;
      paragraphs.load('items/text');
      await c.sync();
      return paragraphs.items.map((p) => p.text);
    });
    return { count, notice, said, ask, updated, replaced: await look(), lines, notices: told(), unknown: $('[data-unknown]')?.textContent ?? null };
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

// the pane remembers the style chosen last: a check starts without one
if (localStorage.getItem('merlit.word.style') !== null) {
  localStorage.removeItem('merlit.word.style');
  location.reload();
  await new Promise(() => {});
}
const open = await citations();
if (await run((c) => paragraph(c, 'Update styles'))) await (open.length > 0 ? reopened() : styling());
else if (await run((c) => paragraph(c, 'Update check'))) await updating();
else if (await run((c) => paragraph(c, 'Convert check'))) await (open.length > 0 ? converted() : converting());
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
localStorage.removeItem('merlit.word.style');
await post('done', null);
