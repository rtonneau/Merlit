# Ticket 06: self-update

**Status:** ✅ Done

## Local Test Result

`cargo test -p merlit --test self_update` : 1 passed. `cargo run -p merlit -- self-update --check` printed the no-receipt hint (rerun the installer, Releases link), exit 0 (evidence: .scratch/tests/2026-12-14__merlit-installer/evidence/06-self-update-check.txt). `cargo test --workspace` (TMP/TEMP under .scratch/tmp on D:): all ok, 0 failed. `dist generate --check`: rc 0.

## Review Notes

- AC1: `self_update.rs` uses axoupdater 0.10 (features github_releases, blocking): load_receipt, is_update_needed_sync for `--check`, run_sync otherwise.
- AC2: no receipt, or a receipt for another copy of the executable (e.g. cargo install next to a script install), prints the hint and exits 0. Real errors (network) exit 1.
- AC3: tests/self_update.rs sets `AXOUPDATER_CONFIG_PATH` (axoupdater's receipt-location seam; receipt is `<dir>/merlit-receipt.json`) to an empty temp dir; no network is reached.
- AC4: docs/INSTALL.md Update section and the changelog fragment updated.
- MSI question: cargo-dist writes install receipts only from the shell and PowerShell installers; the MSI does not write one (to my knowledge of cargo-dist, not verified on a built MSI), so MSI installs take the hint path.

## Blockers / Challenges

None

## Commits

- c583769 feat: merlit self-update via axoupdater (ticket 06)

## Time Spent

7m (ticket-start.js to ticket-complete.js)
