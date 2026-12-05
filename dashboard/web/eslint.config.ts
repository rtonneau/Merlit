import { readdirSync, readFileSync } from 'node:fs';
import { join, relative, sep } from 'node:path';
import js from '@eslint/js';
import { defineConfig } from 'eslint/config';
import type { Linter } from 'eslint';
import svelte from 'eslint-plugin-svelte';
import svelteParser from 'svelte-eslint-parser';
import tseslint from 'typescript-eslint';

// Svelte components that already use <script lang="ts"> get the strict type-checked rules.
// Components still in plain JS only get the Svelte plugin's rules (they join the strict
// set as they become TypeScript), minus the rules that flag existing, untouched code.
const SCRIPT_TAG = /<script[^>]*>/g;
const LANG_TS = /lang\s*=\s*["']ts["']/;

function hasTsScript(source: string): boolean {
  for (const m of source.matchAll(SCRIPT_TAG)) {
    if (LANG_TS.test(m[0])) return true;
  }
  return false;
}

function tsSvelteFiles(dir: string): string[] {
  const out: string[] = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) out.push(...tsSvelteFiles(path));
    else if (entry.name.endsWith('.svelte') && hasTsScript(readFileSync(path, 'utf8'))) {
      out.push(relative(import.meta.dirname, path).split(sep).join('/'));
    }
  }
  return out;
}

const tsSvelte = tsSvelteFiles(join(import.meta.dirname, 'src'));
const tsSvelteRules: Linter.RulesRecord = {
  // TypeScript (svelte-check) already finds undefined names, and knows the browser globals.
  'no-undef': 'off',
  '@typescript-eslint/no-explicit-any': 'error',
  'svelte/require-each-key': 'error',
  'svelte/prefer-svelte-reactivity': 'error',
  'svelte/no-at-html-tags': 'error',
};
const strict = [js.configs.recommended, ...tseslint.configs.strictTypeChecked];

export default defineConfig(
  { ignores: ['dist/**', 'node_modules/**', 'public/**', 'public-mobile/**'] },
  svelte.configs['flat/recommended'],
  {
    // Existing JS components: these rules flag current code and are enforced once converted.
    files: ['**/*.svelte'],
    rules: {
      'svelte/require-each-key': 'off',
      'svelte/prefer-svelte-reactivity': 'off',
      'svelte/no-at-html-tags': 'off',
    },
  },
  {
    files: ['**/*.ts'],
    extends: strict,
    languageOptions: { parserOptions: { projectService: true, tsconfigRootDir: import.meta.dirname } },
    rules: { '@typescript-eslint/no-explicit-any': 'error' },
  },
  ...(tsSvelte.length > 0
    ? [
        {
          files: tsSvelte,
          extends: strict,
          languageOptions: {
            parser: svelteParser,
            parserOptions: {
              projectService: true,
              extraFileExtensions: ['.svelte'],
              parser: tseslint.parser,
              tsconfigRootDir: import.meta.dirname,
            },
          },
          rules: tsSvelteRules,
        },
      ]
    : []),
);
