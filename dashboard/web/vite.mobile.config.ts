// The Mobile Dashboard build (`npm run build:mobile`): the shared Svelte views in read-only mode,
// served at the root `/` of its host, into `dist-mobile/`:
//
//   index.html             mobile.html, renamed (the app's entry: src/mobile/main.ts)
//   assets/*               the hashed JS, CSS and the KaTeX fonts
//   manifest.webmanifest, icons/*, theme-init.js    copied from public-mobile/
//   core.wasm              the wasm read core (src/generated/wasm/literarthur_wasm_bg.wasm, from
//                          `npm run build:wasm`, which `build:mobile` runs first), under the fixed
//                          name shell.ts `CORE_WASM_FILE`: a shell file, loaded by the worker by
//                          that URL (src/mobile/worker/wasm.ts). Its raw and gzip sizes are printed.
//   sw.js                  the service worker, bundled into one classic script by a second build
//                          once the files above are written, with the list of those files
//                          (`__SHELL_FILES__`, src/mobile/worker/shell.ts `shellUrls`: `/` stands for
//                          index.html) and a hash of their contents (`__SHELL_VERSION__`)
//
// The desktop `public/` (the vendored pdf.js) is not used: the Mobile Dashboard shows no PDF.

import { createHash } from 'node:crypto';
import { readdirSync, readFileSync, renameSync, existsSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { gzipSync } from 'node:zlib';
import { build, defineConfig } from 'vite';
import type { Plugin } from 'vite';
import { svelte, vitePreprocess } from '@sveltejs/vite-plugin-svelte';
import tailwindcss from '@tailwindcss/vite';
import { CORE_WASM_FILE, shellUrls, WORKER_FILE } from './src/mobile/worker/shell.js';

const here = dirname(fileURLToPath(import.meta.url));
const OUT = 'dist-mobile';
const outDir = resolve(here, OUT);
const SW = WORKER_FILE;
const WASM = resolve(here, 'src/generated/wasm/literarthur_wasm_bg.wasm');

/** Every file under `dir`, as sorted paths relative to it with `/` separators. */
function walk(dir: string): string[] {
  const out: string[] = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) out.push(...walk(full).map((p) => `${entry.name}/${p}`));
    else out.push(entry.name);
  }
  return out.sort();
}

/** The shell's URLs (every built file but the worker; index.html as `/`) and a version that changes with any of their bytes. */
export function shellOf(dir: string): { urls: string[]; version: string } {
  const files = walk(dir).filter((p) => p !== SW);
  const hash = createHash('sha256');
  for (const p of files) {
    hash.update(p);
    hash.update('\0');
    hash.update(readFileSync(join(dir, p)));
    hash.update('\0');
  }
  return { urls: shellUrls(files), version: hash.digest('hex').slice(0, 16) };
}

const kb = (n: number): string => `${(n / 1024).toFixed(1)} KiB`;

/** The wasm read core into the output as `core.wasm`; the build fails when it was not built. */
function coreWasm(): Plugin {
  return {
    name: 'literarthur-core-wasm',
    apply: 'build',
    generateBundle() {
      if (!existsSync(WASM)) {
        this.error(`${WASM} is missing: run \`npm run build:wasm\` first (build:mobile runs it)`);
      }
      const source = readFileSync(WASM);
      this.emitFile({ type: 'asset', fileName: CORE_WASM_FILE, source });
      console.log(`${OUT}/${CORE_WASM_FILE}: ${kb(source.length)} (gzip ${kb(gzipSync(source).length)})`);
    },
  };
}

/** After the app is written: `mobile.html` -> `index.html`, then the service worker build. */
function mobileShell(): Plugin {
  return {
    name: 'literarthur-mobile-shell',
    apply: 'build',
    async closeBundle() {
      const html = join(outDir, 'mobile.html');
      if (existsSync(html)) renameSync(html, join(outDir, 'index.html'));
      const shell = shellOf(outDir);
      await build({
        configFile: false,
        root: here,
        logLevel: 'warn',
        publicDir: false,
        define: {
          __SHELL_FILES__: JSON.stringify(shell.urls),
          __SHELL_VERSION__: JSON.stringify(shell.version),
        },
        build: {
          outDir,
          emptyOutDir: false,
          copyPublicDir: false,
          lib: {
            entry: resolve(here, 'src/mobile/worker/sw.ts'),
            formats: ['iife'],
            name: 'literarthurServiceWorker',
            fileName: () => SW,
          },
        },
      });
      console.log(`${OUT}/${SW}: ${String(shell.urls.length)} shell files, version ${shell.version}`);
    },
  };
}

export default defineConfig({
  plugins: [tailwindcss(), svelte({ preprocess: vitePreprocess() }), coreWasm(), mobileShell()],
  define: {
    __READ_ONLY__: 'true',
  },
  publicDir: 'public-mobile',
  base: '/',
  build: {
    outDir: OUT,
    emptyOutDir: true,
    rolldownOptions: {
      input: resolve(here, 'mobile.html'),
    },
  },
  preview: {
    port: 4174,
  },
});
