// Types of frontmatter.js, the minimal `key: value` / `[a, b]` frontmatter parser.

/** A value is a string (Rust `Value::Text`) or a list of strings (`Value::List`). */
export type FrontmatterValue = string | string[];

/** Split `---` delimited frontmatter from a document; no frontmatter gives an empty map. */
export function parse(doc: string): { fm: Map<string, FrontmatterValue>; body: string };
