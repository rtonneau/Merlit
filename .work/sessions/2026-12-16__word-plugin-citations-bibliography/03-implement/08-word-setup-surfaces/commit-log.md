# Ticket 08: word-setup-surfaces

**Status:** ✅ Done

## Local Test Result

```bash
cargo test -p merlit-cli && cargo test -p merlit-dashboard && cargo test -p merlit --test doctor --test self_update && pwsh -NoProfile -File dashboard/test-install-scripts.ps1 && cd dashboard/web && npm run build && npm test && npm run typecheck && npm run lint
```

Exit 0, no Windows prompt: `merlit-cli` 152 pass, `merlit-dashboard` 245 (1 ignored: a helper process), `doctor` 5, `self_update` 3, install scripts 19, front end 183; build, typecheck and lint clean. Output: `.scratch/tests/2026-12-16__word-plugin-citations-bibliography/evidence/08-verify.log`.

Run with `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0`: with debug information `target` reached 9.0 GB once (over the 8 GB rule); the dev profile was cleaned and everything rebuilt, 4.8 GB at the end. Use both variables for the rerun.

Also run: `cargo test -p merlit --test word --test cli` (13 pass). The Settings card in a headless Chrome on the built front end with canned answers (hidden, off, on, close to its end, incomplete, changing, refused, done): the switch goes back after a refusal. After the tests the user's account has no `MerlitWord` Run value and no certificate named Merlit (read only).

Not run: the real enable, disable, `self-update`, `install.ps1` and `update.ps1`; the new `word stop` and `word start` on a real account; macOS and Linux.

## Review Notes

Base: `b13579ba86e689742271220352cf5b2a5bda9c1a`; no pre-existing changes but the gps session config. Corrections used: 0.

**By criterion**
- **Doctor:** three lines (certificate, add-in, service), each with `merlit word enable` as the fix, then the notes of `Status`. No line when nothing of the pane is on the account. When the account cannot be looked at, one warning, only if a certificate file is there.
- **Renewal:** new `Status::ends_soon`. The doctor, `merlit word status` and Settings say it with the date; Renew in Settings is `run(Action::Enable)`.
- **Settings switch:** `GET` and `PUT /api/settings/word`. The change runs on a blocking thread and goes on when the page leaves. A second one gets 409 (and the lock file of ticket 07 covers other processes). The page says that Windows asks, shows the change while it runs, also after a reload, and a close of the app asks first. Hidden when `available` is false.
- **Agents:** every route under `/api/settings` is closed to the Dashboard link, with two new rows in its table test. As for the other settings, this is not a barrier against a local program that leaves out the agent header.
- **Self-update:** `setup::during_update` stops the service only when a newer release exists, and starts it again also when the update failed. It never touches the certificate (the test's system panics if it does). When the service cannot be stopped, the update does not start.
- **Scripts:** new commands `merlit word stop` and `merlit word start`, called by `dashboard/word-service.ps1` (shared by both scripts). `start` does nothing unless the sign-in value of the pane is there. An older Merlit answers 2 (unknown command), which is ignored; a 1 stops the install with the reason. `update.ps1` stops the service before its check for running `merlit` processes, else it would always refuse.

**Choices to check**
- The service is down for the whole `cargo install`, compilation included.
- The cases of `update.ps1` were skipped when a real `merlit` ran. They now replace `Get-Process` and `Stop-Process`, so they always run and never see a real process.

**Limits**
- Ctrl+C during `merlit self-update` ends it before the service starts again; it then starts at the next sign-in, or with `merlit word start`.
- With an expired certificate the service does not come back after an update; the message names `merlit word enable`.
- A change of the manifest in a later version reaches Word only with the next `merlit word enable`.
- Updating with the MSI does not go through this code: not looked at.

**Beyond "Files to Touch":** `crates/cli/src/word/cert.rs`, `crates/merlit/src/main.rs`, `crates/merlit/tests/word.rs`, `dashboard/src/{lib,link,log}.rs`, `dashboard/word-service.ps1` (new). `CHANGELOG.md` and the docs are left to ticket 15.

**Independent review (round 1)**: no P0-P2. Three P3, all fixed by the parent: `word stop` says when a Merlit that does not answer holds the port; a process that may not look at the account still updates, and the scripts call merlit without `CARGO_MANIFEST_DIR`; closing the app also asks when the page was reopened during a change. Left: an installed debug build still refuses `word stop`, which blocks the source install with its reason.

**Acceptance (parent):** independent review without P0-P2, its P3 fixed by the parent and covered by tests; full verification run by the parent before them, the touched suites again after. No second review: the edits after it are a few lines the review itself named.

## Blockers / Challenges

None.

## Commits

- 67e4055 feat: Word pane in doctor, Settings and updates (ticket 08)

## Time Spent

28m (ticket-start.js to ticket-complete.js)
