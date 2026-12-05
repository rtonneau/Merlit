// Tests of the toolchain checks of `npm run build:wasm` (scripts/wasm-toolchain.ts): the version
// pin read from crates/wasm/Cargo.toml, and the message for each missing or mismatched tool.

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { test } from 'vitest';

import { cliProblem, pinnedVersion, targetProblem } from '../scripts/wasm-toolchain.js';

const here = dirname(fileURLToPath(import.meta.url));
const manifest = readFileSync(join(here, '..', '..', '..', 'crates', 'wasm', 'Cargo.toml'), 'utf8');
const lock = readFileSync(join(here, '..', '..', '..', 'Cargo.lock'), 'utf8');

test('crates/wasm pins wasm-bindgen exactly, and Cargo.lock resolves that version', () => {
  const pinned = pinnedVersion(manifest);
  assert.match(pinned ?? '', /^\d+\.\d+\.\d+$/);
  assert.match(lock, new RegExp(`name = "wasm-bindgen"\\r?\\nversion = "${(pinned ?? '').replace(/\./g, '\\.')}"`));
  assert.equal(pinnedVersion('wasm-bindgen = "0.2.130"\n'), null, 'a caret requirement is not a pin');
});

test('a CLI of the pinned version passes; another version or none fails with the install command', () => {
  assert.equal(cliProblem('0.2.130', 'wasm-bindgen 0.2.130\n'), null);
  const install = 'cargo install wasm-bindgen-cli --version 0.2.130 --locked';
  const older = cliProblem('0.2.130', 'wasm-bindgen 0.2.129\n');
  assert.ok(older?.includes('is 0.2.129') && older.includes('pins the crate at 0.2.130') && older.endsWith(install), older ?? '');
  assert.ok(cliProblem('0.2.130', null)?.includes('not installed'));
  assert.ok(cliProblem('0.2.130', null)?.endsWith(install));
  assert.ok(cliProblem('0.2.130', 'something else')?.includes("'something else'"));
});

test('a missing rustc or wasm32 target says how to install it', () => {
  assert.equal(targetProblem('/rust', true), null);
  assert.ok(targetProblem('/rust', false)?.endsWith('rustup target add wasm32-unknown-unknown'));
  assert.ok(targetProblem(null, false)?.includes('https://rustup.rs'));
});

test('build:mobile builds the wasm first', () => {
  const pkg = JSON.parse(readFileSync(join(here, '..', 'package.json'), 'utf8')) as { scripts: Record<string, string> };
  assert.match(pkg.scripts['build:mobile'], /^npm run build:wasm && /);
});
