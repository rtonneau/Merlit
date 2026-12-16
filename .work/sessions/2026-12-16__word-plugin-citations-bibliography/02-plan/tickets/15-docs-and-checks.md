# Ticket 15: docs-and-checks

**Acceptance Criteria:**
- [ ] README, `docs/INSTALL.md` and `dashboard/README.md` describe the References view, the Word pane, its set-up and removal, and what Word's "cannot load" message means
- [ ] `docs/INSTALL.md` says to run `merlit word disable` before uninstalling Merlit, and has a short "Check the Word pane" list: enable, insert, footnote, Update, style change, EndNote conversion, Open in Merlit, sign out and in, disable
- [ ] AGENTS.md lists the new crates and `tools/word-live-check.ps1`, and the Data root template names `references.bib` and `styles/`
- [ ] Review Notes hold the list "Check before merging": the HTTPS check on the user's Word, one real EndNote document, and every live check that did not run
- [ ] The full test suite passes

**Files to Touch:**
- `README.md`
- `docs/INSTALL.md`
- `dashboard/README.md`
- `AGENTS.md`
- `templates/data-root/AGENTS.md`

**Verification Step:**

Run:
```bash
cargo test --workspace --locked && cd dashboard/web && npm run build && npm test && npm run typecheck && npm run lint
```

Expected:
All pass.

**Notes:**

Runs `tools/word-live-check.ps1` once more over all its steps, under the rule below. The HTTPS check is not part of this ticket: it needs two clicks by the user on Windows prompts, so it is done before merging. The changelog entry is a fragment in `.work/changelog/`, which `/gps finish` prepares; `/gps release` merges it into `CHANGELOG.md`.

**Running without the user:** this run is unattended (`02-plan/plan.md`, "Running without stops"). Never wait for an answer or a click. For a choice left open, follow `01-grill/resume.md` and the specs, else take the simplest option that keeps the user's data safe, and write it in Review Notes. Stop only for a permission denial, a danger to the user's real files, or a needed change to the agreed specs. Never report failing work as done.

Live check in Word: only when Word is not already running and the desktop is reachable, with a time limit, always cleaning up. If it cannot run, write "not run" and the reason in Review Notes and go on. A defect of the feature that it shows is fixed before the ticket is done.
