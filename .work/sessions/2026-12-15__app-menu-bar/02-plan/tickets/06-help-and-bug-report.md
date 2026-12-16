# Ticket 06: help-and-bug-report

**Effort:** medium

**Acceptance Criteria:**
- [ ] Help has Documentation, Report a bug and About Merlit; on macOS About is in the Merlit menu.
- [ ] Report a bug opens `https://github.com/rtonneau/Merlit/issues/new` in the default browser with the bug form, the version and the operating system filled in, and nothing else (`desktop-app/Bug report opens on GitHub`).
- [ ] The bug form asks what happened, what was expected and the steps, warns that the report is public, and sets the label `bug`.
- [ ] About shows the version, the build, the licence and the repository address.

**Files to Touch:**
- `.github/ISSUE_TEMPLATE/bug_report.yml`
- `crates/app/src/help.rs`
- `crates/app/src/menu.rs`
- `crates/app/src/window.rs`
- `crates/app/src/lib.rs`
- `README.md`

**Verification Step:**

Run:
```bash
cargo test -p merlit-app help
```

Expected:
the tests pass: one compares the whole bug report URL for a given version and system, one checks that `bug_report.yml` has the label `bug`, the public warning and the field ids the URL fills, one checks the About text

**Notes:**

GitHub fills a form field from a query parameter named like the field's `id`. The form works only once it is on the default branch; until then GitHub shows its plain form. Open the address with `links::open_in_browser`, which takes http and https only, and percent-encode the values. The version is `merlit_cli::VERSION`.
