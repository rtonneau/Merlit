// Types of tags.js: the tag list of `tags.toml` (port of dashboard/src/tags.rs, read side).

import type { FileMap } from './files.js';

/** One tag of `GET /api/tags`, with the cards that use it. */
export interface TagInfo {
  name: string;
  description: string;
  count: number;
  cards: { key: string; folder: string }[];
}

/** check.py `TAG_NAME`: lowercase letters and digits in groups joined by single hyphens. */
export function isKebab(name: string): boolean;
/** The `[name, description]` pairs in file order. */
export function load(files: FileMap): [string, string][];
/** Every tag of `tags.toml`, in file order, with the cards that use it. */
export function list(files: FileMap): TagInfo[];
/** `GET /api/tags` */
export function getTags(files: FileMap): { tags: TagInfo[] };
