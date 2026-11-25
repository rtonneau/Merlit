// The file map and the few "disk" lookups the Rust server does with `std::fs`.
//
// A file map is a plain object `{path: text}` of the tracked files of the base, paths
// relative to the repository root with `/` (`papers/<folder>/card.md`). A path that is
// a key is a file; a directory is a prefix of keys. Pure: no DOM, no fetch.

const has = (files, path) => Object.prototype.hasOwnProperty.call(files, path);

/** The text of a file, or null when it is not in the map (`fs::read` failing). */
export function readText(files, path) {
  return has(files, path) ? files[path] : null;
}

export function isFile(files, path) {
  return has(files, path);
}

/** True when some file lives under `dir/` (`Path::is_dir`). */
export function isDir(files, dir) {
  const prefix = `${dir}/`;
  return Object.keys(files).some((k) => k.startsWith(prefix));
}

/** Names of the files directly in `dir` (not in its sub-folders), unsorted. */
export function fileNames(files, dir) {
  const prefix = `${dir}/`;
  const names = [];
  for (const k of Object.keys(files)) {
    if (k.startsWith(prefix) && !k.includes('/', prefix.length)) names.push(k.slice(prefix.length));
  }
  return names;
}

/** Names of the sub-folders directly in `dir`, unsorted and unique. */
export function dirNames(files, dir) {
  const prefix = `${dir}/`;
  const names = new Set();
  for (const k of Object.keys(files)) {
    if (!k.startsWith(prefix)) continue;
    const slash = k.indexOf('/', prefix.length);
    if (slash >= 0) names.add(k.slice(prefix.length, slash));
  }
  return [...names];
}
