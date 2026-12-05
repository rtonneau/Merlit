// Types of text.js, the string helpers that behave like the Rust std methods the server uses.
// text.js stays JavaScript for now (it is replaced later): these declarations describe its exports.

export function isWhitespaceCode(code: number): boolean;
/** `ch` is one character (one code point). */
export function isWhitespace(ch: string): boolean;
export function trimStart(s: string): string;
export function trimEnd(s: string): string;
export function trim(s: string): string;
/** `s.trim_start_matches(['\r', '\n'])` */
export function trimStartNewlines(s: string): string;
/** `s.trim_end_matches(['\r', '\n'])` */
export function trimEndNewlines(s: string): string;
/** `s.split_inclusive('\n')`: every line keeps its `\n`; no empty last piece. */
export function splitInclusive(s: string): string[];
/** `s.lines()`: split at `\n`, drop one `\r` before it; no empty last piece. */
export function lines(s: string): string[];
export const isAlphabetic: (ch: string) => boolean;
export const isAlphanumeric: (ch: string) => boolean;
export const isControl: (ch: string) => boolean;
export const isAsciiAlphabetic: (ch: string) => boolean;
export const isAsciiDigit: (ch: string) => boolean;
/** `char::is_ascii_whitespace`: space, \t, \n, \f, \r (not \v). */
export function isAsciiWhitespaceCode(code: number): boolean;
/** The code point starting at UTF-16 index `i`, as a string. */
export function charAt(s: string, i: number): string;
/** The code point ending just before UTF-16 index `i`, or undefined. */
export function charBefore(s: string, i: number): string | undefined;
/** `s.parse::<u32>()`: digits with an optional `+`, at most 4294967295; else null. */
export function parseU32(s: string): number | null;
/** `s.parse::<i32>()`: digits with an optional sign; else null. */
export function parseI32(s: string): number | null;
/** Order of Rust `String`: by code point (UTF-8 byte order), not UTF-16 unit. */
export function compare(a: string, b: string): number;
/** Number of UTF-8 bytes of `s.slice(0, end)`. */
export function utf8Length(s: string, end?: number): number;
/** `s.split_whitespace()`: the non-empty pieces between runs of Rust white space. */
export function splitWhitespace(s: string): string[];
/** `s.chars().count()`: the number of code points. */
export function charCount(s: string): number;
