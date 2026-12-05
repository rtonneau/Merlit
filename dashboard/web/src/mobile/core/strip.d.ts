// Types of strip.js, the markup stripper of the search (port of dashboard/src/strip.rs).

/**
 * Plain text plus, per character, the span `[start, end]` in the original (UTF-16 indices).
 * `chars` are single code points; `math` holds the span (delimiters included) of every math span.
 */
export interface Stripped {
  chars: string[];
  spans: [number, number][];
  math: [number, number][];
}

/** Strip the markup of `src`. */
export function strip(src: string): Stripped;
/** The plain text of a `Stripped`. */
export function text(stripped: Stripped): string;
