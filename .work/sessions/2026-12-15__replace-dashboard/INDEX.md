# Session Summary: replace-dashboard

**Session ID:** 2026-12-15__replace-dashboard
**Created:** 2026-12-15T16:21:30.249Z
**Finished:** 2026-12-15T18:12:24.245Z
**Status:** Complete

## Grill

- Resume: [01-grill/resume.md](01-grill/resume.md)

## Plan

- Plan: [02-plan/plan.md](02-plan/plan.md)

## Tickets

- ✅ 01 window-without-console — [ticket](02-plan/tickets/01-window-without-console.md) · [log](03-implement/01-window-without-console/commit-log.md)
- ✅ 02 window-behaviour — [ticket](02-plan/tickets/02-window-behaviour.md) · [log](03-implement/02-window-behaviour/commit-log.md)
- ✅ 03 one-window — [ticket](02-plan/tickets/03-one-window.md) · [log](03-implement/03-one-window/commit-log.md)
- ✅ 04 safe-close — [ticket](02-plan/tickets/04-safe-close.md) · [log](03-implement/04-safe-close/commit-log.md)
- ✅ 05 setup-icon — [ticket](02-plan/tickets/05-setup-icon.md) · [log](03-implement/05-setup-icon/commit-log.md)
- ✅ 06 msi-entry-and-docs — [ticket](02-plan/tickets/06-msi-entry-and-docs.md) · [log](03-implement/06-msi-entry-and-docs/commit-log.md)

## Spec changes

- desktop-app +5 ~0 -0 →0
- installation +1 ~0 -0 →0

## Changelog

- **Bump:** minor
- **Fragment:** [2026-12-15__replace-dashboard.md](../../changelog/2026-12-15__replace-dashboard.md) (merged into the CHANGELOG at release)

## Branch & PR

- **Branch:** `feat/standalone-app-window`
- **Base:** `main`
- **Pull request:** #5 (new): feat: open the Dashboard as a standalone app (merlit app) (feat/standalone-app-window → main) — https://github.com/rtonneau/Merlit/pull/5

## Shortcuts

- crates/app/src/close.rs:83 — on Windows the buttons are OK and Cancel; other labels need the version 6 common
- crates/cli/src/app_icon.rs:164 — a login shell that takes no `-l -c` (csh, tcsh) fails to start the app; upgrade when one is reported.

## Timeline

| When | Phase | Event | Details | Files |
|---|---|---|---|---|
| 2026-12-15 17:21 | grill | session_started |  | [01-grill/resume.md](01-grill/resume.md) |
| 2026-12-15 17:32 | plan-not-started | grill_written |  | [01-grill/resume.md](01-grill/resume.md), [01-grill/spec/desktop-app.md](01-grill/spec/desktop-app.md), [01-grill/spec/installation.md](01-grill/spec/installation.md) |
| 2026-12-15 17:32 | plan | plan_started |  | [02-plan/plan.md](02-plan/plan.md) |
| 2026-12-15 17:35 | plan | branch_created | branch: feat/standalone-app-window, base: main |  |
| 2026-12-15 17:35 | ship | plan_written | tickets: 6 | [02-plan/plan.md](02-plan/plan.md), [02-plan/tickets/01-window-without-console.md](02-plan/tickets/01-window-without-console.md), [02-plan/tickets/02-window-behaviour.md](02-plan/tickets/02-window-behaviour.md), [02-plan/tickets/03-one-window.md](02-plan/tickets/03-one-window.md), [02-plan/tickets/04-safe-close.md](02-plan/tickets/04-safe-close.md), [02-plan/tickets/05-setup-icon.md](02-plan/tickets/05-setup-icon.md), [02-plan/tickets/06-msi-entry-and-docs.md](02-plan/tickets/06-msi-entry-and-docs.md) |
| 2026-12-15 17:35 | ship | auto_started | target: finish, steps: ship → finish, shipMode: delegate |  |
| 2026-12-15 17:35 | ship | ticket_started | ticket: 01-window-without-console | [02-plan/tickets/01-window-without-console.md](02-plan/tickets/01-window-without-console.md), [03-implement/01-window-without-console/commit-log.md](03-implement/01-window-without-console/commit-log.md) |
| 2026-12-15 17:49 | ship | ticket_done | ticket: 01-window-without-console, commit: f144c8a | [03-implement/01-window-without-console/commit-log.md](03-implement/01-window-without-console/commit-log.md) |
| 2026-12-15 17:49 | ship | ticket_started | ticket: 02-window-behaviour | [02-plan/tickets/02-window-behaviour.md](02-plan/tickets/02-window-behaviour.md), [03-implement/02-window-behaviour/commit-log.md](03-implement/02-window-behaviour/commit-log.md) |
| 2026-12-15 18:01 | ship | ticket_done | ticket: 02-window-behaviour, commit: 04a9409 | [03-implement/02-window-behaviour/commit-log.md](03-implement/02-window-behaviour/commit-log.md) |
| 2026-12-15 18:01 | ship | ticket_started | ticket: 03-one-window | [02-plan/tickets/03-one-window.md](02-plan/tickets/03-one-window.md), [03-implement/03-one-window/commit-log.md](03-implement/03-one-window/commit-log.md) |
| 2026-12-15 18:17 | ship | ticket_done | ticket: 03-one-window, commit: 5bccaf0 | [03-implement/03-one-window/commit-log.md](03-implement/03-one-window/commit-log.md) |
| 2026-12-15 18:17 | ship | ticket_started | ticket: 04-safe-close | [02-plan/tickets/04-safe-close.md](02-plan/tickets/04-safe-close.md), [03-implement/04-safe-close/commit-log.md](03-implement/04-safe-close/commit-log.md) |
| 2026-12-15 18:28 | ship | ticket_done | ticket: 04-safe-close, commit: eabe8a6 | [03-implement/04-safe-close/commit-log.md](03-implement/04-safe-close/commit-log.md) |
| 2026-12-15 18:28 | ship | ticket_started | ticket: 05-setup-icon | [02-plan/tickets/05-setup-icon.md](02-plan/tickets/05-setup-icon.md), [03-implement/05-setup-icon/commit-log.md](03-implement/05-setup-icon/commit-log.md) |
| 2026-12-15 18:39 | ship | ticket_done | ticket: 05-setup-icon, commit: fcd40a1 | [03-implement/05-setup-icon/commit-log.md](03-implement/05-setup-icon/commit-log.md) |
| 2026-12-15 18:39 | ship | ticket_started | ticket: 06-msi-entry-and-docs | [02-plan/tickets/06-msi-entry-and-docs.md](02-plan/tickets/06-msi-entry-and-docs.md), [03-implement/06-msi-entry-and-docs/commit-log.md](03-implement/06-msi-entry-and-docs/commit-log.md) |
| 2026-12-15 19:12 | finish-pending | ticket_done | ticket: 06-msi-entry-and-docs, commit: 210d0ef | [03-implement/06-msi-entry-and-docs/commit-log.md](03-implement/06-msi-entry-and-docs/commit-log.md) |
| 2026-12-15 19:12 | finish-pending | changelog_written | bump: minor |  |
| 2026-12-15 19:12 | finish-pending | pr_opened | url: https://github.com/rtonneau/Merlit/pull/5 |  |
| 2026-12-15 19:12 | finish-pending | spec_merged | capabilities: desktop-app,installation |  |
| 2026-12-15 19:12 | finished | session_finished |  | [INDEX.md](INDEX.md) |

## Next

Start a new feature with /gps start <next-feature>
