// The tag list: `tags.toml` at the repository root, a `[tags]` table of `name = "description"`.
// Read side only; port of dashboard/src/tags.rs (`load`, `is_kebab`, `list`): keep the two in step.

import { readText } from './files.js';
import { scan } from './papers.js';
import * as toml from './toml.js';

/** check.py `TAG_NAME`: lowercase letters and digits in groups joined by single hyphens. */
export function isKebab(name) {
  return name !== '' && !name.startsWith('-') && !name.endsWith('-') && !name.includes('--') && /^[a-z0-9-]+$/.test(name);
}

/**
 * The [name, description] pairs in file order. Empty when the file is missing or malformed, or
 * has no `[tags]` table; a name that is not kebab-case is skipped, a description that is not a
 * string reads as "".
 */
export function load(files) {
  const text = readText(files, 'tags.toml');
  if (text === null) return [];
  const doc = toml.parse(text);
  if ('err' in doc) return [];
  const table = doc.ok.get('tags');
  if (!toml.isTable(table)) return [];
  return [...table].filter(([name]) => isKebab(name)).map(([name, d]) => [name, typeof d === 'string' ? d : '']);
}

/** Every tag of `tags.toml`, in file order, with the cards that use it (the parsed cards only). */
export function list(files) {
  const lib = scan(files);
  return load(files).map(([name, description]) => {
    const cards = lib.papers.filter((p) => p.tags.includes(name)).map((p) => ({ key: p.key, folder: p.folder }));
    return { name, description, count: cards.length, cards };
  });
}

/** `GET /api/tags` */
export function getTags(files) {
  return { tags: list(files) };
}
