// Two helpers that behave like the Rust std methods the server's query and path checks use.

/** `s.parse::<u32>()`: digits with an optional `+`, at most 4294967295; else null. */
export function parseU32(s: string): number | null {
  if (!/^\+?[0-9]+$/.test(s)) return null;
  const n = Number(s);
  return n <= 4294967295 ? n : null;
}

/**
 * `s.parse::<usize>()` on a 64-bit target, as the server reads `limit`: digits with an optional
 * `+`, at most 18446744073709551615. A value above u32 is clamped to u32::MAX (the wasm core takes
 * a u32 and caps a limit at 500 anyway); else null.
 */
export function parseUsizeClamped(s: string): number | null {
  if (!/^\+?[0-9]+$/.test(s)) return null;
  const n = BigInt(s);
  return n <= 18446744073709551615n ? Number(n < 4294967295n ? n : 4294967295n) : null;
}

const CONTROL = /^\p{Cc}$/u;

/** `char::is_control` of one character (one code point). */
export const isControl = (ch: string): boolean => CONTROL.test(ch);
