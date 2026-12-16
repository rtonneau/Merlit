# Ticket 02: collections-core

**Status:** In Progress

## Local Test Result

<!-- gps:fill The Verification Step command you ran and its output -->

## Review Notes

Base: 482b0f533e3453e7523a3f9da7cc969141f1a727. Pre-existing changes: only the session files under .work/ (owned by the gps scripts).

<!-- gps:fill What you checked against the Acceptance Criteria, and anything you changed after review -->

Parent's note to the implementer: a browser driver is available. .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/lib.mjs (playwright-core, Chrome; a sandbox Data root from tests/fixture, its own state and config folders) and the examples .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/browser/*.mjs. Run the ticket's browser check with a script of that folder named 02-*.mjs (build the web front end, then `cargo build -p merlit`, first; stop the servers you start), and save its screenshots in .scratch/tests/2026-12-16__nav-bar-and-playlist-sidebar/evidence/. Files you write use LF line endings.

## Blockers / Challenges

<!-- gps:fill Problems met on the way, or "None" -->

## Commits

Filled by ticket-complete.js.

## Time Spent

Filled by ticket-complete.js.
