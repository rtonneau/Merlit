// Types of toml.js, the TOML reader for `tags.toml` and `authors.toml`.

/** An integer, a float or a date-time: kept as its source text, so a caller can tell it from a string. */
export interface TomlOpaque {
  type: 'integer' | 'float' | 'datetime';
  raw: string;
}

/** A table is a `Map` in file order. */
export type TomlTable = Map<string, TomlValue>;

export type TomlValue = string | boolean | TomlOpaque | TomlValue[] | TomlTable;

/** `{ok: table}`, or `{err: message}` on invalid TOML. */
export function parse(input: string): { ok: TomlTable } | { err: string };
export function isTable(value: unknown): value is TomlTable;
