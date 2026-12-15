# Session Summary: first living specs baseline

**Session ID:** 2026-12-15__first-living-specs-baseline
**Created:** 2026-12-15T13:22:08.702Z
**Finished:** 2026-12-15T16:05:49.378Z
**Status:** Complete

## Grill

- Resume: [01-grill/resume.md](01-grill/resume.md)

## Plan

- Plan: [02-plan/plan.md](02-plan/plan.md)

## Tickets

- ✅ 01 specs-data-and-conversion — [ticket](02-plan/tickets/01-specs-data-and-conversion.md) · [log](03-implement/01-specs-data-and-conversion/commit-log.md)
- ✅ 02 specs-records-and-checks — [ticket](02-plan/tickets/02-specs-records-and-checks.md) · [log](03-implement/02-specs-records-and-checks/commit-log.md)
- ✅ 03 specs-workflows-and-search — [ticket](02-plan/tickets/03-specs-workflows-and-search.md) · [log](03-implement/03-specs-workflows-and-search/commit-log.md)
- ✅ 04 specs-interfaces-and-install — [ticket](02-plan/tickets/04-specs-interfaces-and-install.md) · [log](03-implement/04-specs-interfaces-and-install/commit-log.md)
- ✅ 05 merlit-setup-command — [ticket](02-plan/tickets/05-merlit-setup-command.md) · [log](03-implement/05-merlit-setup-command/commit-log.md)
- ✅ 06 scripts-guide-and-doctor — [ticket](02-plan/tickets/06-scripts-guide-and-doctor.md) · [log](03-implement/06-scripts-guide-and-doctor/commit-log.md)
- ✅ 07 msi-library-folder — [ticket](02-plan/tickets/07-msi-library-folder.md) · [log](03-implement/07-msi-library-folder/commit-log.md)

## Spec changes

- installation +0 ~3 -0 →0
- library-setup +6 ~0 -0 →0

## Changelog

- **Bump:** minor
- **Fragment:** [2026-12-15__first-living-specs-baseline.md](../../changelog/2026-12-15__first-living-specs-baseline.md) (merged into the CHANGELOG at release)

## Branch & PR

- **Branch:** `feat/living-specs-library-setup`
- **Base:** `main`
- **Pull request:** #4 (new): feat: Living specs of today's Merlit, and a library folder choice at install (feat/living-specs-library-setup → main) — https://github.com/rtonneau/Merlit/pull/4

## Shortcuts

- crates/cli/src/setup.rs:81 — a disk that fills while that one file is written leaves it cut, `merlit build db` remakes it;
- crates/cli/src/setup.rs:332 — a macOS session is taken for a desktop unless it is an ssh one; upgrade when a

## Timeline

| When | Phase | Event | Details | Files |
|---|---|---|---|---|
| 2026-12-15 14:22 | grill | session_started |  | [01-grill/resume.md](01-grill/resume.md) |
| 2026-12-15 14:46 | plan-not-started | grill_written |  | [01-grill/resume.md](01-grill/resume.md), [01-grill/spec/library-setup.md](01-grill/spec/library-setup.md) |
| 2026-12-15 14:46 | plan | plan_started |  | [02-plan/plan.md](02-plan/plan.md) |
| 2026-12-15 14:49 | plan | branch_created | branch: feat/living-specs-library-setup, base: main |  |
| 2026-12-15 14:49 | ship | plan_written | tickets: 7 | [02-plan/plan.md](02-plan/plan.md), [02-plan/tickets/01-specs-data-and-conversion.md](02-plan/tickets/01-specs-data-and-conversion.md), [02-plan/tickets/02-specs-records-and-checks.md](02-plan/tickets/02-specs-records-and-checks.md), [02-plan/tickets/03-specs-workflows-and-search.md](02-plan/tickets/03-specs-workflows-and-search.md), [02-plan/tickets/04-specs-interfaces-and-install.md](02-plan/tickets/04-specs-interfaces-and-install.md), [02-plan/tickets/05-merlit-setup-command.md](02-plan/tickets/05-merlit-setup-command.md), [02-plan/tickets/06-scripts-guide-and-doctor.md](02-plan/tickets/06-scripts-guide-and-doctor.md), [02-plan/tickets/07-msi-library-folder.md](02-plan/tickets/07-msi-library-folder.md) |
| 2026-12-15 14:49 | ship | auto_started | target: finish, steps: ship → finish, shipMode: delegate |  |
| 2026-12-15 14:49 | ship | ticket_started | ticket: 01-specs-data-and-conversion | [02-plan/tickets/01-specs-data-and-conversion.md](02-plan/tickets/01-specs-data-and-conversion.md), [03-implement/01-specs-data-and-conversion/commit-log.md](03-implement/01-specs-data-and-conversion/commit-log.md) |
| 2026-12-15 15:02 | ship | ticket_done | ticket: 01-specs-data-and-conversion, commit: af8396a | [03-implement/01-specs-data-and-conversion/commit-log.md](03-implement/01-specs-data-and-conversion/commit-log.md) |
| 2026-12-15 15:02 | ship | ticket_started | ticket: 02-specs-records-and-checks | [02-plan/tickets/02-specs-records-and-checks.md](02-plan/tickets/02-specs-records-and-checks.md), [03-implement/02-specs-records-and-checks/commit-log.md](03-implement/02-specs-records-and-checks/commit-log.md) |
| 2026-12-15 15:15 | ship | ticket_done | ticket: 02-specs-records-and-checks, commit: a0918c9 | [03-implement/02-specs-records-and-checks/commit-log.md](03-implement/02-specs-records-and-checks/commit-log.md) |
| 2026-12-15 15:15 | ship | ticket_started | ticket: 03-specs-workflows-and-search | [02-plan/tickets/03-specs-workflows-and-search.md](02-plan/tickets/03-specs-workflows-and-search.md), [03-implement/03-specs-workflows-and-search/commit-log.md](03-implement/03-specs-workflows-and-search/commit-log.md) |
| 2026-12-15 15:30 | ship | ticket_done | ticket: 03-specs-workflows-and-search, commit: 7605e2c | [03-implement/03-specs-workflows-and-search/commit-log.md](03-implement/03-specs-workflows-and-search/commit-log.md) |
| 2026-12-15 15:30 | ship | ticket_started | ticket: 04-specs-interfaces-and-install | [02-plan/tickets/04-specs-interfaces-and-install.md](02-plan/tickets/04-specs-interfaces-and-install.md), [03-implement/04-specs-interfaces-and-install/commit-log.md](03-implement/04-specs-interfaces-and-install/commit-log.md) |
| 2026-12-15 15:43 | ship | ticket_done | ticket: 04-specs-interfaces-and-install, commit: 3597029 | [03-implement/04-specs-interfaces-and-install/commit-log.md](03-implement/04-specs-interfaces-and-install/commit-log.md) |
| 2026-12-15 15:43 | ship | ticket_started | ticket: 05-merlit-setup-command | [02-plan/tickets/05-merlit-setup-command.md](02-plan/tickets/05-merlit-setup-command.md), [03-implement/05-merlit-setup-command/commit-log.md](03-implement/05-merlit-setup-command/commit-log.md) |
| 2026-12-15 16:06 | ship | ticket_done | ticket: 05-merlit-setup-command, commit: 603d564 | [03-implement/05-merlit-setup-command/commit-log.md](03-implement/05-merlit-setup-command/commit-log.md) |
| 2026-12-15 16:06 | ship | ticket_started | ticket: 06-scripts-guide-and-doctor | [02-plan/tickets/06-scripts-guide-and-doctor.md](02-plan/tickets/06-scripts-guide-and-doctor.md), [03-implement/06-scripts-guide-and-doctor/commit-log.md](03-implement/06-scripts-guide-and-doctor/commit-log.md) |
| 2026-12-15 16:10 | ship | spec_amended | capability: installation, replaced: false | [01-grill/spec/installation.md](01-grill/spec/installation.md) |
| 2026-12-15 16:10 | ship | ticket_done | ticket: 06-scripts-guide-and-doctor, commit: 54c5c28 | [03-implement/06-scripts-guide-and-doctor/commit-log.md](03-implement/06-scripts-guide-and-doctor/commit-log.md) |
| 2026-12-15 16:10 | ship | ticket_started | ticket: 07-msi-library-folder | [02-plan/tickets/07-msi-library-folder.md](02-plan/tickets/07-msi-library-folder.md), [03-implement/07-msi-library-folder/commit-log.md](03-implement/07-msi-library-folder/commit-log.md) |
| 2026-12-15 16:24 | ship | spec_amended | capability: installation, replaced: true | [01-grill/spec/installation.md](01-grill/spec/installation.md) |
| 2026-12-15 16:27 | ship | spec_amended | capability: installation, replaced: true | [01-grill/spec/installation.md](01-grill/spec/installation.md) |
| 2026-12-15 17:05 | finish-pending | ticket_done | ticket: 07-msi-library-folder, commit: 3793ea4 | [03-implement/07-msi-library-folder/commit-log.md](03-implement/07-msi-library-folder/commit-log.md) |
| 2026-12-15 17:05 | finish-pending | changelog_written | bump: minor |  |
| 2026-12-15 17:05 | finish-pending | pr_opened | url: https://github.com/rtonneau/Merlit/pull/4 |  |
| 2026-12-15 17:05 | finish-pending | spec_merged | capabilities: installation,library-setup |  |
| 2026-12-15 17:05 | finished | session_finished |  | [INDEX.md](INDEX.md) |

## Next

Start a new feature with /gps start <next-feature>
