# Ticket 03: ci-fast-pr-nightly-macos

**Model:** heavy
**Effort:** high

**Acceptance Criteria:**
- [ ] `.github/workflows/ci.yml`, on pull_request and push to main: one windows-latest job, `npm ci && npm run build && npm test` in dashboard/web, then `cargo test --workspace --locked`, with Rust and npm caches; not a required check (no branch protection change).
- [ ] `.github/workflows/full.yml`, on a nightly schedule, `workflow_dispatch`, and push of `v*` tags: the same steps on windows-latest and macos-latest.
- [ ] Neither workflow downloads models or touches the keychain: they set the existing fake/seam switches (semantic `fake` feature or the env vars the tests honour), named in the files.
- [ ] Code that assumed Windows (config/state dir defaults, keyring, spawn, paths) works on macOS behind `cfg` where needed; Windows behaviour unchanged.
- [ ] Both workflows pass on the session branch.

**Files to Touch:**
- `.github/workflows/ci.yml`
- `.github/workflows/full.yml`
- `crates/cli/src/dataroot.rs`
- `crates/cli/src/spawn.rs`

**Verification Step:**

Run:
```bash
git push -u origin feat/installer-cargo-dist && gh run watch $(gh run list --branch feat/installer-cargo-dist --workflow full.yml --limit 1 --json databaseId -q '.[0].databaseId') --exit-status
```

Expected:
The full workflow's Windows and macOS jobs succeed (and the PR job once the PR opens).

**Notes:**

The user chose a fast PR check plus a nightly macOS run, so daily PRs wait ~5 min on one Windows job only. `workflow_dispatch` only works once the file is on main, so for the session branch add a temporary `push: branches: [feat/installer-cargo-dist]` trigger to full.yml and remove it before finish. Files beyond the workflows are likely candidates; change only what fails.
