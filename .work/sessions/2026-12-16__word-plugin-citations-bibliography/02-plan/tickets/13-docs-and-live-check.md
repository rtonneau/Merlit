# Ticket 13: docs-and-live-check

**Acceptance Criteria:**
- [ ] README, `docs/INSTALL.md` and `dashboard/README.md` describe the References view, the Word pane, its set-up and removal, and what Word's "cannot load" message means
- [ ] The documentation says to run `merlit word disable` before uninstalling Merlit
- [ ] AGENTS.md lists the new crates, and the Data root template names `references.bib` and `styles/`
- [ ] Live over HTTPS on the user's Word: enable, insert, footnote, Update, style change, EndNote conversion, Open in Merlit, sign out and in, disable; then no certificate, key, registration or sign-in start is left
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
All pass, and each step of the live check is reported with its result.

**Notes:**

The live check needs the user at the machine: Windows asks to confirm the certificate, once to add and once to remove it. Ask when they are there; until then this ticket stays open and the pull request is not finished. If Word refuses the certificate, stop and ask the user about plain HTTP, which is proven (ADR 0023). The changelog entry is a fragment in `.work/changelog/`, which `/gps finish` prepares; `/gps release` merges it into `CHANGELOG.md`.
