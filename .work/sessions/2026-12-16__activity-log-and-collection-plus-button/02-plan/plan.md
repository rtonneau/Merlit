# Implementation Plan

**Session:** activity log and collection plus button
**Date:** 2026-12-16T11:35:10.314Z

## Strategy

The two small fixes first, each on its own, then the Log from the bottom up: the server records and serves entries (useful and testable alone), then the Log view, then the page's own entries. No blockers: no new dependency, no change of the base's files.

## Tickets Overview

- **Ticket 1:** The collection name box is visible, has Add and Cancel, and keeps a typed name.
- **Ticket 2:** Add papers closes on a second click, and on Library, the logo or a side bar entry.
- **Ticket 3:** The server keeps the Log: every action, failed request and run end, in a per-machine file, with its routes.
- **Ticket 4:** The Log view with its filters, Copy, tab, menu item and error count.
- **Ticket 5:** The page's own entries: buttons pressed, boxes opened or cancelled, script errors, an unreachable server.

## Sequencing Rationale

Tickets 1 and 2 fix what the user reported and settle the name box and the panel, whose details ticket 5 records. Ticket 4 needs the routes and types of ticket 3; ticket 5 is last, since its entries are read in the view of ticket 4.

## Risks & Mitigation

- **Risk:** the Log leaks a key, a search text or a typed value → **Mitigation:** bodies and query strings are never read by the layer, a button's label is taken from its aria-label, title or text and never from an input, and a test sends a key and checks the file.
- **Risk:** the polling of the page (every 3 s and 10 s) floods the Log when the server or a file fails → **Mitigation:** an identical error raises the count of its entry, and details have their own limit, so they never push actions or errors out.
- **Risk:** the layer slows down or breaks a request, or an upload or stream → **Mitigation:** successful bodies pass through untouched, only error bodies are buffered (they are in memory already), and a write failure of the file is swallowed.
- **Risk:** the second-click rule breaks Tools > Scan or the one scan that expires old uploads → **Mitigation:** Scan keeps its always-open path, the click mark is set only when the panel opens, and both are tested.

## Assumptions

- `merlit app` and `merlit dashboard` run the same server and page, so one implementation serves both.
- The state folder is local to the machine (ADR 0016 and `dataroot::state_path`).
- The tests run with the state folder of `.cargo/config.toml`, never the user's.
