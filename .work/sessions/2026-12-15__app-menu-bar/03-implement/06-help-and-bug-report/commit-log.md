# Ticket 06: help-and-bug-report

**Status:** ✅ Done

## Local Test Result

`cargo test -p merlit-app help`: 4 passed. `cargo test -p merlit-app`: 41 passed. `cargo clippy -p merlit-app --all-targets`: no warning in merlit-app (two existing warnings in merlit-cli and merlit-dashboard). Changed files checked: UTF-8, LF.

## Review Notes

- Base: 63fa07e013836a3001913ba71d57158a3feb8e4d; tree clean but for gps's own session files. Recovery passes used: 0.

- Help menu: Documentation, Report a bug, About Merlit (window-handled commands in the table). On macOS About is in the Merlit menu (cfg in MENUS and `install`; not compiled here, written from the muda API already used there). The menu test adds About for macOS.
- Report a bug opens `<repo>/issues/new?template=bug_report.yml&version=..&os=..`, percent-encoded, through `links::open_in_browser`. The OS value is `Windows x86_64` style. The label `bug` comes from the form.
- `bug_report.yml`: three required textareas (what happened, expected, steps), a public-report warning, `version` and `os` inputs; a test checks label, warning and field ids.
- About: async rfd dialog (does not block the loop; a second start still comes forward) with version and build (`merlit_cli::VERSION`), licence and repository from Cargo metadata.
- Documentation opens the README on GitHub. README gained a short Help paragraph.
- Gap: the form only works once it is on the default branch; the open window and dialog were not checked here.

- Parent acceptance, no correction: diff read in full; the URL test compares the whole address. Seen in the App window: the Help menu and the About box; Exit still works after it. The GitHub page was not opened: the form exists there only once merged. No separate reviewer needed.

## Blockers / Challenges

None

## Commits

- 1db240d feat(app): add the Help menu with a bug report form (ticket 06)

## Time Spent

2m (ticket-start.js to ticket-complete.js)
