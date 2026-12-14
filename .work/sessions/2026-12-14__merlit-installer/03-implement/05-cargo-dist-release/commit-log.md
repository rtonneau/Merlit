# Ticket 05: cargo-dist-release

**Status:** ✅ Done

## Local Test Result

Command (the ticket's, with `--target` added: dist refuses to cross-compile to macOS from Windows, so a plain `--artifacts=local` fails on the aarch64-apple-darwin target):

```bash
dist plan && dist build --artifacts=local --target x86_64-pc-windows-msvc && grep -n "npm run build" .github/workflows/release.yml .github/build-setup.yml
```

- `dist plan` (cargo-dist 0.34.0): announcing v0.5.0, merlit 0.5.0 -> `merlit-installer.sh`, `merlit-installer.ps1`, `merlit-aarch64-apple-darwin.tar.xz`, `merlit-x86_64-apple-darwin.tar.xz`, `merlit-x86_64-pc-windows-msvc.zip`, `merlit-x86_64-pc-windows-msvc.msi` (+ checksums, source.tar.gz). CI matrix: macos-15 (aarch64), macos-15-intel (x86_64), windows-2022 (x86_64 msvc).
- `dist build --artifacts=local --target x86_64-pc-windows-msvc`: `Finished dist profile [optimized] in 3m 01s`; wrote `target/distrib/merlit-x86_64-pc-windows-msvc.zip` (CHANGELOG.md, LICENSE, merlit.exe 37 MB, README.md); `merlit.exe --version` from it prints `merlit 0.5.0`. The MSI step then failed locally: `WiX returned an error ... candle could not be found in the PATH` (WiX v3 is not installed on this machine; the windows-2022 runner has it). So the chain stopped before the grep (exit 127).
- Run separately: the grep finds `release.yml:137: run: "cd dashboard/web && npm ci && npm run build"` and `build-setup.yml:12`; `dist build --artifacts=global` writes `merlit-installer.sh`/`.ps1` (exit 0; URLs point at github.com/rtonneau/Merlit/releases/download/v0.5.0); `dist generate --check` exit 0 (release.yml and main.wxs are up to date).
- Evidence: `.scratch/tests/2026-12-14__merlit-installer/evidence/05-verification.log` and `05-verification-extra.log`.

## Review Notes

- `dist-workspace.toml`: installers shell, powershell, msi; targets aarch64-apple-darwin, x86_64-apple-darwin, x86_64-pc-windows-msvc (dist init --yes had added two Linux targets; removed); hosting github; `install-updater = false`; `github-build-setup = "../build-setup.yml"`; install-path CARGO_HOME (dist default).
- Only `merlit` is released: it is `publish = false`, which dist skips by default, so `crates/merlit/Cargo.toml` sets `[package.metadata.dist] dist = true`; the other members are libraries (no binaries), so dist ignores them. The plan lists merlit only.
- `crates/merlit/Cargo.toml` also gets `authors` (dist needs it for the MSI Manufacturer) and the `[package.metadata.wix]` GUIDs dist wrote; `crates/merlit/wix/main.wxs` is dist's generated file (normalized to LF per .gitattributes; `dist plan`/`generate --check` accept it).
- `release.yml` is dist's generated output. The web front end is built in each build-local-artifacts job (Node 22 + `npm ci && npm run build`) before `dist build`. dist drops `working-directory` from build-setup steps (and requires a `name` on each step), hence the `cd dashboard/web &&` in the command.
- Root `Cargo.toml`: dist added `[profile.dist]` (inherits release, lto thin). Not in Files to Touch, but dist needs it.
- `docs/INSTALL.md`: one-line installers (Windows PowerShell, macOS shell), pre-release URL form, MSI with the SmartScreen "More info / Run anyway" note, Gatekeeper note (xattr / Open Anyway), `merlit doctor`, Data root, Claude Code setup, API keys (Mistral env/keyring, `merlit apikeys set openalex|crossref`), `merlit self-update` (ticket 06), uninstall, build from source. No personal paths or e-mail. README Install section now leads with the installers and links docs/INSTALL.md; the source build moved under "Build from source".
- Changelog fragment: one entry for the installers.
- Note for review: dist's release.yml also runs its `plan` job (ubuntu, a few seconds) on every pull request (dist's default `pr-run-mode = "plan"`); it checks the release config stays valid and builds nothing. ci.yml and full.yml are untouched.

## Blockers / Challenges

- `dist build --artifacts=local` without `--target` fails on Windows (no cross-compile to macOS); used the host target.
- The local MSI build needs WiX v3 (`candle.exe`), which is not installed here; installing it was not in the approved actions, so the MSI was not built locally. The zip archive was built; the MSI is built on the windows-2022 runner, which ships WiX 3.14. Confirm on the `v0.5.0-rc.1` tag.
- dist 0.34 build-setup quirks: each step needs `name`, and `working-directory` is dropped (worked around with `cd`).

## Commits

- e16be3d build: cargo-dist installers and release workflow, install guide (ticket 05)

## Time Spent

9m (ticket-start.js to ticket-complete.js)
