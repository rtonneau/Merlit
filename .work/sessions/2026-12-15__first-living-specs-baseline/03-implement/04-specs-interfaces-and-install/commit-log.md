# Ticket 04: specs-interfaces-and-install

**Status:** ✅ Done

## Local Test Result

Payload: `.scratch/spec-baseline-04.md` (the parent runs `spec.js baseline`). The two `spec.js` calls of the Verification Step are replaced, per the addendum, by `validate-04.js` (ticket 01's `validate.js` pointed at the payload) and `untraced-all.js` (the same tally over the 13 committed specs and the payload). Scripts in `.scratch/tests/2026-12-15__first-living-specs-baseline/`, output in its `evidence/`.

- `node .../validate-04.js` (validate-04.txt): agent-link 7 requirements, 36 scenarios, traced 36; dashboard 14, 78, traced 59; installation 7, 31, traced 7; all valid, no MISNAMED comment.
- `node .../untraced-all.js` (untraced-all-04.txt): 16 capabilities, 478 of 527 scenarios traced, 0 misnamed.
- `cargo test --workspace --no-fail-fast` (cargo-test-04.txt): exit 0; 1170 passed, 0 failed, 4 ignored.
- `cd dashboard/web && npm ci && npm run build && npm test` (web-04.txt): pass, 7 test files, 105 tests. `npm run typecheck` (extra): 0 errors. `npm run lint` (extra, not in the Verification Step): 1 error, in a file this ticket does not touch (see Review Notes).
- `git diff -- crates dashboard`: 179 added lines in 23 files, every one a `// scenario:` comment; no line removed, no product code, no new test.

## Review Notes

- Base: f632e015fef9a338ee64299d9762a089326bc096. Pre-existing changes: gps session files only (owned by the parent). Recovery passes used: 0.

Checked against the Acceptance Criteria: the three specs were read against the code (link.rs, confirm.rs, mcp/, the Dashboard's handlers and every view of the front end, doctor.rs, self_update.rs, main.wxs, dist-workspace.toml, install.ps1, update.ps1) and their tests. Nothing in `.work/specs/` was created. The dashboard spec was searched for Svelte, HTTP, port, URL, browser, tab, server, header, pane, panel, column, route: none. The installation spec says nothing about asking for the library folder, and says only that `doctor` gives "a fix" for a missing Data root, not which. Agent-link has 36 scenarios, one over the 15 to 35 aim. Most Dashboard traces point at the server's tests: they prove the data and the refusal, not that a screen draws it; the purely visual scenarios are untraced.

Untraced scenarios, all 16 capabilities (49 of 527):
- dashboard (19): Filters combine; List can be sorted; Result opens its paper at the page; Tag or author filters the Library; Text and PDF move together; Paper's folder opens; Decided issue offers its next steps; Cost is shown before converting; Author list leads to the papers; Fetched details are reviewed first; Theme is applied; Removing a PDF asks first; Removing a tag shows its cards first; Removing an author entry, a key or the e-mail asks first; Live Ingest run refuses a Batch; Waiting work is counted; Untouched fields follow the base; Refused save keeps what was typed; Saves are applied one after the other.
- installation (24): Release offers the installers; Windows one-line install; macOS one-line install; Pre-release is asked for by its tag; MSI install with the defaults; PATH can be left out; Newer MSI replaces the older; Older MSI is refused; Uninstall keeps the base; Folder that is no Data root fails; Missing claude or state folder only warns; Newer release is installed; Check installs nothing; Newest copy stays; Failed update says why; Source install; Missing tool stops the script; Program that is not on PATH is warned about; Pull before and start after; Running merlit refuses the update; Running merlit is stopped on request; Templates are refreshed; Failed refresh only warns; Summary compares the builds. These were read in the code and scripts, never run: no installer or script was executed.
- draft-review (4): Only proposals are inserted; Verification needs the page; One issue for each mismatch; Report is written and checked.
- ingest-runs (1): Another desktop holding the Data root lock refuses it.
- paper-conversion (1): Oversized or non-PDF file is refused.
- none in agent-link, authors, base-check, data-root, external-services, figure-digitisation, generated-files, issues-and-rulings, records, search, task-batches.

Left out of the specs because it exists only since the Dashboard is a web app: the Host / Origin guard (tests `host_and_origin_must_be_this_dashboard`, `the_new_post_routes_keep_the_host_and_origin_guard`, `the_host_and_origin_guard_covers_every_link_route`); listening on 127.0.0.1 only, `--port` and `MERLIT_DASHBOARD_URL` with its accepted forms; the agent header; the limit of 4 live channels, their release, retry and focus reports; the reconnect and status polling of `link.ts`; the vendored pdf.js and its serving; the 200 MB upload limit; file names refused in asset and PDF addresses (kept only as "no file outside the paper is ever shown"); the generated API types.

Gaps seen in today's behaviour (described or left out, not fixed; for the native app to decide):
- Unsaved input is protected from the agent and from reloads only. When the user leaves a view, closes a paper or picks another issue, a typed card edit, ruling or setting is dropped without a warning. The spec therefore promises only that loading the base again and a refused save keep the input.
- Start, Convert, Accept all and Reject all have no confirmation, although Reject drops the work of a batch. "Removals ask first" lists only what asks today.
- Rulings, Mark done, figure imports, settings and the accept of Change sets are not refused while an Ingest run is live; only card, tag and author edits are.
- Two edits of the same field: the last save wins. Only the order of saves, and fields the user did not edit, are protected.

Disagreements between docs or texts and the code (none fixed):
- The text the agent gets when no Dashboard runs (`start_hint`, mcp/http.rs) says `cd dashboard` then `cargo run -- --data ...`; `dashboard/` is a library since ADR 0020, so that command cannot run. It also names only the checkout, never `merlit dashboard`, which is all an MSI or one-line install has. A test asserts the present words.
- The refusal of another build (`CLI_INSTALL_HINT`, dashboard/src/tasks.rs) likewise names only `install.ps1` and `cargo install`.
- `doctor` advises `merlit data init <path>, then merlit settings set-data <path>`; `data init` already writes `data_root` in the User config (README, INSTALL.md, data.rs), so the second command is not needed.
- dashboard/README.md says a machine with no vectors is refused in the Semantic view; the code refuses only a base of more than 25 papers and builds a smaller one at once.
- dashboard/README.md lists the refusals of Start without the Data root lock, which the code checks too.
- dashboard/README.md (Machine settings, External services) and the Settings view call `env/<MACHINE>/settings.toml` tracked (ADR 0002, 0005, 0006); it is in the Data root, outside git (ADR 0016).
- Glossary: Dashboard link and Confirm request match the code; Task ("producing one commit"), Ingest run (status file under `.scratch/dashboard/`, "main checkout"), Tag list and Author details ("tracked", repository root), Loose PDF ("gitignored"), Vector cache and Working project (under `.scratch/`) still describe the time before ADR 0016 and 0017.
- INSTALL.md says the MSI puts `merlit` on `PATH`; the wizard lets the user leave that out and choose the folder.
- CHANGELOG.md, Unreleased, does not mention the MSI, the one-line installers, `doctor` or `self-update`.
- `npm run lint` fails on `dashboard/web/src/semantic/Semantic.svelte:80` (`require-await`), although AGENTS.md lists lint among the checks.

- Parent acceptance: read every spec and the diff (only `scenario:` comments added); `spec.js baseline` and `validate` pass. No independent review: no product code changed and the verification was seen passing (review rule: risk).

## Blockers / Challenges

None. No permission or sandbox denial. No installer, `install.ps1` or `update.ps1` was run, as instructed.

## Commits

- 3597029 test: link existing tests to the interface and installation specs (ticket 04)

## Time Spent

13m (ticket-start.js to ticket-complete.js)
