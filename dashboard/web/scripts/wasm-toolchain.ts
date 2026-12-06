// The toolchain checks of `npm run build:wasm` (build-wasm.ts), as pure functions over what the
// tools printed, so test/build-wasm.test.ts checks every message without the tools installed.
// Each returns the problem to print, or null when that part of the toolchain is fine.

export const TARGET = 'wasm32-unknown-unknown';

/** The exact wasm-bindgen version crates/wasm/Cargo.toml pins (`wasm-bindgen = "=X.Y.Z"`), or null. */
export function pinnedVersion(manifest: string): string | null {
  return /^wasm-bindgen\s*=\s*"=(\d+\.\d+\.\d+)"/m.exec(manifest)?.[1] ?? null;
}

/** The command that installs the CLI matching the crate. */
export const installCli = (pinned: string): string => `cargo install wasm-bindgen-cli --version ${pinned} --locked`;

/**
 * The wasm-bindgen CLI against the pinned crate version: `versionOutput` is what
 * `wasm-bindgen --version` printed, null when it could not be run.
 */
export function cliProblem(pinned: string, versionOutput: string | null): string | null {
  if (versionOutput === null) return `the wasm-bindgen CLI is not installed: ${installCli(pinned)}`;
  const found = /^wasm-bindgen (\d+\.\d+\.\d+)/m.exec(versionOutput)?.[1];
  if (found === pinned) return null;
  const what = found ?? `'${versionOutput.trim()}'`;
  return `the wasm-bindgen CLI is ${what}, but crates/wasm/Cargo.toml pins the crate at ${pinned} (they must be the same version): ${installCli(pinned)}`;
}

/**
 * The wasm32 target: `sysroot` is what `rustc --print sysroot` printed (null: rustc could not be
 * run), `hasTarget` whether `<sysroot>/lib/rustlib/wasm32-unknown-unknown` exists.
 */
export function targetProblem(sysroot: string | null, hasTarget: boolean): string | null {
  if (sysroot === null) return `rustc is not installed: install Rust (https://rustup.rs), then rustup target add ${TARGET}`;
  return hasTarget ? null : `the Rust target ${TARGET} is not installed for this toolchain: rustup target add ${TARGET}`;
}
