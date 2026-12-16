# Implementation Plan

**Session:** nav-bar-and-playlist-sidebar
**Date:** 2026-12-16T08:03:56.737Z

## Strategy

The nav bar stands alone, so it comes first and gives the page frame the side bar hangs in. Collections are then built from the inside out: the model and its check in the core, the server routes, the side bar, the ways to add papers, Smart collections in the interface, and last the agent's access. The server resolves which papers each Collection shows, so the interface and the agent never compute it themselves.

## Tickets Overview

- **Ticket 1:** Nav bar with the logo and the view tabs, in the app and in a browser.
- **Ticket 2:** The Collection model in the core: file format, tree edits, resolved papers, and the check of `collections.toml`.
- **Ticket 3:** Server routes to read and edit Collections, and full-text search limited to one.
- **Ticket 4:** Tag and author renames that reach the saved filters.
- **Ticket 5:** Side bar with the fixed entries and the Collection tree, and the Library opened on an entry.
- **Ticket 6:** Creating, renaming, moving and deleting Collections in the side bar.
- **Ticket 7:** Settings switches for the fixed entries.
- **Ticket 8:** Adding papers to a Collection and removing them: drag, ticked rows, paper view, right-click.
- **Ticket 9:** Saving the Library filters as a Smart collection, and editing it.
- **Ticket 10:** Agent access: list, open, create, rename, add and remove papers.
- **Ticket 11:** Deletion of a Collection by an agent, as a Confirm request.

## Sequencing Rationale

Ticket 1 depends on nothing. 3 needs the model of 2; 4 and 5 need the storage and routes of 3; 6 to 9 need the side bar of 5; 10 adds the screen command for an open Collection, and 11 builds on the agent routes of 10.

## Risks & Mitigation

- **Risk:** Losing the user's Collections through a bad parse or a partial write → **Mitigation:** edits load strictly and refuse an unreadable file, and write to a temporary file that is renamed over the old one; both are tested.
- **Risk:** The text filter of a Smart collection matches differently in Rust and in the Library's own filter → **Mitigation:** one shared table of cases, run by a core test and a web test.
- **Risk:** The side bar leaves too little width for a paper beside its PDF → **Mitigation:** it collapses, and the state is remembered.
- **Risk:** A drag of rows is confused with a click that opens a paper, or a drag of a Collection with one of papers → **Mitigation:** separate drag data types, and each drag has a keyboard alternative.

## Assumptions

- Paper folders identify papers, as in the rest of the base; keys can change.
- Page state such as "collapsed" is kept in `localStorage`, as Keep synced is.
- Front-end logic is tested in plain `.ts` modules, as the existing `web/test` does; what only a component shows is proved by each ticket's browser check.
