// A document in memory, for the tests: text, fields, notes and bibliographies in order, and a cursor.
import { CITATION, isCitation, readSettings, textOf, type Beside, type Changes, type DocumentState, type Place, type Settings, type WordDocument } from './document.js';
import type { Run } from './service.js';

export interface FakeField {
  code: string;
  data: string;
  text: string;
}
export type Piece = string | FakeField | { note: Piece[] } | { bibliography: string[] };

export class FakeDocument implements WordDocument {
  /** Where the next citation goes: before the piece `at` of this list. */
  cursor: { pieces: Piece[]; at: number };
  tracked = false;
  /** Tell of citations that touch. Off: most tests put theirs side by side only to be short. */
  touches = false;
  /** Our settings, as the document holds them. */
  settings: unknown = null;
  /** The field the cursor is in. */
  inside: FakeField | null = null;
  /** The changes that were written. */
  writes: Changes[] = [];
  /** The documents that were opened. */
  opened: string[] = [];

  constructor(readonly body: Piece[]) {
    this.cursor = { pieces: body, at: body.length };
  }

  private fields(pieces: Piece[] = this.body): FakeField[] {
    return pieces.flatMap((p) => {
      if (typeof p === 'string' || 'bibliography' in p) return [];
      if ('note' in p) return this.fields(p.note);
      return isCitation(p.code) ? [p] : [];
    });
  }

  private get bibliographies(): { bibliography: string[] }[] {
    return this.body.filter((p) => typeof p !== 'string' && 'bibliography' in p);
  }

  private get touching(): number[] {
    const near = (pieces: Piece[]): FakeField[] =>
      pieces.flatMap((p, i) => (typeof p === 'string' || 'bibliography' in p ? [] : 'note' in p ? near(p.note) : this.fields().includes(p) && this.fields().includes(pieces[i - 1] as FakeField) ? [p] : []));
    return this.touches ? near(this.body).map((f) => this.fields().indexOf(f)) : [];
  }

  private remove(field: FakeField, pieces: Piece[] = this.body): void {
    if (pieces.includes(field)) pieces.splice(pieces.indexOf(field), 1);
    for (const p of pieces) if (typeof p !== 'string' && 'note' in p) this.remove(field, p.note);
  }

  read(): Promise<DocumentState> {
    return Promise.resolve({
      citations: this.fields().map(({ data, text }) => ({ data, text })),
      touching: this.touching,
      bibliographies: this.bibliographies.map((b) => [...b.bibliography]),
      tracked: this.tracked,
      settings: readSettings(this.settings),
    });
  }

  async write(seen: DocumentState, changes: Changes): Promise<boolean> {
    if (JSON.stringify(await this.read()) !== JSON.stringify(seen)) return false;
    this.writes.push(changes);
    const { bibliography, added } = changes;
    const fields = this.fields();
    for (const i of changes.gone ?? []) this.remove(fields[i]);
    fields.forEach((field, i) => {
      const change = changes.citations[i];
      if (!change) return;
      field.data = change.data;
      if (change.runs) field.text = textOf(change.runs);
    });
    if (bibliography) for (const b of this.bibliographies) b.bibliography = bibliography.lines.map(textOf);
    if (added) this.body.splice(this.cursor.at, 0, { bibliography: added.lines.map(textOf) });
    if (changes.settings) this.settings = changes.settings;
    return true;
  }

  insert(data: string, runs: Run[]): Promise<void> {
    this.cursor.pieces.splice(this.cursor.at, 0, { code: ` ADDIN ${CITATION} `, data, text: textOf(runs) });
    return Promise.resolve();
  }

  configure(change: Partial<Settings>): Promise<void> {
    this.settings = { ...readSettings(this.settings), ...change };
    return Promise.resolve();
  }

  async atCursor(): Promise<Place | null> {
    const index = this.fields().findIndex((f) => f === this.inside);
    return index < 0 ? null : { seen: (await this.read()).citations, index };
  }

  async beside(): Promise<Beside | null> {
    const { pieces, at } = this.cursor;
    const { citations } = await this.read();
    const all = this.fields();
    for (const [piece, before] of [[this.inside, false], [pieces[at - 1], false], [pieces[at], true]] as const) {
      const index = all.findIndex((f) => f === piece);
      if (index >= 0) return { seen: citations, index, before };
    }
    return null;
  }

  watch(): void {
    // the tests move the cursor themselves
  }

  file(): Promise<Blob> {
    return Promise.resolve(new Blob([JSON.stringify(this.body)]));
  }

  openCopy(file: string): Promise<void> {
    this.opened.push(file);
    return Promise.resolve();
  }
}
