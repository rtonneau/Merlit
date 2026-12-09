// What the views ask of each other through the App (and the Mobile App).

/** A Library filter: one tag or one author (a paper's badge, the Tags or the Authors view). */
export interface LibraryFilter {
  tag?: string;
  author?: string;
}

/** A filter the Library shows alone; `n` counts the requests, so the same filter applies again. */
export type FilterRequest = LibraryFilter & { n: number };

/** A paper the Library opens; `n` counts the requests. */
export interface OpenRequest {
  folder: string;
  n: number;
  /** PDF page index to open at (default 1). */
  page?: number;
  /** Open the supplement text instead of the main one. */
  si?: boolean;
}
