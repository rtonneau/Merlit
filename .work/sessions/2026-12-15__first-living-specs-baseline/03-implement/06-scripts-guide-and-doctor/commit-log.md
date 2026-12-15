# Ticket 06: scripts-guide-and-doctor

**Status:** ✅ Done

## Local Test Result

`cargo test -p merlit --test doctor && cargo test -p merlit-cli doctor` (CARGO_INCREMENTAL=0, CARGO_PROFILE_DEV_DEBUG=0): 2 passed, 2 passed.
`pwsh -NoProfile -File dashboard/test-install-scripts.ps1` (new; stub npm/cargo/merlit first on PATH, checked before running; never -StopRunning): 11 passed, 0 failed. Cases: install asks once; -Data passes the folder; unusable -Data fails and says merlit stays installed; -SkipSetup; merlit not on PATH warns and skips; cargo missing stops; update asks once then refreshes; update -Data; -SkipData skips both; cancel with no library says the refresh was skipped; update -Data unusable fails with no refresh.

## Review Notes

- Base: 641a4e4ce03cfc1a6e3b979e4460b74f440c15d0. Pre-existing changes: gps session files only (owned by the parent). Recovery passes used: 0.

All five criteria checked: install.ps1 runs `merlit setup` (new -Data, -SkipSetup) before -Run; update.ps1 passes -Data and -SkipSetup:$SkipData to install.ps1 so only install asks, and warns "Template refresh skipped" when data update fails; doctor fix lines read `merlit setup`; INSTALL.md (new section 2, renumbered), README.md, dashboard/README.md and CHANGELOG updated. Spec delta for the living installation spec is in .scratch/installation-delta.md (install and update requirements, three new install scenarios). Scenario comments in the test script: Program that is not on PATH is warned about, Missing tool stops the script, Templates are refreshed, Failed refresh only warns. update.ps1 cases are skipped (not stopped) when a real merlit process runs.

Parent acceptance: read the whole diff and the test script; ran it again after three small edits (a comma in README.md, a warning in update.ps1 that claimed a cause it did not know, scenario comments): 11 passed. The installed `merlit` was not touched. The spec change is applied with `spec.js amend installation`, and the ticket's criteria now name its scenarios. Not proved by a test, kept as they were and read in the code: Pull before and start after, Running merlit refuses the update, Running merlit is stopped on request, Summary compares the builds. No independent review: no security, migration or public API change, and the verification was seen passing (review rule: risk).

## Blockers / Challenges

None. The test script did not exist (the ticket said to touch it), so it was created; stubs are .cmd files, so it is Windows-only like the scripts.

## Commits

- 54c5c28 feat: the install scripts ask for the library folder (ticket 06)

## Time Spent

4m (ticket-start.js to ticket-complete.js)
