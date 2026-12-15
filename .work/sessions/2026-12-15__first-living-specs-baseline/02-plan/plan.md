# Implementation Plan

**Session:** first living specs baseline
**Date:** 2026-12-15T13:46:45.574Z

## Strategy

Describe first, change second. Tickets 01 to 04 write the 16 living specs of the current code in related groups and link existing tests to them. Tickets 05 to 07 add the library folder choice: the `merlit setup` command, then the scripts, guide and `doctor` lines that use it, then the MSI wizard. No blocker for 01 to 06; 07 needs WiX, which is not installed on this machine.

## Tickets Overview

- **Ticket 1:** Living specs and test links: data-root, paper-conversion, ingest-runs, generated-files
- **Ticket 2:** Living specs and test links: base-check, records, figure-digitisation, draft-review
- **Ticket 3:** Living specs and test links: issues-and-rulings, task-batches, authors, external-services, search
- **Ticket 4:** Living specs and test links: agent-link, dashboard, installation; report of the scenarios with no test
- **Ticket 5:** `merlit setup`: choose the library folder in a window, at a prompt or with `--data`
- **Ticket 6:** `install.ps1`, `update.ps1`, the install guide and `merlit doctor` use `merlit setup`
- **Ticket 7:** The MSI wizard asks for the library folder; silent installs can pass it

## Sequencing Rationale

The specs record the behaviour before anything changes, so `installation` (ticket 04) is written before the installers are edited. Ticket 05 holds the folder rules that 06 and 07 only call. The MSI is last because it carries the main risk and nothing depends on it.

## Risks & Mitigation

- **Risk:** A spec states what the docs say and not what the code does. → **Mitigation:** Check each requirement against the code; where docs and code disagree, describe the code and list the disagreement in the commit log.
- **Risk:** The MSI page cannot fill in the current folder or offer the subfolder. → **Mitigation:** Agreed fallback: the wizard opens the `merlit setup` window as its last step.
- **Risk:** The MSI writes the setting for the elevated account instead of the user. → **Mitigation:** Run the custom action impersonated, and test the silent install on a GitHub runner.
- **Risk:** A folder window fails silently where no desktop exists (SSH, service). → **Mitigation:** Detect that no window can open and use the typed prompt; end of input counts as a cancel.

## Assumptions

- Tickets 01 to 04 change no product code: only `.work/specs/` and comments in test files.
- The user reviews the specs in the pull request, not ticket by ticket.
- The interactive MSI wizard is checked by hand by the user; a test run on this PC needs their agreement because it installs for the whole machine.
