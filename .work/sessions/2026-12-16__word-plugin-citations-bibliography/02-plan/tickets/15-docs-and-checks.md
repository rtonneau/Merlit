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

Runs `tools/word-live-check.ps1` once more over all its steps, under the plan's rule for live checks. The HTTPS check is not part of this ticket: it needs two clicks by the user on Windows prompts, so it is done before merging. The changelog entry is a fragment in `.work/changelog/`, which `/gps finish` prepares; `/gps release` merges it into `CHANGELOG.md`.
