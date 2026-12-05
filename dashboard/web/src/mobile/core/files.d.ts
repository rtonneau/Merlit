// Types of files.js, the file map and the few "disk" lookups the Rust server does with `std::fs`.

/**
 * The tracked files of the base: path (relative to the root, `/` separators) to content. A text
 * file is a string; the binary assets (figures) of a Snapshot are `Uint8Array`. The read core
 * only opens text files.
 */
export type FileMap = Record<string, string | Uint8Array<ArrayBuffer>>;

/** The text of a file, or null when it is not in the map (`fs::read` failing). */
export function readText(files: FileMap, path: string): string | null;
export function isFile(files: FileMap, path: string): boolean;
/** True when some file lives under `dir/` (`Path::is_dir`). */
export function isDir(files: FileMap, dir: string): boolean;
/** Names of the files directly in `dir` (not in its sub-folders), unsorted. */
export function fileNames(files: FileMap, dir: string): string[];
/** Names of the sub-folders directly in `dir`, unsorted and unique. */
export function dirNames(files: FileMap, dir: string): string[];
