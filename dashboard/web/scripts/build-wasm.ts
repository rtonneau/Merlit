// `npm run build:wasm`: the Mobile Dashboard's read core (crates/wasm) to WebAssembly, into
// src/generated/wasm/ (git-ignored):
//
//   literarthur_wasm.js / .d.ts          the JS glue and the types (the core's tsify DTOs + `Core`)
//   literarthur_wasm_bg.wasm (+ .d.ts)   the module; the mobile build copies it to dist-mobile/core.wasm
//
// Steps: check the toolchain (the wasm32-unknown-unknown target, and a wasm-bindgen CLI of exactly
// the version crates/wasm/Cargo.toml pins for the crate), `cargo build --locked` with the
// `wasm-release` profile, then `wasm-bindgen --target web --omit-default-module-path` (no
// `import.meta.url` in the glue: it is bundled into the classic service worker script, which
// gives the module explicitly). Prints the module's raw and gzip sizes.
//
// Run by `npm run build:mobile` before the Vite build, and once by hand after a clone or a change
// under crates/ before `npm run typecheck`, `npm run lint` or `npm test` (they read the glue).

import { spawnSync } from 'node:child_process';
import type { SpawnSyncReturns } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, rmSync, statSync } from 'node:fs';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { gzipSync } from 'node:zlib';

import { cliProblem, pinnedVersion, TARGET, targetProblem } from './wasm-toolchain.js';

const PROFILE = 'wasm-release';
const CRATE = 'literarthur-wasm';
const OUT_NAME = 'literarthur_wasm';

const web = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const root = resolve(web, '../..');
const outDir = join(web, 'src/generated/wasm');

class BuildError extends Error {}

/** Run a program from the repository root; null when it cannot be started (not installed). */
function run(cmd: string, args: string[], inherit = false): SpawnSyncReturns<string> | null {
  const r = spawnSync(cmd, args, { cwd: root, encoding: 'utf8', stdio: inherit ? 'inherit' : 'pipe' });
  return r.error ? null : r;
}

/** What a tool printed on stdout, or null when it could not be run or failed. */
function output(cmd: string, args: string[]): string | null {
  const r = run(cmd, args);
  return r === null || r.status !== 0 ? null : r.stdout;
}

/** The pinned wasm-bindgen version, once the target and the CLI are checked against it. */
function checkToolchain(): string {
  const pinned = pinnedVersion(readFileSync(join(root, 'crates/wasm/Cargo.toml'), 'utf8'));
  if (pinned === null) throw new BuildError('crates/wasm/Cargo.toml must pin the crate exactly: wasm-bindgen = "=X.Y.Z"');
  const sysroot = output('rustc', ['--print', 'sysroot'])?.trim() ?? null;
  const problem =
    targetProblem(sysroot, sysroot !== null && existsSync(join(sysroot, 'lib', 'rustlib', TARGET))) ??
    cliProblem(pinned, output('wasm-bindgen', ['--version']));
  if (problem !== null) throw new BuildError(problem);
  return pinned;
}

/** Cargo's target directory (CARGO_TARGET_DIR or the workspace's `target/`). */
function targetDir(): string {
  const r = run('cargo', ['metadata', '--format-version', '1', '--no-deps']);
  if (r === null || r.status !== 0) throw new BuildError(`cargo metadata failed: ${r?.stderr ?? 'cargo not found'}`);
  return (JSON.parse(r.stdout) as { target_directory: string }).target_directory;
}

function build(): void {
  const pinned = checkToolchain();
  const cargo = run('cargo', ['build', '--locked', '-p', CRATE, '--target', TARGET, '--profile', PROFILE], true);
  if (cargo === null || cargo.status !== 0) throw new BuildError(`cargo build -p ${CRATE} failed`);
  const input = join(targetDir(), TARGET, PROFILE, `${OUT_NAME}.wasm`);
  rmSync(outDir, { recursive: true, force: true });
  mkdirSync(outDir, { recursive: true });
  const args = ['--target', 'web', '--omit-default-module-path', '--out-dir', outDir, '--out-name', OUT_NAME, input];
  const bindgen = run('wasm-bindgen', args, true);
  if (bindgen === null || bindgen.status !== 0) throw new BuildError('wasm-bindgen failed');
  const wasm = join(outDir, `${OUT_NAME}_bg.wasm`);
  const raw = statSync(wasm).size;
  const gzip = gzipSync(readFileSync(wasm)).length;
  console.log(`build:wasm: ${relative(web, wasm)} ${kb(raw)} (gzip ${kb(gzip)}), wasm-bindgen ${pinned}`);
}

const kb = (n: number): string => `${(n / 1024).toFixed(1)} KiB`;

try {
  build();
} catch (e) {
  if (!(e instanceof BuildError)) throw e;
  console.error(`build:wasm: error: ${e.message}`);
  process.exit(1);
}
