// A document in memory, for the tests: text, fields and notes in order, and a cursor.
import { CITATION, isCitation, type WordDocument } from './document.js';
import type { Run } from './service.js';

export interface FakeField {
  code: string;
  data: string;
  text: string;
}
export type Piece = string | FakeField | { note: Piece[] };

export class FakeDocument implements WordDocument {
  /** Where the next citation goes: before the piece `at` of this list. */
  cursor: { pieces: Piece[]; at: number };

  constructor(readonly body: Piece[]) {
    this.cursor = { pieces: body, at: body.length };
  }

  citations(): Promise<string[]> {
    const data = (pieces: Piece[]): string[] =>
      pieces.flatMap((p) => {
        if (typeof p === 'string') return [];
        if ('note' in p) return data(p.note);
        return isCitation(p.code) ? [p.data] : [];
      });
    return Promise.resolve(data(this.body));
  }

  insert(data: string, runs: Run[]): Promise<void> {
    this.cursor.pieces.splice(this.cursor.at, 0, { code: ` ADDIN ${CITATION} `, data, text: runs.map((r) => r.text).join('') });
    return Promise.resolve();
  }
}
